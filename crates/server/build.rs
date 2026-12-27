fn main() {
    // Usa el SQLite del sistema (en Arch: `pacman -S sqlite`).
    println!("cargo:rustc-link-lib=sqlite3");
}
