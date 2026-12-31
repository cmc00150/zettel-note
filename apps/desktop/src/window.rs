//! App de escritorio: la interfaz incrustada, en una ventana propia de Chromium.
//! Los datos quedan en ~/.local/share/zettel-note, aparte del navegador de siempre.

use crate::files::Files;
use std::{env, error::Error, fs, net::TcpListener, path::PathBuf, process::Command};
use zettel_common::{engine::Engine, gate::{ok, Gate}, http, models, obj, ocr};
use zettel_core::Error as Fault;

/// Fijo: el navegador guarda los datos por dirección, y otro puerto sería otro fichero vacío.
const PORT: u16 = 47615;
const BROWSERS: &[&str] = &["chromium", "google-chrome-stable", "google-chrome", "brave", "brave-browser", "microsoft-edge-stable", "vivaldi-stable"];

type Res = Result<(), Box<dyn Error>>;

/// `ollama`: dirección de Ollama en este equipo, o «no».
pub fn run(option: Option<&str>, ollama: &str) -> Res {
    let share = env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| Some(PathBuf::from(env::var_os("HOME")?).join(".local/share"))).ok_or("no encuentro tu carpeta personal")?;
    let (entry, icon) = (share.join("applications/zettel-note.desktop"), share.join("icons/hicolor/512x512/apps/zettel-note.png"));
    match option {
        Some("--install") => {
            let exe = env::current_exe()?;
            for f in [&entry, &icon] { fs::create_dir_all(f.parent().unwrap())?; }
            fs::write(&icon, include_bytes!("../../web/icon.png"))?;
            let extra = if ollama == "http://127.0.0.1:11434" { String::new() } else { format!(" --models-url {ollama}") };
            fs::write(&entry, format!("[Desktop Entry]\nType=Application\nName=Zettel Note\nComment=Fichero de notas enlazadas\nExec=\"{}\"{extra}\nIcon=zettel-note\nCategories=Office;\nStartupWMClass=zettel-note\n", exe.display()))?;
            println!("Zettel Note está en el menú de aplicaciones.\nApunta a {}: si lo mueves, repite --install.", exe.display());
            return Ok(());
        }
        Some("--uninstall") => {
            for f in [&entry, &icon] { let _ = fs::remove_file(f); }
            println!("Quitada del menú. Tus fichas siguen en {}", share.join("zettel-note").display());
            return Ok(());
        }
        Some(o) => return Err(format!("no conozco la opción {o}").into()),
        None => {}
    }

    // ZETTEL_PORT, por si otro programa ocupa el de siempre. Cada puerto tiene sus propias fichas.
    let port = env::var("ZETTEL_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(PORT);
    // Si ya está abierta, basta con otra ventana contra la misma.
    if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) {
        // Además de la ventana, atiende los modelos de este equipo. Solo escucha aquí y no guarda fichas.
        let engine = if ollama == "no" { None } else { Some(Engine::open(ollama, share.join("zettel-note/modelos.json"))?) };
        let (gate, files) = (Gate { token: None, origins: vec![] }, Files { dir: None, dev: None });
        std::thread::spawn(move || http::serve(listener, move |r| gate.handle(r, |path| match (r.method.as_str(), path) {
            ("GET", "health") => ok(obj! { ok: true, desktop: true }),
            ("GET", "status") => ok(obj! { ocr: !ocr::languages().is_empty(), models: engine.as_ref().map(|e| e.brief()) }),
            _ => models::route(engine.as_ref(), r, path, || {}).unwrap_or(Err(Fault::NotFound)),
        }, || files.serve(r))));
    }
    let url = format!("http://127.0.0.1:{port}/");
    let profile = share.join("zettel-note/ventana");
    fs::create_dir_all(&profile)?;
    let custom = env::var("ZETTEL_BROWSER").ok();
    for b in custom.as_deref().into_iter().chain(BROWSERS.iter().copied()) {
        let window = Command::new(b).arg(format!("--app={url}")).arg(format!("--user-data-dir={}", profile.display()))
            .args(["--class=zettel-note", "--no-first-run", "--no-default-browser-check"]).status();
        if window.is_ok() { return Ok(()); } // termina al cerrar la ventana
    }
    Err("la ventana necesita Chromium, Chrome, Brave, Edge o Vivaldi. Si usas otro derivado, ponlo en ZETTEL_BROWSER".into())
}
