//! Tests des Anwendungsfalls „scannen“.
//!
//! Quelle und Bestand sind Testdoppel: Der Test braucht kein Dateisystem und
//! keine Datenbank, um zu prüfen, wie der Dienst entscheidet. Dass die echten
//! Adapter dasselbe Verhalten zeigen, prüfen die Integrationstests des CLI.

use std::collections::HashMap;

use photopersons_adapter_persistence::InMemoryPhotoRepository;
use photopersons_application::{ScanService, ScanSummary};
use photopersons_domain::{
    HashOutcome, PhotoRepository, PhotoSource, ScanError, Sha256Digest, SourceFile,
};

/// Quelle mit vorgegebenen Dateien und vorgegebenen Prüfsummen.
#[derive(Debug, Default)]
struct FakeSource {
    files: Vec<SourceFile>,
    digests: HashMap<String, Sha256Digest>,
    failures: Vec<String>,
}

impl FakeSource {
    fn add(&mut self, path: &str, size_bytes: u64, modified: u64, content: u8) {
        self.files
            .push(SourceFile::new(path.to_owned(), size_bytes, modified));
        self.digests.insert(path.to_owned(), digest(content));
    }

    fn fail(&mut self, path: &str, size_bytes: u64) {
        self.files
            .push(SourceFile::new(path.to_owned(), size_bytes, 1));
        self.failures.push(path.to_owned());
    }
}

impl PhotoSource for FakeSource {
    fn list(&self, _roots: &[String]) -> Result<Vec<SourceFile>, ScanError> {
        Ok(self.files.clone())
    }

    fn hash_all(&self, files: &[SourceFile]) -> Vec<HashOutcome> {
        files
            .iter()
            .map(|file| {
                if self.failures.contains(&file.path) {
                    return HashOutcome::Failed {
                        path: file.path.clone(),
                        reason: "kein Leserecht".to_owned(),
                    };
                }
                match self.digests.get(&file.path) {
                    Some(digest) => HashOutcome::Hashed(*digest),
                    None => HashOutcome::Failed {
                        path: file.path.clone(),
                        reason: "unbekannt".to_owned(),
                    },
                }
            })
            .collect()
    }
}

fn digest(content: u8) -> Sha256Digest {
    Sha256Digest::from_hex(&format!("{content:02x}").repeat(32)).expect("gültige Prüfsumme")
}

fn roots() -> Vec<String> {
    vec!["/bilder".to_owned()]
}

fn summary(seen: u64, unchanged: u64, changed: u64, added: u64, duplicates: u64) -> ScanSummary {
    ScanSummary {
        seen,
        unchanged,
        changed,
        added,
        duplicates,
        failed: 0,
    }
}

// photo-scan AC-2: Ein zweiter Lauf über dieselben unveränderten Dateien legt
// nichts doppelt an und liest sie nicht erneut.
#[test]
fn second_run_skips_unchanged_files() {
    let mut source = FakeSource::default();
    source.add("/bilder/eins.jpg", 100, 10, 0x01);
    source.add("/bilder/zwei.jpg", 200, 20, 0x02);

    let repository = InMemoryPhotoRepository::new();
    let service = ScanService::new(&source, &repository);

    let first = service.run(&roots()).expect("erster Lauf");
    assert_eq!(first, summary(2, 0, 0, 2, 0));
    assert_eq!(repository.count(), Ok(2));

    let second = service.run(&roots()).expect("zweiter Lauf");
    assert_eq!(second, summary(2, 2, 0, 0, 0));
    assert_eq!(repository.count(), Ok(2));
    assert_eq!(repository.count_files(), Ok(2));
}

// photo-scan AC-3: Zwei Pfade mit identischem Inhalt ergeben einen
// Fotoeintrag und eine gezählte Doppelung — aber zwei Fundstellen.
#[test]
fn identical_content_is_counted_once() {
    let mut source = FakeSource::default();
    source.add("/bilder/eins.jpg", 100, 10, 0x07);
    source.add("/sicherung/kopie.jpg", 100, 10, 0x07);

    let repository = InMemoryPhotoRepository::new();
    let service = ScanService::new(&source, &repository);

    let result = service.run(&roots()).expect("Lauf");
    assert_eq!(result, summary(2, 0, 0, 1, 1));
    assert!(result.is_consistent());
    assert_eq!(repository.count(), Ok(1));
    assert_eq!(repository.count_files(), Ok(2));
}

// photo-scan AC-4: Eine geänderte Datei wird als geändert erkannt und ihre
// Fundstelle nachgeführt; die Zahlen bleiben in der Summe stimmig.
#[test]
fn changed_file_is_detected() {
    let mut source = FakeSource::default();
    source.add("/bilder/eins.jpg", 100, 10, 0x03);

    let repository = InMemoryPhotoRepository::new();
    let service = ScanService::new(&source, &repository);
    service.run(&roots()).expect("erster Lauf");

    // Gleicher Pfad, andere Größe und andere Änderungszeit.
    let mut changed = FakeSource::default();
    changed.add("/bilder/eins.jpg", 150, 30, 0x04);

    let service = ScanService::new(&changed, &repository);
    let result = service.run(&roots()).expect("zweiter Lauf");

    assert_eq!(result, summary(1, 0, 1, 0, 0));
    assert!(result.is_consistent());
    assert_eq!(repository.count(), Ok(2));
    assert_eq!(
        repository
            .find_file("/bilder/eins.jpg")
            .map(|file| file.map(|found| found.size_bytes)),
        Ok(Some(150))
    );
}

