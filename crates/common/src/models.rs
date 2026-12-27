//! Rutas de los modelos, iguales en el servidor y en la app de escritorio.
//! De lo que llega aquí no se guarda nada.

use crate::{engine::{Engine, Role}, gate::{body, ok, Reply}, http::{Request, Response}, json::Json, obj, ocr};
use std::sync::Arc;
use zettel_core::{semantic::Vectors, Error, Id};

/// Atiende `models/…` y `ocr`; `None` si la ruta no es de aquí. `changed` avisa de que hay otro modelo elegido.
pub fn route(engine: Option<&Arc<Engine>>, r: &Request, path: &str, changed: impl Fn()) -> Option<Reply> {
    if (r.method.as_str(), path) == ("POST", "ocr") { return Some(ocr::read(r.body.clone()).and_then(|tsv| ok(obj! { tsv: tsv }))); }
    let path = path.strip_prefix("models")?.trim_start_matches('/');
    Some(engine.ok_or_else(|| Error::Invalid("Los modelos están desactivados en este equipo".into())).and_then(|e| models(e, r, path, changed)))
}

fn models(e: &Arc<Engine>, r: &Request, path: &str, changed: impl Fn()) -> Reply {
    let done = || Ok(Response::new(204, "", ""));
    match (r.method.as_str(), path) {
        ("GET", "") => ok(e.state()),
        ("PUT", "choice") => { let b = body(r)?; e.choose(Role::parse(b.get("role").str())?, Some(b.get("tag").str()).filter(|t| !t.is_empty()))?; changed(); done() }
        ("POST", "pull") => { e.pull(body(r)?.get("tag").str())?; done() }
        ("DELETE", "pull") => { e.cancel(); done() }
        ("POST", "remove") => { e.remove(body(r)?.get("tag").str())?; changed(); done() }
        ("POST", "embed") => {
            let (b, model) = (body(r)?, e.embedder()?);
            let v = if b.get("query").str().trim().is_empty() {
                let texts: Vec<_> = b.get("texts").items().iter().take(64).map(|t| (t.get("title").str().into(), t.get("text").str().chars().take(8000).collect())).collect();
                if texts.is_empty() { vec![] } else { e.documents(&model, &texts)? }
            } else { vec![e.query(&model, &b.get("query").str().chars().take(4000).collect::<String>())?] };
            ok(obj! { model: model, vectors: v.into_iter().map(|v| Json::Arr(v.into_iter().map(|x| Json::Num(x.into())).collect())).collect::<Vec<_>>() })
        }
        ("POST", "pairs") => {
            // Dos bytes con las dimensiones y, detrás, los vectores seguidos.
            let bad = || Error::Invalid("Vectores mal formados".into());
            let (head, rest) = r.body.split_at_checked(2).ok_or_else(bad)?;
            let dims = u16::from_le_bytes([head[0], head[1]]) as usize;
            if dims == 0 || rest.len() % dims != 0 { return Err(bad()); }
            let mut v = Vectors::default();
            for (i, row) in rest.chunks(dims).enumerate() { v.set(i as Id, &row.iter().map(|&b| b as i8).collect::<Vec<_>>()); }
            ok(v.pairs(4).into_iter().flat_map(|(a, b, s)| [Json::from(a), Json::from(b), Json::Num((s as f64 * 100.0).round())]).collect::<Vec<_>>())
        }
        ("POST", "ask") => { let b = body(r)?; Ok(Response::streaming("application/x-ndjson", e.ask(b.get("task").str(), b.get("question").str(), b.get("cards").items())?)) }
        _ => Err(Error::NotFound),
    }
}
