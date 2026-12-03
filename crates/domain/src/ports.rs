//! Ports zwischen Fachkern und Adaptern.
//!
//! Ein Port ist die einzige Stelle, an der eine Schicht von außen abhängt. Die
//! Traits beschreiben, was der Kern braucht, nicht wie es entsteht: Ob die
//! Fotos am Ende in SQLite liegen, die Dateien über das Dateisystem kommen und
//! die Embeddings aus ONNX Runtime, Candle oder Tract, entscheidet der Adapter
//! (`constitution.md`, Architektur 3 und 4).

use crate::cluster::{ClusterSettings, ClusteringError, Labels, Method};
use crate::embedding::{Embedding, ModelName};
use crate::error::{StorageError, VisionError};
use crate::export::{ExportDocument, ExportPerson, FormatError};
use crate::face::{FaceToEmbed, PhotoToProcess, StoredFace};
use crate::geometry::{FaceBox, Landmarks};
use crate::ids::{ClusterId, FaceId, PersonId, PhotoId};
use crate::person::{PersonName, StoredPerson};
use crate::photo::Sha256Digest;
use crate::recognition::{Reference, ReferenceScope};
use crate::scan::{ScanError, SourceFile, StoredFile};

/// Zugriff auf den Fotobestand.
///
/// Der Vertrag ist inhaltsorientiert: Ein Bild wird über seine Prüfsumme
/// wiedergefunden, nicht über seinen Pfad. Pfade sind Fundstellen desselben
/// Bildes, und es können mehrere sein.
pub trait PhotoRepository: Send + Sync {
    /// Legt ein Bild an oder gibt die Kennung des vorhandenen zurück.
    ///
    /// Idempotent über die Prüfsumme: Ein zweiter Aufruf mit demselben Inhalt
    /// erzeugt keinen zweiten Eintrag.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn upsert_photo(&self, digest: &Sha256Digest, size_bytes: u64)
    -> Result<PhotoId, StorageError>;

    /// Sucht ein Bild über seine Prüfsumme.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn find_by_digest(&self, digest: &Sha256Digest) -> Result<Option<PhotoId>, StorageError>;

    /// Anzahl der Bilder im Bestand — unabhängig davon, wie viele Pfade darauf zeigen.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn count(&self) -> Result<u64, StorageError>;

    /// Ob der Bestand leer ist.
    ///
    /// # Errors
    ///
    /// Liefert weiter, was [`PhotoRepository::count`] liefert.
    fn is_empty(&self) -> Result<bool, StorageError> {
        self.count().map(|count| count == 0)
    }

    /// Sucht die Fundstelle eines Pfades mit ihrem gespeicherten Zustand.
    ///
    /// Der Zustand (Größe, Änderungszeit) entscheidet, ob ein erneuter Lauf die
    /// Datei überspringen darf.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn find_file(&self, path: &str) -> Result<Option<StoredFile>, StorageError>;

    /// Legt eine Fundstelle an oder aktualisiert sie.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn save_file(&self, file: &StoredFile) -> Result<(), StorageError>;

    /// Anzahl der Fundstellen im Bestand.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn count_files(&self) -> Result<u64, StorageError>;

    /// Persistiert einen gesamten Scan-Abschnitt in einem Schritt.
    ///
    /// Adapter mit Transaktionen (etwa SQLite) überschreiben diese Methode,
    /// um alle Einträge des Chunks in einer einzigen Transaktion zu schreiben.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn save_scan_batch(
        &self,
        entries: &[ScanBatchEntry],
    ) -> Result<ScanBatchOutcome, StorageError> {
        let mut outcome = ScanBatchOutcome::default();
        for entry in entries {
            let content_known = self.find_by_digest(&entry.digest)?.is_some();
            let photo = self.upsert_photo(&entry.digest, entry.file.size_bytes)?;
            self.save_file(&StoredFile::new(
                entry.file.path.clone(),
                photo,
                entry.file.size_bytes,
                entry.file.modified,
            ))?;
            if entry.known_path {
                outcome.changed += 1;
            } else if content_known {
                outcome.duplicates += 1;
            } else {
                outcome.added += 1;
            }
        }
        Ok(outcome)
    }
}

