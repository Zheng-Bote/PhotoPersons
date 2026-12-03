//! Dateisystem-Adapter: findet Bilddateien und berechnet ihre Prüfsumme.
//!
//! Der Adapter liest ausschließlich. Er öffnet Dateien zum Lesen, ändert keine
//! Zeitstempel und folgt keinen symbolischen Verknüpfungen — ein Link auf ein
//! ganzes Verzeichnis würde sonst denselben Bestand mehrfach erfassen
//! (`constitution.md`, Security 5).
//!
//! Das Hashen läuft über einen Thread-Pool (`rayon`); die Bitraten der Platte
//! sind der Engpass, nicht die CPU, also werden viele kleine Lesevorgänge
//! parallelisiert. Die Ergebnisse kommen in der Reihenfolge der Eingabe zurück,
//! damit der Aufrufer sie ohne Sortierung zuordnen kann.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use std::time::UNIX_EPOCH;

use photopersons_domain::{
    HashOutcome, ImageFormat, ImageLoader, PhotoSource, ScanError, Sha256Digest, SourceFile,
};
use sha2::{Digest, Sha256};
use walkdir::WalkDir;

/// Größe des Lesepuffers beim Hashen.
const BUFFER_BYTES: usize = 64 * 1024;

/// Maximale Dateigröße, die [`FsPhotoSource`] als Bild in den Speicher lädt.
///
/// Schutz gegen übergroße oder manipulierte Dateien (`constitution.md`,
/// Security 6).
pub const MAX_IMAGE_BYTES: u64 = 128 * 1024 * 1024;

/// Liest Bilddateien aus dem Dateisystem.
#[derive(Debug, Clone, Copy, Default)]
pub struct FsPhotoSource;

impl FsPhotoSource {
    /// Legt eine Quelle an.
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

impl PhotoSource for FsPhotoSource {
    fn list(&self, roots: &[String]) -> Result<Vec<SourceFile>, ScanError> {
        let mut found = Vec::new();

        for root in roots {
            let path = Path::new(root);
            if !path.is_dir() {
                return Err(ScanError::Unreadable {
                    path: root.clone(),
                    reason: "kein Verzeichnis".to_owned(),
                });
            }

            let walker = WalkDir::new(path).follow_links(false).into_iter();
            // Die Wurzel selbst wird nie ausgefiltert: Ein Aufruf mit einem
            // versteckten Verzeichnis (etwa `~/.fotos`) ist eine bewusste Wahl.
            for entry in walker.filter_entry(|entry| entry.depth() == 0 || !is_hidden(entry)) {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        // Ein unlesbares Unterverzeichnis ist kein Grund, den
                        // ganzen Lauf abzubrechen.
                        tracing::debug!(reason = %error, "verzeichnis übersprungen");
                        continue;
                    }
                };

                if !entry.file_type().is_file() {
                    continue;
                }
                if !has_image_extension(entry.path()) {
                    continue;
                }

                let metadata = match entry.metadata() {
                    Ok(metadata) => metadata,
                    Err(error) => {
                        tracing::debug!(reason = %error, "datei ohne metadaten übersprungen");
                        continue;
                    }
                };

                let Some(path) = absolute_path(entry.path()) else {
                    tracing::debug!("datei mit nicht darstellbarem pfad übersprungen");
                    continue;
                };

                found.push(SourceFile::new(
                    path,
                    metadata.len(),
                    modified_nanos(&metadata),
                ));
            }
        }

        found.sort_by(|left, right| left.path.cmp(&right.path));
        found.dedup_by(|left, right| left.path == right.path);
        Ok(found)
    }

    fn hash_all(&self, files: &[SourceFile]) -> Vec<HashOutcome> {
        use rayon::prelude::*;

        files
            .par_iter()
            .map(|file| match hash_file(Path::new(&file.path)) {
                Ok(digest) => HashOutcome::Hashed(digest),
                Err(reason) => HashOutcome::Failed {
                    path: file.path.clone(),
                    reason,
                },
            })
            .collect()
    }
}

