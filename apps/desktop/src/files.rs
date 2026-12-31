//! La interfaz web: incrustada en el binario o, para desarrollar, desde una carpeta.

use zettel_common::http::{Request, Response};
use std::path::{Component, Path, PathBuf};

// `WEB: &[(&str, &[u8])]`, generado por build.rs con el contenido de apps/web.
include!(concat!(env!("OUT_DIR"), "/web.rs"));

pub struct Files {
    pub dir: Option<PathBuf>,
    /// Recarga las páginas abiertas al guardar. El valor identifica este arranque.
    pub dev: Option<u32>,
}

impl Files {
    pub fn serve(&self, r: &Request) -> Response {
        let missing = || Response::new(404, "text/plain; charset=utf-8", "No existe");
        if r.method != "GET" && r.method != "HEAD" { return Response::new(405, "text/plain", ""); }
        if let (Some(boot), Some(dir), "/__dev") = (self.dev, &self.dir, r.path.as_str()) {
            return Response::new(200, "text/plain", format!("{boot}-{} {}", newest(dir, false), newest(dir, true)));
        }
        let name = match r.path.trim_start_matches('/') { "" => "index.html", p => p };
        let rel = Path::new(name);
        if rel.components().any(|c| !matches!(c, Component::Normal(_))) { return missing(); }
        let kind = match rel.extension().and_then(|e| e.to_str()) {
            Some("html") => "text/html; charset=utf-8",
            Some("js") => "text/javascript; charset=utf-8",
            Some("css") => "text/css; charset=utf-8",
            Some("json" | "webmanifest") => "application/json",
            Some("wasm") => "application/wasm",
            Some("woff") => "font/woff",
            Some("png") => "image/png",
            _ => return missing(),
        };
        let body = match &self.dir {
            Some(dir) => std::fs::read(dir.join(rel)).ok(),
            None => WEB.iter().find(|f| f.0 == name).map(|f| f.1.to_vec()),
        };
        let Some(mut body) = body else { return missing() };
        if self.dev.is_some() && kind.starts_with("text/html") { body.extend(RELOAD.as_bytes()); }
        let mut res = Response::new(200, kind, body);
        res.headers.push(("Cache-Control", "no-cache".into()));
        res
    }
}

/// Pregunta si algo cambió. Un cambio de estilos se aplica sin recargar, y así no se pierde la pantalla en la que estás.
const RELOAD: &str = r#"<script>{
let was;
setInterval(async () => {
  let now;
  try { const r = await fetch('/__dev'); if (!r.ok) return; now = (await r.text()).split(' '); } catch { return; }
  if (was && now[0] !== was[0]) return location.reload();
  if (was && now[1] !== was[1]) for (const old of document.querySelectorAll('link[rel=stylesheet]')) {
    const next = old.cloneNode();
    next.href = old.href.split('?')[0] + '?' + now[1];
    next.onload = () => old.remove();
    old.after(next);
  }
  was = now;
}, 600);
}</script>"#;

/// Fecha del último cambio en la carpeta, mirando solo los estilos o solo el resto.
fn newest(dir: &Path, css: bool) -> u128 {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| {
        let path = e.path();
        if path.is_dir() { return newest(&path, css); }
        if path.extension().is_some_and(|x| x == "css") != css { return 0; }
        e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis())
    }).max().unwrap_or(0)
}
