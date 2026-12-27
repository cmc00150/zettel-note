//! Quién puede pedir qué: token, orígenes admitidos y errores con un formato único.

use crate::{http::{Request, Response}, json::Json, obj};
use zettel_core::Error;

pub type Reply = Result<Response, Error>;

pub struct Gate {
    /// Obligatorio si se escucha fuera de este equipo.
    pub token: Option<String>,
    /// Orígenes web admitidos además del propio y de las apps.
    pub origins: Vec<String>,
}

/// Desde dónde cargan su interfaz la app de escritorio y la de Tauri en cada sistema.
const APP_ORIGINS: &[&str] = &["http://127.0.0.1:47615", "tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"];

impl Gate {
    /// `api` recibe la ruta sin `/api/`; `other`, todo lo que no es API.
    pub fn handle(&self, r: &Request, api: impl FnOnce(&str) -> Reply, other: impl FnOnce() -> Response) -> Response {
        let origin = r.header("origin").map(str::to_owned);
        let host = r.header("host").unwrap_or("");
        let own = |o: &str| o.split_once("://").is_some_and(|(_, h)| h == host);
        // Una página del propio equipo de quien pregunta: el token decide si puede pasar.
        let allowed = origin.as_deref().is_none_or(|o| own(o) || APP_ORIGINS.contains(&o) || (self.token.is_some() && o.strip_prefix("http://").is_some_and(is_loopback)) || self.origins.iter().any(|x| x == o));

        let mut res = if !allowed {
            error(403, "Origen no permitido")
        } else if self.token.is_none() && !is_loopback(host) {
            // Sin token solo se atiende a este equipo; mirar Host frena el DNS rebinding.
            error(403, "Host no permitido")
        } else if r.method == "OPTIONS" {
            Response::new(204, "", "")
        } else if let Some(path) = r.path.strip_prefix("/api/") {
            if path != "health" && !self.authorised(r) {
                error(401, "Falta el token o no es válido")
            } else {
                settle(api(path))
            }
        } else { other() };

        if let (true, Some(o)) = (allowed, origin) {
            res.headers.push(("Access-Control-Allow-Origin", o));
            res.headers.push(("Vary", "Origin".into()));
            res.headers.push(("Access-Control-Allow-Headers", "authorization, content-type".into()));
            res.headers.push(("Access-Control-Allow-Methods", "GET, POST, PUT, DELETE".into()));
            res.headers.push(("Access-Control-Max-Age", "600".into()));
        }
        res
    }

    fn authorised(&self, r: &Request) -> bool {
        let Some(token) = &self.token else { return true };
        let given = r.header("authorization").and_then(|a| a.strip_prefix("Bearer ")).unwrap_or("");
        // Compara siempre todo el token: el tiempo no delata cuántas letras acierta.
        given.len() == token.len() && given.bytes().zip(token.bytes()).fold(0, |d, (a, b)| d | (a ^ b)) == 0
    }
}

fn is_loopback(host: &str) -> bool {
    let name = host.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).map_or(host, |h| h.0);
    matches!(name, "localhost" | "127.0.0.1" | "[::1]")
}

/// La respuesta, o el error en su formato.
pub fn settle(r: Reply) -> Response {
    r.unwrap_or_else(|e| match e {
        Error::NotFound => error(404, "No existe"),
        Error::Invalid(m) => error(400, &m),
        Error::Storage(m) => { eprintln!("error: {m}"); error(500, "Error al guardar o leer los datos") }
    })
}

pub fn ok(v: impl Into<Json>) -> Reply { Ok(Response::new(200, "application/json", v.into().to_string())) }
pub fn error(status: u16, m: &str) -> Response { Response::new(status, "application/json", obj! { error: m }.to_string()) }
pub fn body(r: &Request) -> Result<Json, Error> {
    std::str::from_utf8(&r.body).ok().and_then(Json::parse).ok_or_else(|| Error::Invalid("El cuerpo no es JSON válido".into()))
}
