const COMMANDS: &[&str] = &["start", "cancel"];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}
