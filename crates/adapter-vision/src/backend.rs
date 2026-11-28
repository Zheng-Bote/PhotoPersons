//! Wahl des Ausführungsorts.
//!
//! Die Konfiguration nennt ein Backend; hier wird daraus ein
//! Ausführungsort (Execution Provider) oder eine begründete Ablehnung.
//!
//! Zwei Regeln gelten:
//!
//! - **`auto` fällt zurück.** Wer nichts verlangt, bekommt das beste
//!   verfügbare Backend und sonst CPU. Ein Rückfall ist hier kein Fehler,
//!   sondern die Zusage, dass das Werkzeug ohne GPU vollständig nutzbar bleibt
//!   (`constitution.md`, Strikte Regeln 10).
//! - **Ein ausdrücklicher Wunsch wird nicht stillschweigend erfüllt.** Wer
//!   `metal` verlangt und es nicht bekommt, erfährt das — mit dem Hinweis, dass
//!   der GPU-Support beim Bauen eingeschaltet werden muss.
//!
//! GPU-Backends sind Cargo-Features (`coreml`, `cuda`, `rocm`, `openvino`).
//! Ohne sie baut das Projekt nur mit CPU — portabel, ohne plattformspezifische
//! Bibliotheken.

use std::fmt;

use photopersons_domain::VisionError;

/// Ein gewünschtes Backend aus der Konfiguration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requested {
    /// Bestes verfügbares Backend, sonst CPU.
    Auto,
    /// Nur CPU.
    Cpu,
    /// Metal beziehungsweise CoreML auf Apple Silicon.
    Metal,
    /// CUDA auf Linux.
    Cuda,
    /// ROCm auf Linux.
    Rocm,
    /// OpenVINO auf Linux.
    OpenVino,
}

impl Requested {
    /// Liest den Namen aus der Konfiguration.
    ///
    /// # Errors
    ///
    /// Liefert [`VisionError::Inference`] bei unbekanntem Namen.
    pub fn parse(name: &str) -> Result<Self, VisionError> {
        match name {
            "auto" => Ok(Self::Auto),
            "cpu" => Ok(Self::Cpu),
            "metal" => Ok(Self::Metal),
            "cuda" => Ok(Self::Cuda),
            "rocm" => Ok(Self::Rocm),
            "openvino" => Ok(Self::OpenVino),
            other => Err(VisionError::Inference(format!(
                "Unbekanntes Backend: {other} (erlaubt: auto, cpu, metal, cuda, rocm, openvino)"
            ))),
        }
    }
}

impl fmt::Display for Requested {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Auto => "auto",
            Self::Cpu => "cpu",
            Self::Metal => "metal",
            Self::Cuda => "cuda",
            Self::Rocm => "rocm",
            Self::OpenVino => "openvino",
        };
        f.write_str(name)
    }
}

/// Ein Ausführungsort, der tatsächlich benutzt wird.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selected {
    /// CPU über ONNX Runtime.
    Cpu,
    /// CoreML auf Apple Silicon (Metal und Neural Engine).
    CoreMl,
    /// CUDA.
    Cuda,
    /// ROCm.
    Rocm,
    /// OpenVINO.
    OpenVino,
}

impl fmt::Display for Selected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Cpu => "cpu",
            Self::CoreMl => "coreml",
            Self::Cuda => "cuda",
            Self::Rocm => "rocm",
            Self::OpenVino => "openvino",
        };
        f.write_str(name)
    }
}

/// Die Ausführungsorte, die für dieses Backend angemeldet werden.
///
/// Der genannte Ort steht vorn; CPU folgt als Rückfall, damit ein Modell mit
/// nicht unterstützten Operatoren nicht komplett scheitert.
pub(crate) fn providers(selected: Selected) -> Vec<ort::ep::ExecutionProviderDispatch> {
    let mut providers: Vec<ort::ep::ExecutionProviderDispatch> = Vec::new();
    match selected {
        Selected::Cpu => {}
        Selected::CoreMl => {
            #[cfg(feature = "coreml")]
            providers.push(ort::ep::CoreML::default().build());
        }
        Selected::Cuda => {
            #[cfg(feature = "cuda")]
            providers.push(ort::ep::CUDA::default().build());
        }
        Selected::Rocm => {
            #[cfg(feature = "rocm")]
            providers.push(ort::ep::ROCm::default().build());
        }
        Selected::OpenVino => {
            #[cfg(feature = "openvino")]
            providers.push(ort::ep::OpenVINO::default().build());
        }
    }
    providers.push(ort::ep::CPU::default().build());
    providers
}

/// Ob ein Ausführungsort in diesem Bau enthalten ist.
#[must_use]
pub const fn compiled_in(backend: Selected) -> bool {
    match backend {
        Selected::Cpu => true,
        Selected::CoreMl => cfg!(feature = "coreml"),
        Selected::Cuda => cfg!(feature = "cuda"),
        Selected::Rocm => cfg!(feature = "rocm"),
        Selected::OpenVino => cfg!(feature = "openvino"),
    }
}

