//! Infrastruktur von PhotoPersons: Konfiguration und Logging.
//!
//! Beides sind Randbelange, die keine Fachlogik enthalten. Sie werden hier
//! gebündelt, damit die Adapter und das CLI sie nicht doppelt aufsetzen.

pub mod config;
pub mod logging;

pub use config::{
    Backend, Category, Channel, Clustering, Confidence, Config, ConfigError, Database, Detector,
    Embedding, Limit, Limits, Method, Models,
};
pub use logging::{
    ALLOWED_FIELDS, LogError, LogFormat, init, init_at, scan_finished, subscriber, subscriber_at,
};
