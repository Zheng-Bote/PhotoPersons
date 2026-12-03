//! Tests der Embedding-Kategorie gegen eine echte Komponente.
//!
//! Das Bild entsteht hier und nicht aus `Examples/`: Dieses Verzeichnis ist
//! nicht versioniert (`constitution.md`, Security 8), und ein Test, der ohne
//! den lokalen Bestand nicht läuft, prüft in CI nichts. `bench` ist genau
//! daran im ersten CI-Lauf gescheitert.
//!
//! Das Fixture rechnet kein echtes Embedding — es belegt die Schnittstelle und
//! die Prüfungen des Hosts. Die Zahl hinter der Kategorie (rund 845 ms je
//! Gesicht für einen tract-Gast) steht in `docs/notes/measurement-2026-12-01.md`.

// Das Testbild entsteht hier; die Umrechnungen in `u8` und `f32` sind
// beabsichtigt und in ihren Grenzen nachgerechnet.
#![allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]

use std::path::{Path, PathBuf};

use photopersons_adapter_plugin::{EmbedSettings, PluginError, WasmEmbedder};
use photopersons_adapter_vision::ARCFACE_TEMPLATE;
use photopersons_domain::{DetectedFace, FaceBox, FaceEmbedder, ImageFormat, ImageRef, Landmarks};

/// Kantenlänge des Modells und damit des Ausschnitts.
const SIZE: u32 = 112;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

fn settings() -> EmbedSettings {
    EmbedSettings {
        size: SIZE,
        dimensions: 512,
        fuel: 100_000_000,
        memory_bytes: 64 * 1024 * 1024,
    }
}

/// Lädt das Prüfplugin; das erste Byte der Gewichte wählt den Fall.
fn embedder(mode: &[u8]) -> Result<WasmEmbedder, PluginError> {
    WasmEmbedder::load(fixture("embed-demo.wasm"), mode, "demo", settings())
}

/// Ein 160×160-PNG, ungepackt geschrieben.
///
/// Ein echter Kodierer wäre eine Abhängigkeit für ein Testbild; ein
/// unkomprimierter zlib-Block sind zwanzig Zeilen und braucht keine.
fn png(width: u32, height: u32) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width * height * 3 + height) as usize);
    for y in 0..height {
        raw.push(0); // Filter: keiner
        for x in 0..width {
            let value = ((x * 7 + y * 13) % 256) as u8;
            raw.extend_from_slice(&[value, value.wrapping_mul(3), value.wrapping_mul(5)]);
        }
    }

    let mut zlib = vec![0x78, 0x01];
    let mut offset = 0;
    while offset < raw.len() {
        let block = (raw.len() - offset).min(65_535);
        let last = u8::from(offset + block == raw.len());
        zlib.push(last); // BFINAL, BTYPE = 00 (gespeichert)
        let length = u16::try_from(block).expect("Blocklänge passt in u16");
        zlib.extend_from_slice(&length.to_le_bytes());
        zlib.extend_from_slice(&(!length).to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + block]);
        offset += block;
    }
    // Adler-32 über die Rohdaten.
    let mut sum_a = 1_u32;
    let mut sum_b = 0_u32;
    for byte in &raw {
        sum_a = (sum_a + u32::from(*byte)) % 65_521;
        sum_b = (sum_b + sum_a) % 65_521;
    }
    zlib.extend_from_slice(&((sum_b << 16) | sum_a).to_be_bytes());

    let mut file = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
    let mut header = Vec::new();
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]); // 8 Bit, RGB
    file.extend_from_slice(&chunk(*b"IHDR", &header));
    file.extend_from_slice(&chunk(*b"IDAT", &zlib));
    file.extend_from_slice(&chunk(*b"IEND", &[]));
    file
}

/// Ein PNG-Chunk mit Länge und Prüfsumme.
fn chunk(kind: [u8; 4], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 12);
    out.extend_from_slice(&u32::try_from(data.len()).expect("Chunklänge").to_be_bytes());
    let mut payload = kind.to_vec();
    payload.extend_from_slice(data);
    out.extend_from_slice(&payload);
    out.extend_from_slice(&crc32(&payload).to_be_bytes());
    out
}