/// Ein gehashter Eintrag eines Scan-Chunks zur Batch-Persistierung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanBatchEntry {
    /// Gefundene Datei samt Größe und Änderungszeit.
    pub file: SourceFile,
    /// Berechnete SHA-256-Prüfsumme.
    pub digest: Sha256Digest,
    /// Ob der Pfad bereits im Bestand bekannt war (geänderte Datei).
    pub known_path: bool,
}

/// Zähler einer gespeicherten Scan-Batch-Transaktion.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanBatchOutcome {
    /// Neue Pfade mit bisher unbekanntem Inhalt.
    pub added: u64,
    /// Bekannte Pfade mit geändertem Inhalt oder Zeitstempel.
    pub changed: u64,
    /// Neue Pfade, deren Inhalt bereits unter einem anderen Pfad lag.
    pub duplicates: u64,
}

/// Liest Bilddateien aus dem Dateisystem und berechnet ihre Prüfsumme.
///
/// Getrennt vom Repository, weil Scannen und Speichern verschiedene Fehler
/// haben: Eine unlesbare Datei ist kein Speicherproblem, und ein voller
/// Datenträger ist keine unlesbare Datei.
pub trait PhotoSource: Send + Sync {
    /// Sammelt alle Kandidaten unter den angegebenen Wurzeln.
    ///
    /// Nur Dateien der Pflichtformate werden zurückgegeben; alles andere wird
    /// übergangen.
    ///
    /// # Errors
    ///
    /// Liefert [`ScanError::Unreadable`], wenn eine Wurzel selbst nicht lesbar
    /// ist. Unlesbare Unterverzeichnisse und einzelne Dateien beenden den Lauf
    /// nicht.
    fn list(&self, roots: &[String]) -> Result<Vec<SourceFile>, ScanError>;

    /// Berechnet die Prüfsummen für die übergebenen Dateien.
    ///
    /// Das Ergebnis hat einen Eintrag je Eingabedatei, in derselben
    /// Reihenfolge. Eine unlesbare Datei wird als Fehler gemeldet und beendet
    /// den Lauf nicht.
    fn hash_all(&self, files: &[SourceFile]) -> Vec<HashOutcome>;
}

/// Ergebnis einer Prüfsummenberechnung.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HashOutcome {
    /// Die Prüfsumme konnte berechnet werden.
    Hashed(Sha256Digest),
    /// Die Datei war nicht lesbar; die Meldung nennt den Grund.
    Failed {
        /// Pfad der betroffenen Datei.
        path: String,
        /// Grund des Fehlers.
        reason: String,
    },
}

/// Ein Bildformat, das die Pipeline verarbeiten kann.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ImageFormat {
    /// JPEG.
    Jpeg,
    /// PNG.
    Png,
    /// WebP.
    WebP,
    /// HEIF oder HEIC (gleicher Container, gleiche Dekodierung).
    Heif,
    /// TIFF.
    Tiff,
    /// AVIF.
    Avif,
}

impl ImageFormat {
    /// Die übliche Dateiendung ohne Punkt.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            Self::Png => "png",
            Self::WebP => "webp",
            Self::Heif => "heif",
            Self::Tiff => "tiff",
            Self::Avif => "avif",
        }
    }

    /// Erkennt das Format an einer Dateiendung, unabhängig von der Schreibweise.
    ///
    /// Die Pflichtformate aus `data/prompt.md` sind JPG, JPEG, PNG, WEBP, HEIF
    /// und HEIC; TIFF und AVIF sind optional und werden mit erkannt.
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        let lower = extension.to_ascii_lowercase();
        match lower.as_str() {
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "png" => Some(Self::Png),
            "webp" => Some(Self::WebP),
            "heif" | "heic" => Some(Self::Heif),
            "tif" | "tiff" => Some(Self::Tiff),
            "avif" => Some(Self::Avif),
            _ => None,
        }
    }
}

impl std::fmt::Display for ImageFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.extension())
    }
}

/// Ein kodiertes Bild als Eingabe für die Vision-Ports.
#[derive(Debug, Clone, Copy)]
pub struct ImageRef<'a> {
    bytes: &'a [u8],
    format: ImageFormat,
}