// photo-scan AC-5: Ein abgebrochener Lauf hinterlässt einen gültigen Bestand;
// der nächste Lauf ergänzt nur, was fehlt.
#[test]
fn interrupted_run_can_be_resumed() {
    let mut partial = FakeSource::default();
    partial.add("/bilder/eins.jpg", 100, 10, 0x11);

    let repository = InMemoryPhotoRepository::new();
    ScanService::new(&partial, &repository)
        .run(&roots())
        .expect("abgebrochener Lauf");
    assert_eq!(repository.count(), Ok(1));

    let mut complete = FakeSource::default();
    complete.add("/bilder/eins.jpg", 100, 10, 0x11);
    complete.add("/bilder/zwei.jpg", 200, 20, 0x12);
    complete.add("/bilder/drei.jpg", 300, 30, 0x13);

    let result = ScanService::new(&complete, &repository)
        .run(&roots())
        .expect("fortgesetzter Lauf");

    assert_eq!(result, summary(3, 1, 0, 2, 0));
    assert_eq!(repository.count(), Ok(3));
    assert_eq!(repository.count_files(), Ok(3));
}

// photo-scan AC-4: Eine unlesbare Datei beendet den Lauf nicht, wird aber
// gezählt — die Summe bleibt stimmig.
#[test]
fn unreadable_file_is_counted_not_fatal() {
    let mut source = FakeSource::default();
    source.add("/bilder/eins.jpg", 100, 10, 0x21);
    source.fail("/bilder/kaputt.jpg", 200);

    let repository = InMemoryPhotoRepository::new();
    let result = ScanService::new(&source, &repository)
        .run(&roots())
        .expect("Lauf");

    assert_eq!(result.added, 1);
    assert_eq!(result.failed, 1);
    assert!(result.is_consistent());
    assert_eq!(repository.count(), Ok(1));
}

// photo-scan AC-4: Verschwindet ein Pfad zwischen zwei Läufen, bleibt sein
// Eintrag bestehen — der Bestand beschreibt, was beim Scan da war.
#[test]
fn vanished_path_keeps_its_entry() {
    let mut source = FakeSource::default();
    source.add("/bilder/eins.jpg", 100, 10, 0x31);
    source.add("/bilder/zwei.jpg", 200, 20, 0x32);

    let repository = InMemoryPhotoRepository::new();
    let service = ScanService::new(&source, &repository);
    service.run(&roots()).expect("erster Lauf");

    let mut shrunk = FakeSource::default();
    shrunk.add("/bilder/eins.jpg", 100, 10, 0x31);

    let result = ScanService::new(&shrunk, &repository)
        .run(&roots())
        .expect("zweiter Lauf");

    assert_eq!(result.seen, 1);
    assert_eq!(repository.count_files(), Ok(2));
}

// cli-pipeline-correctness AC-2: Scheitert das erneute Hashen einer geänderten
// Datei, darf sie nicht doppelt (als changed und failed) gezählt werden.
#[test]
fn failed_rehash_of_changed_file_keeps_summary_consistent() {
    let mut initial = FakeSource::default();
    initial.add("/bilder/eins.jpg", 100, 10, 0x41);

    let repository = InMemoryPhotoRepository::new();
    ScanService::new(&initial, &repository)
        .run(&roots())
        .expect("erster Lauf");

    // Bekannter Pfad mit neuer Größe, der beim Hashen scheitert.
    let mut failing = FakeSource::default();
    failing.fail("/bilder/eins.jpg", 200);

    let result = ScanService::new(&failing, &repository)
        .run(&roots())
        .expect("zweiter Lauf");

    assert_eq!(result.seen, 1);
    assert_eq!(
        result.changed, 0,
        "nicht als geändert zählen, wenn Hash scheitert"
    );
    assert_eq!(result.failed, 1);
    assert!(result.is_consistent(), "Summe muss stimmen: {result:?}");
}

// cli-pipeline-correctness AC-3: ScanService verarbeitet Kandidaten in Chunks
// und ruft hash_all je Chunk auf, statt alle Dateien auf einmal zu hashen.
#[test]
fn scan_processes_and_persists_in_chunks() {
    use std::sync::Mutex;

    struct ChunkRecordingSource {
        inner: FakeSource,
        batch_sizes: Mutex<Vec<usize>>,
    }

    impl PhotoSource for ChunkRecordingSource {
        fn list(&self, roots: &[String]) -> Result<Vec<SourceFile>, ScanError> {
            self.inner.list(roots)
        }

        fn hash_all(&self, files: &[SourceFile]) -> Vec<HashOutcome> {
            self.batch_sizes.lock().expect("Sperre").push(files.len());
            self.inner.hash_all(files)
        }
    }

    let mut inner = FakeSource::default();
    for index in 0..5_u8 {
        inner.add(
            &format!("/bilder/{index}.jpg"),
            100 + u64::from(index),
            10,
            index + 1,
        );
    }
    let source = ChunkRecordingSource {
        inner,
        batch_sizes: Mutex::new(Vec::new()),
    };

    let repository = InMemoryPhotoRepository::new();
    let result = ScanService::new(&source, &repository)
        .with_chunk_size(2)
        .run(&roots())
        .expect("Chunk-Lauf");

    assert_eq!(result.added, 5);
    assert!(result.is_consistent());
    assert_eq!(*source.batch_sizes.lock().expect("Sperre"), vec![2, 2, 1]);
}
