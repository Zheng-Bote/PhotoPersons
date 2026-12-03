//! Gesichts-Embeddings und die Kennung des Modells, das sie erzeugt hat.

use crate::error::DomainError;

/// Vorgeschriebene Dimension eines ArcFace-Embeddings.
pub const EMBEDDING_DIMENSIONS: usize = 512;

/// Name des Modells, das ein Embedding erzeugt hat.
///
/// Das Embedding trägt den Namen mit, damit ein Modellwechsel nachvollziehbar
/// bleibt: Vektoren verschiedener Modelle sind nicht vergleichbar
/// (`constitution.md`, Architektur 6).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModelName(String);

impl ModelName {
    /// Legt einen Modellnamen an.
    ///
    /// # Errors
    ///
    /// Liefert [`DomainError::EmptyModelName`], wenn der Name leer ist oder nur
    /// aus Leerraum besteht.
    pub fn new(name: impl Into<String>) -> Result<Self, DomainError> {
        let name = name.into();
        if name.trim().is_empty() {
            return Err(DomainError::EmptyModelName);
        }
        Ok(Self(name))
    }

    /// Der Name als Zeichenkette.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for ModelName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Ein Gesichts-Embedding mit Herkunftsangabe.
#[derive(Debug, Clone, PartialEq)]
pub struct Embedding {
    values: Vec<f32>,
    model: ModelName,
}

impl Embedding {
    /// Legt ein Embedding an und prüft Standard-Dimension (512) und Wertebereich.
    ///
    /// # Errors
    ///
    /// Liefert [`DomainError::EmbeddingDimensions`], wenn die Länge nicht
    /// [`EMBEDDING_DIMENSIONS`] ist, und [`DomainError::NonFiniteEmbedding`],
    /// wenn ein Wert NaN oder unendlich ist.
    pub fn new(values: Vec<f32>, model: ModelName) -> Result<Self, DomainError> {
        Self::with_dimensions(values, EMBEDDING_DIMENSIONS, model)
    }

    /// Legt ein Embedding mit ausdrücklich erwarteter Dimension an.
    ///
    /// # Errors
    ///
    /// Liefert [`DomainError::EmbeddingDimensions`], wenn `expected == 0` ist
    /// oder die Länge nicht `expected` entspricht, und
    /// [`DomainError::NonFiniteEmbedding`] bei NaN/Inf.
    pub fn with_dimensions(
        values: Vec<f32>,
        expected: usize,
        model: ModelName,
    ) -> Result<Self, DomainError> {
        if expected == 0 || values.len() != expected {
            return Err(DomainError::EmbeddingDimensions {
                expected,
                actual: values.len(),
            });
        }
        if values.iter().any(|value| !value.is_finite()) {
            return Err(DomainError::NonFiniteEmbedding);
        }
        Ok(Self { values, model })
    }

    /// Rekonstruiert ein gespeichertes Embedding beliebiger positiver Dimension.
    ///
    /// Ein Modellwechsel kann eine andere Dimension erzeugen; beim Laden aus
    /// dem Bestand bleibt die gespeicherte Länge erhalten, solange sie nicht
    /// leer ist und alle Werte endlich sind (`constitution.md`, Architektur 4).
    ///
    /// # Errors
    ///
    /// Liefert [`DomainError::EmbeddingDimensions`] bei leerem Vektor und
    /// [`DomainError::NonFiniteEmbedding`] bei nicht-endlichen Werten.
    pub fn from_stored(values: Vec<f32>, model: ModelName) -> Result<Self, DomainError> {
        if values.is_empty() {
            return Err(DomainError::EmbeddingDimensions {
                expected: EMBEDDING_DIMENSIONS,
                actual: 0,
            });
        }
        if values.iter().any(|value| !value.is_finite()) {
            return Err(DomainError::NonFiniteEmbedding);
        }
        Ok(Self { values, model })
    }

    /// Legt ein Embedding an und skaliert es auf Länge 1 (Standard-Dimension 512).
    ///
    /// Gesichts-Embeddings werden über den Winkel verglichen, nicht über den
    /// Abstand. Ein Vektor mit beliebiger Länge wäre dafür unbrauchbar — und
    /// zwar unauffällig, weil die Zahlen plausibel bleiben.
    ///
    /// # Errors
    ///
    /// Liefert dieselben Varianten wie [`Embedding::new`]; zusätzlich
    /// [`DomainError::EmptyEmbedding`], wenn die Länge des Vektors null ist und
    /// sich deshalb nicht auf eins skalieren lässt.
    pub fn normalized(values: Vec<f32>, model: ModelName) -> Result<Self, DomainError> {
        Self::normalized_with_dimensions(values, EMBEDDING_DIMENSIONS, model)
    }

    /// Legt ein Embedding mit ausdrücklich erwarteter Dimension an und skaliert
    /// es auf Länge 1.
    ///
    /// # Errors
    ///
    /// Wie [`Embedding::with_dimensions`]; zusätzlich
    /// [`DomainError::EmptyEmbedding`] für den Nullvektor.
    pub fn normalized_with_dimensions(
        values: Vec<f32>,
        expected: usize,
        model: ModelName,
    ) -> Result<Self, DomainError> {
        let mut embedding = Self::with_dimensions(values, expected, model)?;
        let mut norm_squared = 0.0_f32;
        for value in &embedding.values {
            norm_squared += value * value;
        }
        let norm = norm_squared.sqrt();
        if !norm.is_finite() || norm <= f32::EPSILON {
            return Err(DomainError::EmptyEmbedding);
        }
        for value in &mut embedding.values {
            *value /= norm;
        }
        Ok(embedding)
    }

