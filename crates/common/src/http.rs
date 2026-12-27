//! Servidor HTTP/1.1 pequeño sobre la librería estándar: un hilo por conexión,
//! con límites de tamaño, de espera y de conexiones. Todo pasa por [`Request`] y
//! [`Response`], así que cambiarlo por `axum` no toca `api.rs`. Lo que viaja por
//! `crates/link` usa el mismo formato con [`exchange`].

use std::borrow::Cow;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{atomic::{AtomicUsize, Ordering}, Arc};
use std::time::Duration;

const MAX_HEAD: u64 = 16 * 1024;
const MAX_BODY: usize = 12 * 1024 * 1024; // una foto grande
const MAX_CONNECTIONS: usize = 256;

pub struct Request {
    pub method: String,
    pub path: String,
    /// Ruta y consulta sin descifrar, para reenviarla igual.
    pub target: String,
    query: Vec<(String, String)>,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, k: &str) -> Option<&str> { self.headers.iter().find(|h| h.0 == k).map(|h| h.1.as_str()) }
    pub fn param(&self, k: &str) -> Option<&str> { self.query.iter().find(|q| q.0 == k).map(|q| q.1.as_str()) }
}

/// Escribe la respuesta poco a poco. Si falla, es que quien preguntaba se ha ido.
pub type Stream = Box<dyn FnOnce(&mut dyn Write) -> std::io::Result<()> + Send>;

pub struct Response { pub status: u16, pub kind: Cow<'static, str>, pub body: Vec<u8>, pub headers: Vec<(&'static str, String)>, pub stream: Option<Stream> }

impl Response {
    pub fn new(status: u16, kind: impl Into<Cow<'static, str>>, body: impl Into<Vec<u8>>) -> Self {
        Self { status, kind: kind.into(), body: body.into(), headers: vec![], stream: None }
    }
    pub fn streaming(kind: impl Into<Cow<'static, str>>, f: Stream) -> Self { Self { stream: Some(f), ..Self::new(200, kind, "") } }
}

pub fn serve(listener: TcpListener, handler: impl Fn(&Request) -> Response + Send + Sync + 'static) {
    let handler = Arc::new(handler);
    let open = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming().flatten() {
        if open.fetch_add(1, Ordering::Relaxed) >= MAX_CONNECTIONS {
            open.fetch_sub(1, Ordering::Relaxed);
            continue; // al soltar `stream` se cierra
        }
        let (handler, open) = (handler.clone(), open.clone());
        std::thread::spawn(move || {
            struct Release(Arc<AtomicUsize>);
            impl Drop for Release { fn drop(&mut self) { self.0.fetch_sub(1, Ordering::Relaxed); } }
            let _release = Release(open);
            let _ = connection(stream, &*handler);
        });
    }
}

fn connection(stream: TcpStream, handler: &dyn Fn(&Request) -> Response) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(20)))?;
    stream.set_write_timeout(Some(Duration::from_secs(20)))?;
    stream.set_nodelay(true)?;
    let mut out = stream.try_clone()?;
    let mut input = BufReader::new(stream);
    while exchange(&mut input, &mut out, handler)? {}
    Ok(())
}

/// Lee una petición, la atiende y escribe la respuesta. Dice si la conexión admite otra.
pub fn exchange(input: &mut dyn BufRead, out: &mut dyn Write, handler: &dyn Fn(&Request) -> Response) -> std::io::Result<bool> {
    let (req, keep) = match read(input)? {
        Read_::Closed => return Ok(false),
        Read_::Bad(status, why) => { write(out, &Response::new(status, "text/plain; charset=utf-8", why), false, false)?; return Ok(false); }
        Read_::Ok(r, k) => (r, k),
    };
    let mut res = handler(&req);
    if let Some(f) = res.stream.take() { // sin longitud: acaba al cerrar la conexión
        let mut b = format!("HTTP/1.1 {} {}\r\nContent-Type: {}\r\nX-Accel-Buffering: no\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n", res.status, reason(res.status), res.kind);
        for (k, v) in &res.headers { b.push_str(&format!("{k}: {v}\r\n")); }
        out.write_all(format!("{b}\r\n").as_bytes())?;
        f(out)?;
        return Ok(false);
    }
    write(out, &res, keep, req.method == "HEAD")?;
    Ok(keep)
}