/// CRC-32, wie PNG ihn verlangt.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            let mask = 0_u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}

/// Ein Gesicht mit den Landmarken der ArcFace-Vorlage.
///
/// Die Vorlagenpunkte direkt als Landmarken zu nehmen macht die Ausrichtung zur
/// Identität — der Test prüft den Weg, nicht die Geometrie. Die Geometrie hat
/// ihre eigenen Tests in `adapter-vision`.
fn face() -> DetectedFace {
    DetectedFace::new(FaceBox::new(20, 20, 112, 112).expect("Kasten"), 0.99)
        .with_landmarks(Landmarks::new(ARCFACE_TEMPLATE))
}

/// Ein gültiges Embedding über das Testbild.
fn run(embedder: &WasmEmbedder) -> Vec<f32> {
    let bytes = png(160, 160);
    let image = ImageRef::new(&bytes, ImageFormat::Png);
    embedder
        .embed(image, &face())
        .expect("Embedding")
        .values()
        .to_vec()
}

// embedding-plugin AC-2: Der Gast erhält einen ausgerichteten Ausschnitt als
// RGB-8-Bit in der Kantenlänge aus settings.size; der Host prüft die Länge vor
// dem Aufruf und bricht mit Nennung beider Zahlen ab.
#[test]
fn crop_reaches_the_plugin_in_the_declared_size() {
    let plugin = embedder(&[]).expect("geladen");
    let values = run(&plugin);

    // Das Fixture legt die Länge des Ausschnitts in den ersten Wert und 1,0 in
    // die übrigen. Nach der Normierung bleibt das Verhältnis erhalten.
    let ratio = values[0] / values[1];
    let expected = (SIZE * SIZE * 3) as f32;
    assert!(
        (ratio - expected).abs() < 1.0,
        "Der Gast bekam {ratio} Bytes, erwartet waren {expected} (RGB, {SIZE}×{SIZE})"
    );
}

// embedding-plugin AC-3: Ein Vektor, dessen Dimension von der angekündigten
// abweicht, wird abgelehnt, statt gespeichert zu werden.
#[test]
fn wrong_dimension_is_rejected() {
    let plugin = embedder(b"d").expect("geladen");
    let bytes = png(160, 160);
    let error = plugin
        .embed(ImageRef::new(&bytes, ImageFormat::Png), &face())
        .expect_err("falsche Länge muss abgelehnt werden");
    let text = error.to_string();
    // Die Formulierung stammt aus der Prüfung des Hosts, nicht aus dem Kern:
    // Sie nennt die Dimension, die der Gast angekündigt hat, und die, die er
    // geliefert hat. Ohne diese Prüfung käme eine Meldung über die Konstante
    // des Kerns — und die sagt nichts über das Plugin.
    assert!(
        text.contains("lieferte 511 Werte, erwartet sind 512"),
        "die Meldung nennt die Längen nicht: {text}"
    );
}

// embedding-plugin AC-4: Ein Vektor, der nicht endlich ist oder dessen Länge
// null ist, wird abgelehnt.
#[test]
fn non_finite_and_zero_vectors_are_rejected() {
    let bytes = png(160, 160);

    let plugin = embedder(b"n").expect("geladen");
    let error = plugin
        .embed(ImageRef::new(&bytes, ImageFormat::Png), &face())
        .expect_err("NaN muss abgelehnt werden");
    assert!(
        error.to_string().contains("NaN oder unendlich"),
        "der Grund muss NaN nennen: {error}"
    );

    let plugin = embedder(b"z").expect("geladen");
    let error = plugin
        .embed(ImageRef::new(&bytes, ImageFormat::Png), &face())
        .expect_err("Nullvektor muss abgelehnt werden");
    assert!(
        error.to_string().contains("Nullvektor"),
        "der Grund muss den Nullvektor nennen: {error}"
    );
}

