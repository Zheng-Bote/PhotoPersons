//! Prüfplugin für die Embedding-Kategorie.
//!
//! **Kein Modell, keine Qualität.** Es rechnet nichts, was Gesichter trennt: Es
//! streut die Ausschnitt-Bytes in einen Vektor. Es soll belegen, dass die
//! Schnittstelle trägt und der Host die Antwort prüft — nicht, dass ein
//! Embedding gut ist.
//!
//! # Der Schalter
//!
//! Damit ein einziges Fixture alle Ablehnungen prüfen kann, wählt das **erste
//! Byte der übergebenen Gewichte** den Fall. Im Betrieb kommt dort der Inhalt
//! von `[plugins] embedding_model`; in den Tests ist es ein einzelnes Byte.
//!
//! | erstes Byte | Verhalten |
//! |---|---|
//! | leer oder `0` | gültiger Vektor der angekündigten Dimension |
//! | `b'd'` | Vektor falscher Länge |
//! | `b'n'` | Vektor mit `NaN` |
//! | `b'z'` | Nullvektor |
//! | `b'e'` | Meldung als Fehler |
//! | `b'l'` | Endlosschleife (prüft die Fuel-Grenze) |
//! | `b's'` | blockierendes Schlafen (prüft das WASI-Sleep-Verbot) |
//! | `b'm'` | erst Speicher-Ablehnung, beim zweiten Aufruf Endlosschleife |
//! | `b'f'` | `load` scheitert |
//!
//! Bauen: `cargo build --target wasm32-wasip2 --release` (siehe
//! `plugins/README.md`).

wit_bindgen::generate!({
    world: "embedder",
    path: "../../wit/embedder.wit",
});

struct Demo;

/// Der gewählte Fall, aus dem ersten Byte der Gewichte gelesen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    WrongLength,
    NotFinite,
    Zero,
    Fail,
    Spin,
    Sleep,
    OomThenSpin,
}

/// Was `load` getan hat; `embed` verhält sich danach.
///
/// `Mutex` statt `static mut`: Ein Gast ist zwar ein Thread, aber `unsafe` für
/// eine Ablage wäre Aufwand ohne Gewinn — und das Projekt verbietet es sich
/// sonst überall.
static STATE: std::sync::Mutex<Option<(Mode, u32)>> = std::sync::Mutex::new(None);
static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl Guest for Demo {
    fn load(model: Vec<u8>, settings: Settings) -> Result<u32, String> {
        let mode = match model.first() {
            Some(b'd') => Mode::WrongLength,
            Some(b'n') => Mode::NotFinite,
            Some(b'z') => Mode::Zero,
            Some(b'e') => Mode::Fail,
            Some(b'l') => Mode::Spin,
            Some(b's') => Mode::Sleep,
            Some(b'm') => Mode::OomThenSpin,
            Some(b'f') => return Err("die Gewichte sind unbrauchbar".to_owned()),
            _ => Mode::Normal,
        };
        CALLS.store(0, std::sync::atomic::Ordering::Relaxed);
        *STATE.lock().expect("Sperre") = Some((mode, settings.dimensions));
        Ok(settings.dimensions)
    }

    fn embed(crop: Vec<u8>) -> Result<Vec<f32>, String> {
        let (mode, dimensions) = STATE.lock().expect("Sperre").expect("load vor embed");

        match mode {
            Mode::Fail => Err("das Plugin will nicht".to_owned()),
            Mode::Spin => loop {
                std::hint::black_box(crop.len());
            },
            Mode::Sleep => {
                std::thread::sleep(std::time::Duration::from_secs(60));
                Ok(vec![1.0; dimensions as usize])
            }
            Mode::OomThenSpin => {
                let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if call == 0 {
                    let mut buf = Vec::<u8>::new();
                    if buf.try_reserve_exact(128 * 1024 * 1024).is_err() {
                        return Err("speicher voll".to_owned());
                    }
                    Ok(vec![1.0; dimensions as usize])
                } else {
                    loop {
                        std::hint::black_box(crop.len());
                    }
                }
            }
            Mode::Zero => Ok(vec![0.0; dimensions as usize]),
            mode => {
                let length = match mode {
                    Mode::WrongLength => dimensions.saturating_sub(1),
                    _ => dimensions,
                };
                // Der erste Wert trägt die Länge des Ausschnitts, der Rest ist
                // eins. Nach der Normierung im Host bleibt das Verhältnis
                // erhalten — damit lässt sich prüfen, was der Gast tatsächlich
                // bekommen hat, ohne dass der Host dafür etwas verraten müsste.
                let mut values = vec![1.0_f32; length as usize];
                if let Some(first) = values.first_mut() {
                    *first = crop.len() as f32;
                }
                if mode == Mode::NotFinite {
                    values[0] = f32::NAN;
                }
                Ok(values)
            }
        }
    }
}

export!(Demo);
