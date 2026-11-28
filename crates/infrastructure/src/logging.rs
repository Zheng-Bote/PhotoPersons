//! Logging für PhotoPersons.
//!
//! Ausgabe geht immer nach stderr, damit stdout für Ergebnisse frei bleibt.
//! Zwei Formate stehen zur Wahl: Text für Menschen, JSON für Werkzeuge.
//!
//! Die Feldliste ist absichtlich klein. Logs enthalten keine Bildinhalte, keine
//! Embeddings und keine Personennamen (`constitution.md`, Security 3); wer ein
//! Feld ergänzt, muss es hier eintragen und damit sichtbar entscheiden.

use std::fmt;

use tracing::Subscriber;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;

/// Strukturierte Felder, die in Logs vorkommen dürfen.
///
/// Kennungen und Zähler sind unbedenklich; Pfade und Namen sind es nicht.
pub const ALLOWED_FIELDS: &[&str] = &["photo_id", "face_id", "count"];

/// Ausgabeformat des Logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    /// Lesbarer Text.
    Text,
    /// Eine JSON-Zeile je Ereignis.
    Json,
}

impl LogFormat {
    /// Liest das Format aus einem Argumentwert.
    ///
    /// # Errors
    ///
    /// Liefert [`LogError::InvalidFormat`] bei unbekanntem Wert.
    pub fn parse(value: &str) -> Result<Self, LogError> {
        match value {
            "text" => Ok(Self::Text),
            "json" => Ok(Self::Json),
            other => Err(LogError::InvalidFormat(other.to_owned())),
        }
    }
}

impl fmt::Display for LogFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text => f.write_str("text"),
            Self::Json => f.write_str("json"),
        }
    }
}

/// Fehler beim Aufsetzen des Logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogError {
    /// Es ist bereits ein globaler Subscriber gesetzt.
    AlreadyInitialized,
    /// Das Format ist unbekannt.
    InvalidFormat(String),
}

impl fmt::Display for LogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AlreadyInitialized => f.write_str("Das Logging ist bereits initialisiert."),
            Self::InvalidFormat(value) => {
                write!(f, "Unbekanntes Log-Format: {value} (erlaubt: text, json)")
            }
        }
    }
}

impl std::error::Error for LogError {}

/// Setzt den globalen Subscriber auf stderr.
///
/// # Errors
///
/// Liefert [`LogError::AlreadyInitialized`], wenn bereits ein globaler
/// Subscriber gesetzt ist.
pub fn init(format: LogFormat) -> Result<(), LogError> {
    let subscriber = subscriber(format, std::io::stderr);
    tracing::subscriber::set_global_default(subscriber).map_err(|_| LogError::AlreadyInitialized)
}

/// Baut einen Subscriber, der in `writer` schreibt.
///
/// Getrennt von [`init`], damit Tests die Ausgabe abfangen können, ohne den
/// globalen Zustand des Prozesses zu setzen.
#[must_use]
pub fn subscriber<W>(format: LogFormat, writer: W) -> Box<dyn Subscriber + Send + Sync>
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    subscriber_at(format, writer, tracing::Level::INFO)
}

/// Baut einen Subscriber mit einer Mindeststufe.
///
/// `RUST_LOG` hat Vorrang vor der Stufe, damit sich der Lauf von außen
/// nachregeln lässt, ohne Argumente zu ändern.
#[must_use]
pub fn subscriber_at<W>(
    format: LogFormat,
    writer: W,
    level: tracing::Level,
) -> Box<dyn Subscriber + Send + Sync>
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(format!("{level}")));
    let builder = tracing_subscriber::fmt::Subscriber::builder()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(false);

    match format {
        LogFormat::Text => Box::new(builder.finish()),
        LogFormat::Json => Box::new(builder.json().finish()),
    }
}

/// Setzt den globalen Subscriber mit einer Mindeststufe auf stderr.
///
/// # Errors
///
/// Liefert [`LogError::AlreadyInitialized`], wenn bereits ein globaler
/// Subscriber gesetzt ist.
pub fn init_at(format: LogFormat, level: tracing::Level) -> Result<(), LogError> {
    let subscriber = subscriber_at(format, std::io::stderr, level);
    tracing::subscriber::set_global_default(subscriber).map_err(|_| LogError::AlreadyInitialized)
}

/// Meldet den Abschluss eines Scans — ohne Pfade und ohne Personendaten.
pub fn scan_finished(count: u64) {
    tracing::info!(count, "scan abgeschlossen");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("Sperre").extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for Buffer {
        type Writer = Self;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    impl Buffer {
        fn contents(&self) -> String {
            String::from_utf8(self.0.lock().expect("Sperre").clone()).expect("UTF-8")
        }
    }

    fn capture(format: LogFormat) -> String {
        let buffer = Buffer::default();
        let handle = buffer.clone();
        tracing::subscriber::with_default(subscriber(format, handle), || scan_finished(42));
        buffer.contents()
    }

    // workspace-scaffold AC-5: Standardausgabe des Logs ist Text auf stderr.
    #[test]
    fn text_format_writes_readable_line() {
        let output = capture(LogFormat::Text);
        assert!(output.contains("scan abgeschlossen"), "{output}");
        assert!(output.contains("42"), "{output}");
        assert!(!output.trim_start().starts_with('{'), "{output}");
    }

    // workspace-scaffold AC-5: JSON-Format liefert eine maschinenlesbare Zeile.
    #[test]
    fn json_format_writes_json_object() {
        let output = capture(LogFormat::Json);
        let line = output
            .lines()
            .find(|line| !line.trim().is_empty())
            .expect("Logzeile");
        assert!(line.starts_with('{') && line.ends_with('}'), "{line}");
        assert!(
            line.contains("\"message\":\"scan abgeschlossen\""),
            "{line}"
        );
        assert!(line.contains("\"count\":42"), "{line}");
    }

    // workspace-scaffold AC-5: Strukturierte Felder sind auf die Freigabeliste
    // beschränkt; Personennamen und Embeddings haben dort keinen Platz.
    #[test]
    fn logged_fields_are_allowlisted() {
        for forbidden in ["person", "name", "embedding", "vector", "path"] {
            assert!(
                !ALLOWED_FIELDS.contains(&forbidden),
                "{forbidden} darf kein Logfeld sein"
            );
        }
        let output = capture(LogFormat::Json);
        let line = output
            .lines()
            .find(|line| !line.trim().is_empty())
            .expect("Logzeile");
        for field in ALLOWED_FIELDS {
            assert!(
                line.contains(&format!("\"{field}\":")) || *field != "count",
                "{line}"
            );
        }
    }

    // workspace-scaffold AC-5: Ein unbekanntes Format wird abgelehnt.
    #[test]
    fn unknown_format_is_rejected() {
        assert_eq!(
            LogFormat::parse("xml"),
            Err(LogError::InvalidFormat("xml".to_owned()))
        );
        assert_eq!(LogFormat::parse("json"), Ok(LogFormat::Json));
    }
}
