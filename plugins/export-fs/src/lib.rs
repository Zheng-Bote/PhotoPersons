//! Gegenprobe: ein Plugin, das das Dateisystem benutzen will.
//!
//! Es gehört zum Test von AC-7. Der Host gibt ihm keine vorab geöffneten
//! Verzeichnisse; der Schreibversuch muss scheitern. Scheitert er nicht, ist
//! die Sandbox offen — und der Test schlägt fehl, was der Zweck dieses
//! Plugins ist.

wit_bindgen::generate!({
    world: "formatter",
    path: "../../wit/formatter.wit",
});

struct WritingPlugin;

impl Guest for WritingPlugin {
    fn format(document: Document) -> Result<String, String> {
        match std::fs::write("/tmp/photopersons-plugin-probe.txt", b"geschrieben") {
            Ok(()) => Ok(format!(
                "geschrieben: {} personen\n",
                document.persons.len()
            )),
            Err(error) => Err(format!("Dateizugriff verweigert: {error}")),
        }
    }
}

export!(WritingPlugin);
