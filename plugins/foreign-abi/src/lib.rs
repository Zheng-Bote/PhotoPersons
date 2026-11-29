//! Gegenprobe für AC-2: eine gültige Komponente mit fremder Schnittstelle.

wit_bindgen::generate!({
    world: "formatter",
    path: "wit/formatter.wit",
});

struct Other;

impl Guest for Other {
    fn format(text: String) -> String {
        text
    }
}

export!(Other);