impl<'a> ImageRef<'a> {
    /// Verweist auf die Rohbytes eines Bildes.
    #[must_use]
    pub const fn new(bytes: &'a [u8], format: ImageFormat) -> Self {
        Self { bytes, format }
    }

    /// Die kodierten Bytes.
    #[must_use]
    pub const fn bytes(&self) -> &'a [u8] {
        self.bytes
    }

    /// Das Format der Bytes.
    #[must_use]
    pub const fn format(&self) -> ImageFormat {
        self.format
    }
}

/// Ein vom Detektor gefundenes Gesicht.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DetectedFace {
    area: FaceBox,
    confidence: f32,
    landmarks: Option<Landmarks>,
}

impl DetectedFace {
    /// Legt ein Detektionsergebnis ohne Landmarken an.
    ///
    /// Ohne Landmarken lässt sich das Gesicht nicht ausrichten; ein Embedding
    /// entsteht daraus nicht (`face-embedding`, AC-7).
    #[must_use]
    pub const fn new(area: FaceBox, confidence: f32) -> Self {
        Self {
            area,
            confidence,
            landmarks: None,
        }
    }

    /// Ergänzt die fünf Landmarken.
    #[must_use]
    pub const fn with_landmarks(mut self, landmarks: Landmarks) -> Self {
        self.landmarks = Some(landmarks);
        self
    }

    /// Die fünf Landmarken, falls der Detektor sie geliefert hat.
    #[must_use]
    pub const fn landmarks(&self) -> Option<Landmarks> {
        self.landmarks
    }

    /// Lage und Größe im Bild.
    #[must_use]
    pub const fn area(&self) -> FaceBox {
        self.area
    }

    /// Zuversicht des Detektors zwischen 0 und 1.
    #[must_use]
    pub const fn confidence(&self) -> f32 {
        self.confidence
    }
}

/// Findet Gesichter in einem Bild.
pub trait FaceDetector: Send + Sync {
    /// Erkennt Gesichter im Bild.
    ///
    /// # Errors
    ///
    /// Liefert [`VisionError::ModelUnavailable`], wenn das Modell nicht geladen
    /// ist, [`VisionError::UnsupportedFormat`] bei fremden Formaten und
    /// [`VisionError::Inference`], wenn die Ausführung fehlschlägt.
    fn detect(&self, image: ImageRef<'_>) -> Result<Vec<DetectedFace>, VisionError>;

    /// Das geladene Detektormodell.
    fn model_name(&self) -> &ModelName;
}

/// Erzeugt aus einem Gesichtsausschnitt ein Embedding.
pub trait FaceEmbedder: Send + Sync {
    /// Berechnet das Embedding für einen Bildausschnitt.
    ///
    /// # Errors
    ///
    /// Liefert dieselben Varianten wie [`FaceDetector::detect`]; zusätzlich
    /// [`VisionError::Inference`], wenn der Ausschnitt außerhalb des Bildes liegt.
    fn embed(&self, image: ImageRef<'_>, face: &DetectedFace) -> Result<Embedding, VisionError>;

    /// Berechnet Embeddings für mehrere Gesichter desselben Bildes.
    ///
    /// Adapter können das Bild einmal dekodieren und für alle übergebenen
    /// Gesichter wiederverwenden, statt je Gesicht erneut zu dekodieren.
    fn embed_batch(
        &self,
        image: ImageRef<'_>,
        faces: &[DetectedFace],
    ) -> Vec<Result<Embedding, VisionError>> {
        faces.iter().map(|face| self.embed(image, face)).collect()
    }

    /// Das geladene Embedding-Modell.
    fn model_name(&self) -> &ModelName;
}

/// Ablage erkannter Gesichter.
///
/// Getrennt vom Bildbestand, weil Gesichter Ergebnisse eines Modells sind: Ein
/// anderes Modell erzeugt andere Gesichter, beide können nebeneinander
/// bestehen. Der Vertrag ist deshalb immer modellbezogen.
pub trait FaceStore: Send + Sync {
    /// Fotos, für die dieses Modell noch keine Gesichter gespeichert hat.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn photos_without_faces(&self, model: &ModelName) -> Result<Vec<PhotoToProcess>, StorageError>;

