mod files;
mod window;

use files::Files;
use std::{error::Error, net::{TcpListener, UdpSocket}, path::Path};
use zettel_common::http;

const HELP: &str = "\
zettel — Zettel Note para el escritorio

  zettel [--models-url http://127.0.0.1:11434 | no]
      Abre la app. Funciona sola; el servidor es opcional. Los modelos de este equipo los ejecuta Ollama.
  zettel --install
      La añade al menú de aplicaciones. --uninstall la quita.

Desarrollo:
  zettel dev [--addr 0.0.0.0:8080] [--web apps/web]
      Solo la interfaz, con enlace para el móvil y recarga al guardar.
";

fn main() {
    if let Err(e) = run() {
        eprintln!("zettel: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let opt = |k: &str| args.windows(2).rfind(|w| w[0] == k).map(|w| w[1].clone());
    let ollama = opt("--models-url").unwrap_or_else(|| "http://127.0.0.1:11434".into());
    match args.first().map(String::as_str) {
        None | Some("--models-url") => window::run(None, &ollama),
        Some(o @ ("--install" | "--uninstall")) => window::run(Some(o), &ollama),
        Some("dev") => dev(&opt("--addr").unwrap_or_else(|| "0.0.0.0:8080".into()), &opt("--web").unwrap_or_else(|| "apps/web".into())),
        Some("--version" | "-V") => { println!("zettel {}", env!("CARGO_PKG_VERSION")); Ok(()) }
        Some("help" | "--help" | "-h") => { print!("{HELP}"); Ok(()) }
        Some(other) => Err(format!("no conozco «{other}». Prueba con zettel --help").into()),
    }
}

fn dev(addr: &str, web: &str) -> Result<(), Box<dyn Error>> {
    if !Path::new(web).join("index.html").exists() {
        return Err(format!("no encuentro {web}/index.html: ejecútalo desde la raíz del proyecto o usa --web").into());
    }
    let listener = TcpListener::bind(addr)?;
    let port = listener.local_addr()?.port();
    println!("Este equipo:  http://127.0.0.1:{port}/");
    // Abrir un socket UDP no envía nada: solo dice con qué dirección saldría este equipo.
    if let Ok(ip) = UdpSocket::bind("0.0.0.0:0").and_then(|s| { s.connect("192.0.2.1:9")?; s.local_addr() }) {
        let link = format!("http://{}:{port}/", ip.ip());
        println!("Tu móvil:     {link}\nPara conectarla a un servidor, arráncalo con --origin {}", link.trim_end_matches('/'));
        // Con `qrencode` instalado sale también el código para la cámara.
        let _ = std::process::Command::new("qrencode").args(["-t", "ansiutf8", &link]).status();
    }
    let files = Files { dir: Some(web.into()), dev: Some(std::process::id()) };
    http::serve(listener, move |r| files.serve(r));
    Ok(())
}
