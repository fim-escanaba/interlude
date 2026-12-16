fn main() {
    // sqlx::migrate! embeds the migrations at compile time; rebuild when they change.
    println!("cargo:rerun-if-changed=migrations");

    // Generates the Windows resources (icon from icons/icon.ico, ProductName and
    // FileDescription from tauri.conf.json's productName) and the build context
    // that tauri::generate_context! reads.
    tauri_build::build();
}