    /// Ersetzt die Gesichter eines Fotos für dieses Modell.
    ///
    /// Vorhandene Einträge desselben Modells werden entfernt, damit ein zweiter
    /// Lauf keine doppelten Gesichter erzeugt.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn save_faces(
        &self,
        photo: PhotoId,
        model: &ModelName,
        faces: &[DetectedFace],
    ) -> Result<usize, StorageError>;

    /// Alle Gesichter eines Fotos für ein Modell, mit Kennung.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn faces_of(
        &self,
        photo: PhotoId,
        model: &ModelName,
    ) -> Result<Vec<(FaceId, StoredFace)>, StorageError>;

    /// Anzahl der Fotos im Bestand.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn count_photos(&self) -> Result<u64, StorageError>;

    /// Anzahl der gespeicherten Gesichter über alle Modelle.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn count_faces(&self) -> Result<u64, StorageError>;
}

/// Liest die Bytes einer Bilddatei.
///
/// Getrennt vom Repository und vom [`PhotoSource`], weil hier nur ein Pfad
/// gelesen wird: kein Durchlauf, keine Prüfsumme. So bleibt der Anwendungsfall
/// „erkennen“ frei von Dateisystem-Details.
pub trait ImageLoader: Send + Sync {
    /// Liest eine Datei vollständig.
    ///
    /// # Errors
    ///
    /// Liefert [`ScanError::Unreadable`], wenn die Datei nicht lesbar ist.
    fn load(&self, path: &str) -> Result<Vec<u8>, ScanError>;
}

/// Ablage von Gesichts-Embeddings.
///
/// Vektoren sind Ergebnisse eines Modells und nur untereinander vergleichbar,
/// wenn dasselbe Modell sie erzeugt hat. Der Vertrag ist deshalb modellbezogen,
/// wie bei [`FaceStore`].
pub trait EmbeddingStore: Send + Sync {
    /// Was für dieses Modell noch zu tun ist — und was nicht geht.
    ///
    /// Die drei Zahlen sind erschöpfend: `pending + skipped + no_landmarks`
    /// ergibt alle Gesichter im Bestand. Damit kann eine Zusammenfassung nichts
    /// verschweigen.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn embedding_scope(&self, model: &ModelName) -> Result<EmbeddingScope, StorageError>;

    /// Speichert den Vektor eines Gesichts.
    ///
    /// Ersetzt einen vorhandenen Vektor desselben Modells, damit ein zweiter
    /// Lauf keine Duplikate erzeugt.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn save_embedding(
        &self,
        face: FaceId,
        model: &ModelName,
        embedding: &Embedding,
    ) -> Result<(), StorageError>;

    /// Der Vektor eines Gesichts, falls vorhanden.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn embedding_of(
        &self,
        face: FaceId,
        model: &ModelName,
    ) -> Result<Option<Embedding>, StorageError>;
}

/// Der Arbeitsvorrat eines Embedding-Laufs.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct EmbeddingScope {
    /// Gesichter mit Landmarken, die noch keinen Vektor für dieses Modell haben.
    pub pending: Vec<FaceToEmbed>,
    /// Gesichter, die für dieses Modell bereits einen Vektor haben.
    pub skipped: u64,
    /// Gesichter ohne Landmarken; sie lassen sich nicht ausrichten.
    pub no_landmarks: u64,
}

impl EmbeddingScope {
    /// Alle Gesichter im Bestand.
    #[must_use]
    pub fn total(&self) -> u64 {
        u64::try_from(self.pending.len()).unwrap_or(u64::MAX) + self.skipped + self.no_landmarks
    }
}

/// Eine gespeicherte Gruppe ähnlicher Gesichter.
///
/// Gruppiert, aber unbenannt: Welche Person dahintersteckt, entscheidet
/// `person-assignment`. Die Größe steht hier, weil sie die einzige Auskunft
/// ist, nach der man eine Gruppe sinnvoll ansehen kann.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCluster {
    /// Kennung der Gruppe.
    pub id: ClusterId,
    /// Gesichter in dieser Gruppe, aufsteigend nach Kennung.
    pub faces: Vec<FaceId>,
}

