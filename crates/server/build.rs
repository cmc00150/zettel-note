use std::{env, fmt::Write, fs, path::Path};

fn main() {
    // Usa el SQLite del sistema (en Arch: `pacman -S sqlite`).
    println!("cargo:rustc-link-lib=sqlite3");

    // Incrusta la interfaz: el binario se basta solo.
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/web").canonicalize().expect("falta apps/web");
    println!("cargo:rerun-if-changed={}", web.display());
    let mut out = String::from("static WEB: &[(&str, &[u8])] = &[\n");
    list(&web, &web, &mut out);
    out.push_str("];\n");
    fs::write(Path::new(&env::var("OUT_DIR").unwrap()).join("web.rs"), out).unwrap();
}

fn list(root: &Path, dir: &Path, out: &mut String) {
    let mut entries: Vec<_> = fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() { list(root, &p, out); continue; }
        if p.extension().is_some_and(|e| ["html", "js", "css", "json", "woff", "png", "wasm", "webmanifest"].iter().any(|x| e == *x)) {
            writeln!(out, "({:?}, include_bytes!({:?})),", p.strip_prefix(root).unwrap().to_str().unwrap(), p).unwrap();
        }
    }
}