/// Ob die Datei eine Endung trägt, die die Pipeline verarbeiten kann.
fn has_image_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| ImageFormat::from_extension(extension).is_some())
}

/// Verbirgt Verzeichnisse, die mit einem Punkt beginnen.
///
/// `Examples/.git` und ähnliche Ordner enthalten keine Fotos, kosten aber
/// Laufzeit. Bewusst nur Verzeichnisse über `entry.file_type()` ohne extra
/// `stat()` und ohne Symlink-Verfolgung: Eine Bilddatei namens `.foto.jpg`
/// soll gefunden werden.
fn is_hidden(entry: &walkdir::DirEntry) -> bool {
    entry.file_type().is_dir()
        && entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with('.'))
}

/// Macht einen Pfad absolut, ohne symbolische Verknüpfungen aufzulösen.
fn absolute_path(path: &Path) -> Option<String> {
    let absolute = std::path::absolute(path).ok()?;
    absolute.to_str().map(str::to_owned)
}

fn modified_nanos(metadata: &std::fs::Metadata) -> u64 {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX)
        })
}

/// Berechnet die SHA-256-Prüfsumme einer Datei im Strom.
///
/// Die Datei wird nie vollständig in den Speicher geladen: Ein Bestand aus
/// 100.000 Fotos mit je 10 MB wäre sonst 1 TB Arbeitsspeicher wert.
fn hash_file(path: &Path) -> Result<Sha256Digest, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let mut reader = BufReader::with_capacity(BUFFER_BYTES, file);
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; BUFFER_BYTES];

    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }

    let bytes: [u8; 32] = hasher.finalize().into();
    let hex = bytes
        .iter()
        .fold(String::with_capacity(64), |mut acc, byte| {
            use std::fmt::Write as _;
            let _ = write!(acc, "{byte:02x}");
            acc
        });
    Sha256Digest::from_hex(&hex).map_err(|error| error.to_string())
}

/// Lädt eine reguläre Datei bis höchstens `max_bytes` Bytes.
fn load_with_limit(path: &str, max_bytes: u64) -> Result<Vec<u8>, ScanError> {
    let file = File::open(path).map_err(|error| ScanError::Unreadable {
        path: path.to_owned(),
        reason: error.to_string(),
    })?;
    let metadata = file.metadata().map_err(|error| ScanError::Unreadable {
        path: path.to_owned(),
        reason: error.to_string(),
    })?;
    if !metadata.is_file() {
        return Err(ScanError::Unreadable {
            path: path.to_owned(),
            reason: "keine reguläre Datei".to_owned(),
        });
    }
    if metadata.len() > max_bytes {
        return Err(ScanError::Unreadable {
            path: path.to_owned(),
            reason: format!("Datei überschreitet das Größenlimit von {max_bytes} Bytes"),
        });
    }

    let capacity = usize::try_from(metadata.len()).unwrap_or(0);
    let mut bytes = Vec::with_capacity(capacity);
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| ScanError::Unreadable {
            path: path.to_owned(),
            reason: error.to_string(),
        })?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > max_bytes {
        return Err(ScanError::Unreadable {
            path: path.to_owned(),
            reason: format!("Datei überschreitet das Größenlimit von {max_bytes} Bytes"),
        });
    }
    Ok(bytes)
}