impl StoredCluster {
    /// Anzahl der Gesichter in der Gruppe.
    #[must_use]
    pub fn size(&self) -> usize {
        self.faces.len()
    }
}

/// Ablage von Gruppierungen.
///
/// Ein Lauf ersetzt die Gruppierung eines Modells vollständig: Eine Gruppe ist
/// ein Ergebnis über *alle* Gesichter, nicht eine Eigenschaft des einzelnen
/// Gesichts. Ein inkrementelles Nachführen wäre ein eigener Schritt.
pub trait ClusterStore: Send + Sync {
    /// Alle Vektoren eines Modells, mit der Kennung ihres Gesichts.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn embeddings_for_clustering(
        &self,
        model: &ModelName,
    ) -> Result<Vec<(FaceId, Embedding)>, StorageError>;

    /// Ersetzt die Gruppierung eines Modells.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn replace_clusters(
        &self,
        model: &ModelName,
        method: &str,
        clusters: &[Vec<FaceId>],
    ) -> Result<(), StorageError>;

    /// Die gespeicherten Gruppen eines Modells, absteigend nach Größe.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn clusters(&self, model: &ModelName) -> Result<Vec<StoredCluster>, StorageError>;
}

/// Zugriff auf benannte Personen.
///
/// Der Vertrag trennt zwei Lebensdauern: Personen und ihre Gesichter sind
/// dauerhaft, die Zuordnung einer Gruppe zu einer Person ist flüchtig. Ein
/// Clustering-Lauf löscht Gruppen und legt sie neu an — ein Name darf daran
/// nicht hängen, sonst zeigt er nach dem nächsten Lauf auf fremde Gesichter.
///
/// Deshalb schreibt nur [`Self::assign_cluster`] eine Zuordnung, und nur für
/// eine Gruppenkennung, die gerade existiert.
pub trait PersonStore: Send + Sync {
    /// Sucht eine Person über ihren Namen.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn person_by_name(&self, name: &PersonName) -> Result<Option<PersonId>, StorageError>;

    /// Legt eine Person an.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Conflict`], wenn der Name bereits vergeben ist.
    fn create_person(&self, name: &PersonName) -> Result<PersonId, StorageError>;

    /// Benennt eine Person um.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Conflict`], wenn der Name einer anderen Person
    /// gehört, und [`StorageError::Unavailable`], wenn die Person unbekannt ist.
    fn rename_person(&self, person: PersonId, name: &PersonName) -> Result<(), StorageError>;

    /// Die Gesichter einer Gruppe.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn cluster_faces(&self, cluster: ClusterId) -> Result<Vec<FaceId>, StorageError>;

    /// Ob es diese Gruppe gerade gibt.
    ///
    /// Eigene Abfrage statt Fehlerdeutung: Eine unbekannte Kennung ist ein
    /// fachlicher Befund („diese Gruppe gibt es nicht"), ein nicht erreichbarer
    /// Speicher ist ein technischer. Beides in eine Meldung zu legen würde den
    /// Unterschied verwischen.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn has_cluster(&self, cluster: ClusterId) -> Result<bool, StorageError>;

    /// Übernimmt die Gesichter einer Gruppe in eine Person.
    ///
    /// Setzt zusätzlich die Zuordnung der Gruppe. Ein Gesicht, das schon zu
    /// einer anderen Person gehört, wird **nicht** übernommen: Die Methode
    /// meldet die Anzahl der übernommenen Gesichter, damit der Unterschied
    /// sichtbar wird.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn Person oder Gruppe unbekannt sind.
    fn assign_cluster(&self, cluster: ClusterId, person: PersonId) -> Result<usize, StorageError>;

    /// Übernimmt Gesichter in eine Person, ohne eine Gruppe zu berühren.
    ///
    /// Ein Gesicht, das schon zu einer anderen Person gehört, bleibt dort. Die
    /// Methode meldet die Anzahl der tatsächlich übernommenen Gesichter.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn add_faces(&self, person: PersonId, faces: &[FaceId]) -> Result<usize, StorageError>;