enum Read_ { Closed, Bad(u16, &'static str), Ok(Request, bool) }

fn read(input: &mut dyn BufRead) -> std::io::Result<Read_> {
    let mut head = (&mut *input).take(MAX_HEAD);
    let mut line = String::new();
    if head.read_line(&mut line)? == 0 { return Ok(Read_::Closed); }
    let mut parts = line.split_whitespace();
    let (Some(method), Some(target), Some(version)) = (parts.next(), parts.next(), parts.next()) else { return Ok(Read_::Bad(400, "petición mal formada")) };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut req = Request {
        method: method.into(),
        path: decode(path, false),
        target: target.into(),
        query: query.split('&').filter(|s| !s.is_empty()).map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (decode(k, true), decode(v, true))
        }).collect(),
        headers: vec![],
        body: vec![],
    };
    let mut keep = version == "HTTP/1.1";
    loop {
        let mut line = String::new();
        if head.read_line(&mut line)? == 0 { return Ok(Read_::Bad(431, "cabeceras demasiado largas")); }
        let line = line.trim_end();
        if line.is_empty() { break; }
        let Some((k, v)) = line.split_once(':') else { return Ok(Read_::Bad(400, "cabecera mal formada")) };
        req.headers.push((k.to_ascii_lowercase(), v.trim().into()));
    }
    if let Some(c) = req.header("connection") { keep = keep && !c.eq_ignore_ascii_case("close"); }
    if req.header("transfer-encoding").is_some() { return Ok(Read_::Bad(501, "transfer-encoding no admitido")); }
    if let Some(n) = req.header("content-length") {
        let Ok(n) = n.parse::<usize>() else { return Ok(Read_::Bad(400, "content-length no válido")) };
        if n > MAX_BODY { return Ok(Read_::Bad(413, "demasiado grande")); }
        req.body.resize(n, 0);
        input.read_exact(&mut req.body)?;
    }
    Ok(Read_::Ok(req, keep))
}

fn reason(status: u16) -> &'static str {
    match status { 200 => "OK", 201 => "Created", 204 => "No Content", 304 => "Not Modified", 400 => "Bad Request", 401 => "Unauthorized", 403 => "Forbidden", 404 => "Not Found", 405 => "Method Not Allowed", _ => "Error" }
}

fn write(out: &mut dyn Write, r: &Response, keep: bool, head_only: bool) -> std::io::Result<()> {
    let mut b = format!("HTTP/1.1 {} {}\r\n", r.status, reason(r.status)).into_bytes();
    for (k, v) in &r.headers { b.extend(format!("{k}: {v}\r\n").bytes()); }
    if r.status != 204 && r.status != 304 { b.extend(format!("Content-Type: {}\r\nContent-Length: {}\r\n", r.kind, r.body.len()).bytes()); }
    b.extend(format!("X-Content-Type-Options: nosniff\r\nConnection: {}\r\n\r\n", if keep { "keep-alive" } else { "close" }).bytes());
    if !head_only && r.status != 304 { b.extend(&r.body); }
    out.write_all(&b)
}

fn decode(s: &str, plus: bool) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match b[i] {
            b'%' if i + 2 < b.len() && hex(b[i + 1]).is_some() && hex(b[i + 2]).is_some() => {
                out.push((hex(b[i + 1]).unwrap() * 16 + hex(b[i + 2]).unwrap()) as u8);
                i += 2;
            }
            b'+' if plus => out.push(b' '),
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    #[test]
    fn percent_decoding() {
        assert_eq!(super::decode("a%20b+c%C3%B1%4", true), "a b cñ%4");
        assert_eq!(super::decode("a+b", false), "a+b");
        assert_eq!(super::decode("%41", false), "A");
    }
}