impl ImageLoader for FsPhotoSource {
    fn load(&self, path: &str) -> Result<Vec<u8>, ScanError> {
        load_with_limit(path, MAX_IMAGE_BYTES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // photo-scan AC-1: Endungen der Pflichtformate werden erkannt, fremde nicht.
    #[test]
    fn image_extensions_are_recognized() {
        assert!(has_image_extension(Path::new("/a/Foto.JPG")));
        assert!(has_image_extension(Path::new("/a/foto.jpeg")));
        assert!(has_image_extension(Path::new("/a/foto.HeiC")));
        assert!(!has_image_extension(Path::new("/a/notiz.txt")));
        assert!(!has_image_extension(Path::new("/a/ohne_endung")));
    }

    // photo-scan AC-2: Die Prüfsumme ist stabil und inhaltsabhängig.
    #[test]
    fn hash_depends_on_content() {
        let dir = tempfile::tempdir().expect("Tempverzeichnis");
        let one = dir.path().join("eins.jpg");
        let two = dir.path().join("zwei.jpg");
        std::fs::write(&one, b"inhalt").expect("schreiben");
        std::fs::write(&two, b"inhalt").expect("schreiben");

        let first = hash_file(&one).expect("Prüfsumme");
        let second = hash_file(&two).expect("Prüfsumme");
        assert_eq!(first, second);
        assert_eq!(first.to_hex().len(), 64);

        std::fs::write(&two, b"anderer inhalt").expect("schreiben");
        let third = hash_file(&two).expect("Prüfsumme");
        assert_ne!(first, third);
    }

    // photo-scan AC-2: Die Prüfsumme entspricht dem Standard-SHA-256. Geprüft
    // gegen den bekannten Wert der leeren Datei, damit ein Wechsel der
    // Hash-Funktion nicht unbemerkt bleibt.
    #[test]
    fn hash_matches_sha256_of_empty_file() {
        let dir = tempfile::tempdir().expect("Tempverzeichnis");
        let empty = dir.path().join("leer.jpg");
        std::fs::write(&empty, b"").expect("schreiben");
        let digest = hash_file(&empty).expect("Prüfsumme");
        assert_eq!(
            digest.to_hex(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    // photo-scan AC-1: Der Durchlauf findet nur Bilddateien, rekursiv, und
    // liefert absolute Pfade.
    #[test]
    fn list_finds_images_recursively() {
        let dir = tempfile::tempdir().expect("Tempverzeichnis");
        let nested = dir.path().join("urlaub").join("2024");
        std::fs::create_dir_all(&nested).expect("Verzeichnis");
        std::fs::write(dir.path().join("eins.jpg"), b"a").expect("schreiben");
        std::fs::write(dir.path().join("notiz.txt"), b"b").expect("schreiben");
        std::fs::write(nested.join("zwei.PNG"), b"c").expect("schreiben");

        let files = FsPhotoSource::new()
            .list(&[dir.path().to_string_lossy().into_owned()])
            .expect("Durchlauf");

        assert_eq!(files.len(), 2, "{files:?}");
        assert!(files.iter().all(|file| Path::new(&file.path).is_absolute()));
        assert!(files[0].path.ends_with("eins.jpg"));
        assert!(files[1].path.ends_with("zwei.PNG"));
    }

    // photo-scan AC-1: Ein Pfad, der kein Verzeichnis ist, wird gemeldet statt
    // stillschweigend als leerer Bestand behandelt.
    #[test]
    fn missing_root_is_reported() {
        let error = FsPhotoSource::new().list(&["/gibt/es/nicht".to_owned()]);
        assert!(matches!(error, Err(ScanError::Unreadable { .. })));
    }

    // cli-security-hardening AC-5: Übergroße und nicht-reguläre Dateien werden
    // beim Laden mit ScanError::Unreadable abgelehnt.
    #[test]
    fn oversized_and_non_regular_files_are_rejected() {
        let dir = tempfile::tempdir().expect("Tempverzeichnis");
        let file = dir.path().join("gross.jpg");
        std::fs::write(&file, vec![0_u8; 64]).expect("schreiben");

        let oversized = load_with_limit(file.to_str().expect("Pfad"), 32)
            .expect_err("Datei über Limit muss scheitern");
        assert!(matches!(oversized, ScanError::Unreadable { .. }));
        assert!(oversized.to_string().contains("Größenlimit"), "{oversized}");

        let dir_err = FsPhotoSource::new()
            .load(dir.path().to_str().expect("Pfad"))
            .expect_err("Verzeichnis ist keine reguläre Datei");
        assert!(matches!(dir_err, ScanError::Unreadable { .. }));
    }
}
