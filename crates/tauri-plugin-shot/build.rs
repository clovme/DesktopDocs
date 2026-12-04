const COMMANDS: &[&str] = &["start", "info", "ready", "window_at", "commit", "cancel"];

fn main() {
    tauri_plugin::Builder::new(COMMANDS).build();
}