/// Ob ein Ausführungsort auf dieser Plattform überhaupt sinnvoll ist.
#[must_use]
pub const fn supported_here(backend: Selected) -> bool {
    match backend {
        Selected::Cpu => true,
        Selected::CoreMl => cfg!(target_os = "macos"),
        Selected::Cuda | Selected::Rocm | Selected::OpenVino => cfg!(target_os = "linux"),
    }
}

/// Bestes Backend, das dieser Bau auf dieser Plattform anbietet.
#[must_use]
pub fn best_available() -> Selected {
    let candidates = [
        Selected::CoreMl,
        Selected::Cuda,
        Selected::Rocm,
        Selected::OpenVino,
    ];
    for candidate in candidates {
        if compiled_in(candidate) && supported_here(candidate) {
            return candidate;
        }
    }
    Selected::Cpu
}

/// Entscheidet, welches Backend benutzt wird.
///
/// # Errors
///
/// Liefert [`VisionError::ModelUnavailable`], wenn ein ausdrücklich verlangtes
/// Backend nicht enthalten oder auf dieser Plattform nicht verfügbar ist.
pub fn resolve(requested: Requested) -> Result<Selected, VisionError> {
    let target = match requested {
        Requested::Auto => return Ok(best_available()),
        Requested::Cpu => Selected::Cpu,
        Requested::Metal => Selected::CoreMl,
        Requested::Cuda => Selected::Cuda,
        Requested::Rocm => Selected::Rocm,
        Requested::OpenVino => Selected::OpenVino,
    };

    if !supported_here(target) {
        return Err(VisionError::ModelUnavailable(format!(
            "Das Backend `{requested}` ist auf dieser Plattform nicht verfügbar; erlaubt ist hier `cpu`."
        )));
    }
    if !compiled_in(target) {
        return Err(VisionError::ModelUnavailable(format!(
            "Das Backend `{requested}` ist in diesem Bau nicht enthalten. Mit dem Cargo-Feature `{}` bauen, oder `inference.backend = \"auto\"` verwenden.",
            feature_name(target)
        )));
    }

    Ok(target)
}

/// Name des Cargo-Features, das ein Backend einschaltet.
#[must_use]
pub const fn feature_name(backend: Selected) -> &'static str {
    match backend {
        Selected::Cpu => "cpu (immer enthalten)",
        Selected::CoreMl => "coreml",
        Selected::Cuda => "cuda",
        Selected::Rocm => "rocm",
        Selected::OpenVino => "openvino",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // face-detection AC-7: `auto` fällt immer auf etwas Vorhandenes zurück und
    // scheitert nie.
    #[test]
    fn auto_always_resolves() {
        let selected = resolve(Requested::Auto).expect("auto");
        assert!(compiled_in(selected));
        assert!(supported_here(selected));
    }

    // face-detection AC-7: CPU ist immer verfügbar.
    #[test]
    fn cpu_is_always_available() {
        assert_eq!(resolve(Requested::Cpu), Ok(Selected::Cpu));
    }

    // face-detection AC-7: Ein ausdrücklicher Wunsch ohne enthaltenes Feature
    // wird mit einer Meldung abgelehnt, die den Weg nennt.
    #[test]
    fn explicit_backend_without_feature_is_rejected() {
        if cfg!(feature = "cuda") {
            return;
        }
        let error = resolve(Requested::Cuda).expect_err("CUDA nicht gebaut");
        assert!(matches!(error, VisionError::ModelUnavailable(_)));
        let message = error.to_string();
        assert!(message.contains("cuda"), "{message}");
    }

    // face-detection AC-7: Metal verlangt macOS; das ist unabhängig vom Feature
    // geprüft, damit die Meldung stimmt.
    #[test]
    fn metal_is_platform_bound() {
        if cfg!(target_os = "macos") {
            // Auf macOS ist die Plattform passend; ob das Feature gebaut wurde,
            // entscheidet über Erfolg oder Ablehnung.
            let selected = resolve(Requested::Metal);
            assert_eq!(selected.is_ok(), cfg!(feature = "coreml"));
        } else {
            let error = resolve(Requested::Metal).expect_err("kein Metal");
            assert!(error.to_string().contains("metal"));
        }
    }

    // face-detection AC-7: Unbekannte Namen werden abgelehnt, nicht geraten.
    #[test]
    fn unknown_name_is_rejected() {
        assert!(Requested::parse("quantum").is_err());
        assert_eq!(Requested::parse("cpu"), Ok(Requested::Cpu));
        assert_eq!(Requested::parse("auto"), Ok(Requested::Auto));
    }
}