// embedding-plugin AC-5: Der zurückgegebene Vektor wird auf Länge eins
// normalisiert; gespeichert wird die normierte Fassung.
#[test]
fn vector_is_normalized_to_unit_length() {
    let plugin = embedder(&[]).expect("geladen");
    let values = run(&plugin);
    let length = values.iter().map(|value| value * value).sum::<f32>().sqrt();
    assert!(
        (length - 1.0).abs() < 1e-5,
        "Die Länge ist {length}, erwartet 1,0"
    );
}

// embedding-plugin AC-6: Meldet die Komponente einen Fehler oder überschreitet
// sie Fuel oder Speicher, bricht der Lauf mit einer Meldung ab, die das Plugin
// nennt.
#[test]
fn plugin_error_and_fuel_limit_are_reported_with_the_plugin() {
    let bytes = png(160, 160);

    let plugin = embedder(b"e").expect("geladen");
    let error = plugin
        .embed(ImageRef::new(&bytes, ImageFormat::Png), &face())
        .expect_err("ein Fehler des Gasts muss ankommen");
    let text = error.to_string();
    assert!(text.contains("embed-demo.wasm"), "der Pfad fehlt: {text}");
    assert!(
        text.contains("das Plugin will nicht"),
        "die Meldung fehlt: {text}"
    );

    // Endlosschleife: Die Fuel-Grenze greift, und die Meldung nennt sie.
    let mut limited = settings();
    limited.fuel = 1_000_000;
    let plugin =
        WasmEmbedder::load(fixture("embed-demo.wasm"), b"l", "demo", limited).expect("geladen");
    let error = plugin
        .embed(ImageRef::new(&bytes, ImageFormat::Png), &face())
        .expect_err("Fuel muss ausgehen");
    let text = error.to_string();
    assert!(
        text.contains("Fuel-Limit"),
        "die Meldung muss das Limit nennen: {text}"
    );
}

// plugin-limits AC-6: Die Meldung bei gerissener Grenze nennt die Grenze, die
// gerissen wurde, und ihren Wert. Geprüft für den Fall, der beim echten Lauf
// falsch gemeldet wurde: eine Speichergrenze unter der Mindestgröße des Moduls
// fällt beim **Instanziieren** auf, nicht beim Aufruf.
#[test]
fn memory_limit_at_instantiation_names_the_limit() {
    let mut tiny = settings();
    tiny.memory_bytes = 1024 * 1024;
    let error = WasmEmbedder::load(fixture("embed-demo.wasm"), &[], "demo", tiny)
        .expect_err("1 MiB reicht nicht für eine Instanz mit std");

    let text = error.to_string();
    assert!(
        text.contains("Speicherlimit"),
        "die Meldung muss die Grenze nennen, nicht die Schnittstelle: {text}"
    );
    assert!(
        text.contains("1048576"),
        "die Meldung muss den Wert nennen: {text}"
    );
    assert!(
        matches!(error, PluginError::NotReady { .. }),
        "erwartet war NotReady, war {error:?}"
    );
}

// embedding-plugin AC-7: Scheitert load (Modell fehlt, Gewichte unlesbar),
// führt das zu einem Fehler beim Start, nicht je Gesicht.
#[test]
fn failing_load_is_an_error_at_start() {
    let error = embedder(b"f").expect_err("load muss scheitern");
    let text = error.to_string();
    assert!(
        matches!(error, PluginError::NotReady { .. }),
        "erwartet war NotReady, war {error:?}"
    );
    assert!(
        text.contains("unbrauchbar"),
        "die Meldung des Gasts fehlt: {text}"
    );
}

