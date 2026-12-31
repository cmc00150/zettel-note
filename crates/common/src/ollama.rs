//! Cliente mínimo de Ollama, que es quien descarga y ejecuta los modelos.
//! Todo pasa en tu red: aquí no se habla con ningún servicio de internet.

use crate::json::Json;
use std::{io::{self, BufRead, BufReader, Read, Write}, net::{TcpStream, ToSocketAddrs}, time::Duration};
use zettel_core::{Error, Result};

#[derive(Clone)]
pub struct Ollama { pub host: String, base: String }

impl Ollama {
    pub fn new(url: &str) -> Result<Self> {
        let rest = url.strip_prefix("http://").ok_or_else(|| Error::Invalid("--models-url tiene que empezar por http://".into()))?;
        let (host, base) = rest.trim_end_matches('/').split_once('/').unwrap_or((rest.trim_end_matches('/'), ""));
        let base = base.trim_end_matches("v1").trim_end_matches('/');
        Ok(Self {
            host: if host.contains(':') { host.into() } else { format!("{host}:80") },
            base: if base.is_empty() { String::new() } else { format!("/{base}") },
        })
    }

    /// ¿Corre en este mismo equipo? Si no, medir la memoria de aquí no dice nada de él.
    pub fn is_here(&self) -> bool {
        matches!(self.host.rsplit_once(':').map_or(self.host.as_str(), |h| h.0), "localhost" | "127.0.0.1" | "[::1]")
    }

    /// `wait`: segundos de silencio que se aguantan.
    pub fn call(&self, method: &str, path: &str, body: Option<Json>, wait: u64) -> Result<(u16, Body)> {
        let off = |_| Error::Invalid(format!("Ollama no responde en {}", self.host));
        let addr = self.host.to_socket_addrs().map_err(off)?.next().ok_or_else(|| off(io::ErrorKind::NotFound.into()))?;
        let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(off)?;
        let cut = |e: io::Error| Error::Invalid(match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => "El modelo tarda demasiado en responder. Prueba con uno más pequeño".into(),
            _ => format!("Ollama cortó la conexión: {e}"),
        });
        s.set_read_timeout(Some(Duration::from_secs(wait))).map_err(cut)?;
        let body = body.map_or(String::new(), |b| b.to_string());
        s.write_all(format!("{method} {}{path} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", self.base, self.host, body.len()).as_bytes()).map_err(cut)?;
        Body::open(BufReader::new(Box::new(s) as Box<dyn Read + Send>)).map_err(cut)
    }

    /// Respuesta entera, y el error de Ollama convertido en el nuestro.
    pub fn json(&self, method: &str, path: &str, body: Option<Json>, wait: u64) -> Result<Json> {
        let (status, mut b) = self.call(method, path, body, wait)?;
        let mut text = String::new();
        b.read_to_string(&mut text).map_err(|_| Error::Invalid("Ollama cortó la conexión a medias".into()))?;
        let json = Json::parse(&text).unwrap_or(Json::Null);
        if (200..300).contains(&status) { Ok(json) } else { Err(Error::Invalid(complaint(&json).unwrap_or_else(|| format!("Ollama respondió {status}")))) }
    }
}

/// El texto de error de una respuesta, en cualquiera de sus dos formas.
pub fn complaint(j: &Json) -> Option<String> {
    let e = j.get("error");
    [e.str(), e.get("message").str()].into_iter().find(|s| !s.is_empty()).map(|s| format!("Ollama: {s}"))
}

/// Cuerpo de una respuesta, se lea entero o según llega.
pub struct Body { r: BufReader<Box<dyn Read + Send>>, chunked: bool, left: u64 }

impl Body {
    fn open(mut r: BufReader<Box<dyn Read + Send>>) -> io::Result<(u16, Self)> {
        let bad = || io::Error::new(io::ErrorKind::InvalidData, "respuesta no válida");
        let (mut line, mut chunked, mut left) = (String::new(), false, u64::MAX);
        r.read_line(&mut line)?;
        let status = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).ok_or_else(bad)?;
        loop {
            line.clear();
            if r.read_line(&mut line)? == 0 { return Err(bad()); }
            let l = line.trim_end().to_ascii_lowercase();
            if l.is_empty() { break; }
            if l.starts_with("transfer-encoding:") && l.contains("chunked") { chunked = true; }
            if let Some(n) = l.strip_prefix("content-length:") { left = n.trim().parse().map_err(|_| bad())?; }
        }
        Ok((status, Self { r, chunked, left: if chunked { 0 } else { left } }))
    }
}

impl Read for Body {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.chunked && self.left == 0 {
            let mut line = String::new();
            self.r.read_line(&mut line)?;
            if line.trim().is_empty() { line.clear(); self.r.read_line(&mut line)?; } // el salto que cierra el trozo anterior
            self.left = u64::from_str_radix(line.trim().split(';').next().unwrap_or(""), 16).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "trozo no válido"))?;
            if self.left == 0 { self.chunked = false; }
        }
        if self.left == 0 { return Ok(0); }
        let max = out.len().min(self.left.min(1 << 30) as usize);
        let n = self.r.read(&mut out[..max])?;
        if self.left != u64::MAX { self.left -= n as u64; }
        if n == 0 && self.left != u64::MAX { return Err(io::ErrorKind::UnexpectedEof.into()); }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(raw: &'static [u8]) -> (u16, String) {
        let (s, mut b) = Body::open(BufReader::new(Box::new(raw))).unwrap();
        let mut t = String::new();
        b.read_to_string(&mut t).unwrap();
        (s, t)
    }

    #[test]
    fn reads_chunked_and_plain() {
        assert_eq!(read(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\n{\"a\r\n4;x\r\n\":1}\r\n0\r\n\r\n"), (200, "{\"a\":1}".into()));
        assert_eq!(read(b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\nno"), (404, "no".into()));
        assert_eq!(read(b"HTTP/1.1 200 OK\r\n\r\nhasta el final"), (200, "hasta el final".into()));
    }

    #[test]
    fn accepts_the_usual_addresses() {
        for u in ["http://127.0.0.1:11434", "http://127.0.0.1:11434/", "http://127.0.0.1:11434/v1"] {
            let o = Ollama::new(u).unwrap();
            assert_eq!((o.host.as_str(), o.base.as_str(), o.is_here()), ("127.0.0.1:11434", "", true), "{u}");
        }
        assert!(!Ollama::new("http://ollama:11434").unwrap().is_here());
        assert!(Ollama::new("https://x").is_err());
    }
}