    /// Die Vektorwerte.
    #[must_use]
    pub fn values(&self) -> &[f32] {
        &self.values
    }

    /// Die Länge des Vektors.
    #[must_use]
    pub fn length(&self) -> f32 {
        self.values
            .iter()
            .map(|value| value * value)
            .sum::<f32>()
            .sqrt()
    }

    /// Das Modell, das diesen Vektor erzeugt hat.
    #[must_use]
    pub fn model(&self) -> &ModelName {
        &self.model
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> ModelName {
        ModelName::new("arcface.onnx").expect("Modellname")
    }

    // workspace-scaffold AC-2: Der Kern prüft die Embedding-Dimension selbst,
    // bevor ein Adapter speichert.
    #[test]
    fn wrong_dimension_is_rejected() {
        let result = Embedding::new(vec![0.0; 128], model());
        assert_eq!(
            result,
            Err(DomainError::EmbeddingDimensions {
                expected: 512,
                actual: 128
            })
        );
    }

    // workspace-scaffold AC-2: Nicht-endliche Werte gelangen nicht in den Kern.
    #[test]
    fn non_finite_value_is_rejected() {
        let mut values = vec![0.1; EMBEDDING_DIMENSIONS];
        values[7] = f32::NAN;
        assert_eq!(
            Embedding::new(values, model()),
            Err(DomainError::NonFiniteEmbedding)
        );
    }

    // workspace-scaffold AC-2: Ein gültiges Embedding trägt sein Modell.
    #[test]
    fn valid_embedding_keeps_model() {
        let embedding =
            Embedding::new(vec![0.0; EMBEDDING_DIMENSIONS], model()).expect("gültiges Embedding");
        assert_eq!(embedding.model().as_str(), "arcface.onnx");
        assert_eq!(embedding.values().len(), EMBEDDING_DIMENSIONS);
    }

    // workspace-scaffold AC-2: Leerer Modellname wird abgelehnt.
    #[test]
    fn empty_model_name_is_rejected() {
        assert_eq!(ModelName::new("   "), Err(DomainError::EmptyModelName));
    }

    // face-embedding AC-4: Ein Vektor wird auf Länge eins skaliert; die Richtung
    // bleibt erhalten, weil nur gestreckt wird.
    #[test]
    fn normalized_vector_has_unit_length() {
        let mut values = vec![0.0_f32; EMBEDDING_DIMENSIONS];
        values[0] = 3.0;
        values[1] = 4.0;

        let embedding = Embedding::normalized(values, model()).expect("normalisiert");
        assert!(
            (embedding.length() - 1.0).abs() < 1e-5,
            "{}",
            embedding.length()
        );
        assert!((embedding.values()[0] - 0.6).abs() < 1e-5);
        assert!((embedding.values()[1] - 0.8).abs() < 1e-5);
    }

    // face-embedding AC-4: Ein Nullvektor lässt sich nicht skalieren und wird
    // abgelehnt, statt als Einheitsvektor aus Nullen gespeichert zu werden.
    #[test]
    fn zero_vector_is_rejected() {
        let values = vec![0.0_f32; EMBEDDING_DIMENSIONS];
        assert_eq!(
            Embedding::normalized(values, model()),
            Err(DomainError::EmptyEmbedding)
        );
    }

    // face-embedding AC-4: Falsche Dimension und nicht-endliche Werte werden
    // auch beim Normalisieren abgelehnt.
    #[test]
    fn normalized_vector_is_validated() {
        assert_eq!(
            Embedding::normalized(vec![1.0; 8], model()),
            Err(DomainError::EmbeddingDimensions {
                expected: 512,
                actual: 8
            })
        );

        let mut values = vec![1.0_f32; EMBEDDING_DIMENSIONS];
        values[9] = f32::INFINITY;
        assert_eq!(
            Embedding::normalized(values, model()),
            Err(DomainError::NonFiniteEmbedding)
        );
    }

    // cli-pipeline-correctness AC-4: Konfigurierbare Dimensionen jenseits von
    // 512 werden validiert, normalisiert und gegen abweichende Längen geschützt.
    #[test]
    fn custom_dimensions_are_supported_and_validated() {
        let mut values = vec![0.0_f32; 128];
        values[0] = 3.0;
        values[1] = 4.0;
        let small =
            Embedding::normalized_with_dimensions(values, 128, model()).expect("128-dim Vektor");
        assert_eq!(small.values().len(), 128);
        assert!((small.length() - 1.0).abs() < 1e-5);

        let stored = Embedding::from_stored(small.values().to_vec(), model()).expect("gespeichert");
        assert_eq!(stored.values().len(), 128);
        assert!(Embedding::from_stored(Vec::new(), model()).is_err());

        let big = Embedding::normalized(
            {
                let mut v = vec![0.0_f32; EMBEDDING_DIMENSIONS];
                v[0] = 1.0;
                v
            },
            model(),
        )
        .expect("512-dim Vektor");
        assert!(
            (crate::cosine_distance(&small, &big) - 2.0).abs() < f32::EPSILON,
            "abweichende Dimensionen müssen maximalen Abstand 2.0 liefern"
        );
    }
}