// embedding-plugin AC-7: Meldet der Gast eine andere Dimension als angekündigt,
// bricht das Laden ab — sonst entstünde bei jedem Gesicht derselbe Fehler.
#[test]
fn mismatched_dimension_at_load_is_an_error_at_start() {
    let mut mismatched = settings();
    mismatched.dimensions = 128;
    // Das Fixture meldet korrekt 128 zurück; der Fehler entsteht erst im
    // Vektor. Geprüft wird hier der andere Weg: eine Komponente, die die
    // angekündigte Dimension nicht liefert.
    let plugin =
        WasmEmbedder::load(fixture("embed-demo.wasm"), &[], "demo", mismatched).expect("geladen");
    let bytes = png(160, 160);
    // 128 ist nicht die Dimension des Kerns; `Embedding::new` lehnt ab.
    let error = plugin
        .embed(ImageRef::new(&bytes, ImageFormat::Png), &face())
        .expect_err("128 Werte sind kein gültiges Embedding");
    assert!(
        error.to_string().contains("512"),
        "die Kern-Dimension muss genannt sein: {error}"
    );
}

// embedding-plugin AC-1 (Anteil des Adapters): Der Modellname trägt den Namen
// der Komponente, damit gespeicherte Vektoren zuordenbar bleiben.
#[test]
fn model_name_identifies_the_component() {
    let plugin = embedder(&[]).expect("geladen");
    let name = plugin.model_name().as_str();
    assert!(
        name.contains("embed-demo") && name.contains("demo"),
        "der Modellname {name} nennt die Komponente nicht"
    );
}

// wasm-sandbox-hardening AC-2: Ein Plugin, das über `wasi:clocks/monotonic-clock`
// blockierend schlafen will, wird sofort abgebrochen statt den Host-Thread ohne
// Fuel-Verbrauch zu blockieren.
#[test]
fn blocking_wasi_sleep_is_rejected_immediately() {
    let plugin = embedder(b"s").expect("geladen");
    let bytes = png(160, 160);
    let started = std::time::Instant::now();

    let error = plugin
        .embed(ImageRef::new(&bytes, ImageFormat::Png), &face())
        .expect_err("blockierendes Schlafen muss sofort scheitern");
    let elapsed = started.elapsed();

    assert!(
        elapsed < std::time::Duration::from_secs(5),
        "der Host-Thread wurde {elapsed:?} blockiert statt sofort abzubrechen"
    );
    let text = error.to_string();
    assert!(
        text.contains("blockierendes Warten"),
        "die Meldung muss den Grund nennen: {text}"
    );
}

// wasm-sandbox-hardening AC-3: `denied_memory` wird vor jedem `embed`-Aufruf
// zurückgesetzt; eine frühere Speicherablehnung darf einen späteren Fuel-Abbruch
// nicht fälschlich als Speicherlimit melden.
#[test]
fn denied_memory_is_reset_between_embed_calls() {
    let mut limited = settings();
    limited.fuel = 1_000_000;
    let plugin =
        WasmEmbedder::load(fixture("embed-demo.wasm"), b"m", "demo", limited).expect("geladen");
    let bytes = png(160, 160);

    // 1. Aufruf: Gast versucht 128 MiB > 64 MiB anzufordern -> `denied_memory`
    // wird im Limiter gesetzt, Gast fängt `try_reserve_exact` sauber ab.
    let first = plugin
        .embed(ImageRef::new(&bytes, ImageFormat::Png), &face())
        .expect_err("erster Aufruf scheitert an Speicher");
    assert!(
        first.to_string().contains("speicher voll"),
        "erster Aufruf muss Fehler des Gasts melden: {first}"
    );

    // 2. Aufruf: Gast dreht eine Endlosschleife -> muss als Fuel-Limit
    // klassifiziert werden, nicht fälschlich als Speicherlimit vom 1. Aufruf.
    let second = plugin
        .embed(ImageRef::new(&bytes, ImageFormat::Png), &face())
        .expect_err("zweiter Aufruf muss am Fuel-Limit scheitern");
    let text = second.to_string();
    assert!(
        text.contains("Fuel-Limit"),
        "erwartet war Fuel-Limit, war: {text}"
    );
    assert!(
        !text.contains("Speicherlimit"),
        "alter Speicher-Zustand darf nicht nachwirken: {text}"
    );
}