    /// Übernimmt alle Gesichter der Quelle in das Ziel und entfernt die Quelle.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn eine der Personen unbekannt
    /// ist oder Quelle und Ziel gleich sind.
    fn merge_persons(&self, target: PersonId, source: PersonId) -> Result<usize, StorageError>;

    /// Alle Personen mit ihren Gesichtern, absteigend nach Anzahl.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn persons(&self) -> Result<Vec<StoredPerson>, StorageError>;

    /// Personen, deren Gesichter in keiner Gruppe des Modells mehr vorkommen.
    ///
    /// Das ist die Abfrage hinter der Meldung nach einem Clustering-Lauf: Sie
    /// benennt die Personen, die ihre Gruppen eingebüßt haben, statt sie zu
    /// verschweigen.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn persons_without_cluster(&self, model: &ModelName)
    -> Result<Vec<StoredPerson>, StorageError>;
}

/// Gesichter, die noch keiner Person zugeordnet sind.
///
/// Die beiden Zahlen sind getrennt, weil sie verschiedene Dinge bedeuten: Ein
/// Gesicht ohne Vektor ist nicht „unbekannt", es ist nicht bewertbar. Beides in
/// einen Zähler zu legen würde eine fehlende Vorstufe (`embed`) als
/// Erkennungsergebnis ausgeben.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UnassignedFaces {
    /// Gesichter mit Vektor, die bewertet werden können.
    pub with_embedding: Vec<(FaceId, Embedding)>,
    /// Gesichter ohne Vektor für das Modell.
    pub without_embedding: u64,
}

/// Macht aus einem Dokument eine Zeichenkette.
///
/// Der eingebaute JSON-Weg und ein Plugin sind gleichrangige Implementierungen
/// dieses Ports; die Anwendung entscheidet, welche läuft. Ein Plugin erhält
/// ausschließlich das Dokument als Wert — keine Ports, keinen Bestand.
pub trait ExportFormatter: Send + Sync {
    /// Formatiert das Dokument.
    ///
    /// # Errors
    ///
    /// Liefert [`FormatError::Failed`], wenn der Formatter nicht kann oder will;
    /// die Meldung wird dem Nutzer gezeigt.
    fn format(&self, document: &ExportDocument) -> Result<String, FormatError>;
}

/// Eine Anfrage an ein Gruppierungsverfahren.
///
/// Alles, was das Verfahren braucht, steht in diesem Wert: kein Bestand, kein
/// Zugriff auf Vektoren, die nicht übergeben wurden. Die Punkte tragen ihre
/// Kennung, damit die Antwort zugeordnet werden kann, ohne sich auf die
/// Reihenfolge zu verlassen.
pub struct ClusteringRequest<'a> {
    /// Das Verfahren, das laufen soll — bereits nach der Rückfallregel des
    /// Kerns entschieden.
    pub method: Method,
    /// Kosinusabstand, bis zu dem zwei Gesichter als gleich gelten.
    pub threshold: f32,
    /// Dichteparameter; ein Verfahren darf sie ignorieren, nicht umdeuten.
    pub settings: ClusterSettings,
    /// Die zu gruppierenden Gesichter mit ihren Vektoren.
    pub points: &'a [(FaceId, Embedding)],
}

// Von Hand, nicht abgeleitet: Ein `{:?}` über die Anfrage würde alle Vektoren
// ausgeben — und Embeddings sind biometrische Daten, die nicht ins Protokoll
// gehören (`constitution.md`, Security 3).
impl std::fmt::Debug for ClusteringRequest<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClusteringRequest")
            .field("method", &self.method)
            .field("threshold", &self.threshold)
            .field("settings", &self.settings)
            .field("points", &self.points.len())
            .finish()
    }
}

/// Gruppiert Gesichter nach Ähnlichkeit.
///
/// Der eingebaute Weg und ein Plugin sind gleichrangige Implementierungen
/// dieses Ports; die Anwendung entscheidet, welche läuft. Die Rückgabe ist
/// [`Labels`] — dieselbe Form, die auch die freien Funktionen liefern, damit
/// nachgelagerte Schritte keinen Unterschied sehen.
pub trait Clusterer: Send + Sync {
    /// Der Name des Verfahrens, wie er mit den Gruppen gespeichert wird.
    ///
    /// Er landet in `clusters.method` und beantwortet später die Frage, womit
    /// eine Gruppe entstanden ist.
    fn method_name(&self) -> &str;

    /// Gruppiert die Punkte der Anfrage.
    ///
    /// # Errors
    ///
    /// Liefert [`ClusteringError::Failed`], wenn das Verfahren nicht laufen
    /// kann, und [`ClusteringError::Invalid`], wenn die Antwort unbrauchbar ist.
    fn cluster(&self, request: ClusteringRequest<'_>) -> Result<Labels, ClusteringError>;
}

/// Zugriff auf den Bestand für einen Export.
///
/// Der Port liefert bereits die Kernstruktur: Welche Pfade zu welchem Foto
/// gehören, ist eine Frage an den Bestand und nicht an die Anwendung.
pub trait ExportStore: Send + Sync {
    /// Alle Personen mit ihren Gesichtern und Fotos.
    ///
    /// Personen ohne Fotos sind enthalten, mit leerer Liste — der Bestand wird
    /// gezeigt, nicht gefiltert.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn export_persons(&self) -> Result<Vec<ExportPerson>, StorageError>;
}

/// Zugriff auf die Daten, die eine Erkennung braucht.
///
/// Der Vertrag liest nur, was noch offen ist: bereits zugeordnete Gesichter
/// tauchen weder als Prüfling noch als offene Referenz auf. Damit ist ein
/// zweiter Lauf harmlos, ohne dass die Anwendung das prüfen müsste.
pub trait RecognitionStore: Send + Sync {
    /// Gesichter ohne Person, getrennt nach bewertbar und nicht bewertbar.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn unassigned_faces(&self, model: &ModelName) -> Result<UnassignedFaces, StorageError>;

    /// Gesichter der benannten Personen als Referenzen.
    ///
    /// `scope` entscheidet, ob auch erkannte Gesichter zählen. Ohne diese
    /// Unterscheidung zöge eine Zuordnung weitere nach sich.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn person_references(
        &self,
        model: &ModelName,
        scope: ReferenceScope,
    ) -> Result<Vec<Reference>, StorageError>;

    /// Schreibt eine erkannte Zuordnung mit ihrer Begründung.
    ///
    /// Liefert `false`, wenn das Gesicht bereits einer Person gehört — dann
    /// bleibt die bestehende Zugehörigkeit unangetastet.
    ///
    /// # Errors
    ///
    /// Liefert [`StorageError::Unavailable`], wenn der Speicher nicht erreichbar ist.
    fn record_recognition(
        &self,
        face: FaceId,
        person: PersonId,
        reference: FaceId,
        distance: f32,
    ) -> Result<bool, StorageError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    // photo-scan AC-1: Die Pflichtformate werden unabhängig von der Schreibweise
    // erkannt; fremde Endungen nicht.
    #[test]
    fn formats_are_recognized_case_insensitively() {
        assert_eq!(ImageFormat::from_extension("JPG"), Some(ImageFormat::Jpeg));
        assert_eq!(ImageFormat::from_extension("jpeg"), Some(ImageFormat::Jpeg));
        assert_eq!(ImageFormat::from_extension("PnG"), Some(ImageFormat::Png));
        assert_eq!(ImageFormat::from_extension("WEBP"), Some(ImageFormat::WebP));
        assert_eq!(ImageFormat::from_extension("heic"), Some(ImageFormat::Heif));
        assert_eq!(ImageFormat::from_extension("HEIF"), Some(ImageFormat::Heif));
        assert_eq!(ImageFormat::from_extension("tiff"), Some(ImageFormat::Tiff));
        assert_eq!(ImageFormat::from_extension("avif"), Some(ImageFormat::Avif));
        assert_eq!(ImageFormat::from_extension("gif"), None);
        assert_eq!(ImageFormat::from_extension("txt"), None);
        assert_eq!(ImageFormat::from_extension(""), None);
    }
}
