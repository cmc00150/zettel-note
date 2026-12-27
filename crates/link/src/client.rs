//! El lado del dispositivo: se vincula una vez y después pide cosas al servidor.
//! No se abre ninguna conexión hasta que hace falta.

use crate::{runtime, transport, write_private, Code, Net, PAIR, STRANGER, WORK};
use data_encoding::HEXLOWER;
use iroh::{address_lookup::MemoryLookup, endpoint::{presets, Connection, ConnectionError, Endpoint}, EndpointAddr, EndpointId, SecretKey, TransportAddr};
use std::{io::{self, BufRead, BufReader, Read}, net::SocketAddr, path::PathBuf, sync::Mutex, time::{Duration, Instant, SystemTime}};
use tokio::{runtime::Runtime, time::timeout};
use tokio_util::io::SyncIoBridge;
use zettel_common::{http::{Request, Response}, json::Json, obj};

/// Por qué no se ha podido. El texto se puede enseñar a la persona.
#[derive(Debug, PartialEq)]
pub enum Fault {
    /// No hay servidor vinculado.
    Unpaired,
    /// El servidor ya no reconoce este dispositivo.
    Revoked,
    Code(&'static str),
    Unreachable,
    Storage(String),
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unpaired => "Este dispositivo no está vinculado a ningún servidor",
            Self::Revoked => "El servidor ya no reconoce este dispositivo. Vincúlalo otra vez",
            Self::Code(m) => m,
            Self::Unreachable => "No se llega al servidor",
            Self::Storage(m) => m,
        })
    }
}
impl std::error::Error for Fault {}
type Res<T> = Result<T, Fault>;

/// Lo que contesta el servidor. El cuerpo se lee según llega.
pub struct Answer { pub status: u16, pub kind: String, pub body: Box<dyn Read + Send> }

#[derive(Clone)]
struct Paired { key: SecretKey, server: EndpointId, addrs: Vec<SocketAddr> }

struct Live { endpoint: Endpoint, conn: Connection }

pub struct Link {
    file: PathBuf,
    net: Net,
    rt: Runtime,
    paired: Mutex<Option<Paired>>,
    live: tokio::sync::Mutex<Option<Live>>,
    /// Para `state`, que no espera a una conexión en marcha.
    seen: Mutex<Option<Connection>>,
    failed: Mutex<Option<Instant>>,
    used: Mutex<(Instant, SystemTime)>,
}

impl Link {
    /// `file` guarda la clave de este dispositivo y a qué servidor está vinculado.
    pub fn open(file: PathBuf, net: Net) -> io::Result<Self> {
        let paired = match std::fs::read_to_string(&file) { Ok(t) => read(&t), Err(_) => None };
        Ok(Self { file, net, rt: runtime()?, paired: Mutex::new(paired), live: Default::default(), seen: Mutex::new(None), failed: Mutex::new(None), used: Mutex::new((Instant::now(), SystemTime::now())) })
    }

    /// `{ server, via }`: con quién está vinculado y por dónde va ahora («direct» o «relay»).
    pub fn state(&self) -> Json {
        let server = self.paired.lock().unwrap().as_ref().map(|p| p.server.to_string());
        let seen = self.seen.lock().unwrap();
        let via = seen.as_ref().filter(|c| c.close_reason().is_none()).and_then(|c| c.paths().iter().find(|p| p.is_selected()).map(|p| if p.is_relay() { "relay" } else { "direct" }));
        obj! { server: server, via: via }
    }

    /// Vincula este dispositivo. Estrena clave cada vez; si algo falla, sigue valiendo lo que hubiera.
    pub fn pair(&self, code: &str, name: &str) -> Res<()> {
        let code = Code::parse(code).ok_or(Fault::Code("El código no está completo o no es de Zettel Note"))?;
        let key = SecretKey::generate();
        self.rt.block_on(async {
            let endpoint = self.bind(&key, code.server, &[]).await?;
            let ask = async {
                // Un servidor recién arrancado tarda unos segundos en aparecer en el directorio.
                let conn = loop {
                    match endpoint.connect(EndpointAddr::new(code.server), PAIR).await { Ok(c) => break c, Err(_) => tokio::time::sleep(Duration::from_secs(1)).await }
                };
                let (mut send, mut recv) = conn.open_bi().await.ok()?;
                send.write_all(format!("{}\n{name}", code.secret).as_bytes()).await.ok()?;
                send.finish().ok()?;
                let reply = recv.read_to_end(16).await.ok()?;
                conn.close(0u32.into(), b"");
                Some(reply == b"1")
            };
            let end = timeout(Duration::from_secs(30), ask).await.ok().flatten();
            let _ = timeout(Duration::from_secs(2), endpoint.close()).await;
            match end { Some(true) => Ok(()), Some(false) => Err(Fault::Code("Ese código ya no vale. Pide otro: caducan a los 10 minutos y sirven una vez")), None => Err(Fault::Unreachable) }
        })?;
        self.keep(Some(Paired { key, server: code.server, addrs: vec![] }))?;
        self.rt.block_on(self.hang_up());
        Ok(())
    }

    /// Olvida el servidor y, si se llega a él, le pide que olvide este dispositivo.
    pub fn forget(&self) -> Res<()> {
        if self.paired.lock().unwrap().is_none() { return Ok(()); }
        let bye = async { let c = self.conn().await?; self.send(&c, "DELETE", "/api/devices/me", "", &[]).await };
        if let Ok(Ok(mut recv)) = self.rt.block_on(async { timeout(Duration::from_secs(5), bye).await }) {
            let _ = self.rt.block_on(async { timeout(Duration::from_secs(3), recv.read_to_end(4096)).await });
        }
        self.rt.block_on(self.hang_up());
        self.keep(None)
    }

    /// Pide algo al servidor. Bloquea hasta que empieza a contestar.
    pub fn call(&self, method: &str, target: &str, kind: &str, body: &[u8]) -> Res<Answer> {
        // Lo que se escribe tal cual en la cabecera no puede traer otra dentro.
        if [method, target, kind].iter().any(|s| s.bytes().any(|b| b.is_ascii_control())) || target.contains(' ') { return Err(Fault::Code("Petición no válida")); }
        let (conn, recv) = self.rt.block_on(async {
            let conn = self.conn().await?;
            let recv = self.send(&conn, method, target, kind, body).await?;
            Ok((conn, recv))
        })?;
        head(BufReader::new(SyncIoBridge::new_with_handle(recv, self.rt.handle().clone()))).map_err(|_| why(&conn))
    }

    /// Lo mismo, de petición a respuesta. `target` es la ruta en el servidor.
    pub fn forward(&self, r: &Request, target: &str) -> Response {
        match self.call(&r.method, target, r.header("content-type").unwrap_or("application/octet-stream"), &r.body) {
            Ok(mut a) => Response { status: a.status, ..Response::streaming(a.kind, Box::new(move |out| {
                let mut buf = [0; 16 * 1024];
                loop {
                    let n = a.body.read(&mut buf)?;
                    if n == 0 { return Ok(()); }
                    out.write_all(&buf[..n])?;
                }
            })) },
            Err(e) => zettel_common::gate::error(e.status(), &e.to_string()),
        }
    }

    async fn send(&self, conn: &Connection, method: &str, target: &str, kind: &str, body: &[u8]) -> Res<iroh::endpoint::RecvStream> {
        let (mut send, recv) = conn.open_bi().await.map_err(|_| why(conn))?;
        let kind = if kind.is_empty() { String::new() } else { format!("Content-Type: {kind}\r\n") };
        let head = format!("{method} {target} HTTP/1.1\r\n{kind}Content-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        send.write_all(head.as_bytes()).await.map_err(|_| why(conn))?;
        // Si el servidor corta aquí (demasiado grande, por ejemplo), lo explica en la respuesta.
        if send.write_all(body).await.is_ok() { let _ = send.finish(); }
        Ok(recv)
    }

    /// La conexión abierta, o una nueva.
    async fn conn(&self) -> Res<Connection> {
        let p = self.paired.lock().unwrap().clone().ok_or(Fault::Unpaired)?;
        let mut live = self.live.lock().await;
        let slept = {
            // El reloj de pared avanza con el equipo suspendido; el otro, no.
            let mut u = self.used.lock().unwrap();
            let gap = u.1.elapsed().unwrap_or_default().saturating_sub(u.0.elapsed());
            *u = (Instant::now(), SystemTime::now());
            gap > Duration::from_secs(5)
        };
        if let Some(l) = live.as_ref().filter(|l| l.conn.close_reason().is_none() && !slept) {
            self.remember(&l.conn);
            return Ok(l.conn.clone());
        }
        // Sin servidor a la vista, que cada petición de la cola no espere por su cuenta.
        if self.failed.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_secs(3)) { return Err(Fault::Unreachable); }
        let endpoint = match live.take() {
            Some(l) => { l.conn.close(0u32.into(), b""); l.endpoint.network_change().await; l.endpoint }
            None => self.bind(&p.key, p.server, &p.addrs).await?,
        };
        match timeout(Duration::from_secs(15), endpoint.connect(EndpointAddr::new(p.server), WORK)).await {
            Ok(Ok(conn)) => {
                *self.failed.lock().unwrap() = None;
                *self.seen.lock().unwrap() = Some(conn.clone());
                *live = Some(Live { endpoint, conn: conn.clone() });
                Ok(conn)
            }
            _ => {
                *self.failed.lock().unwrap() = Some(Instant::now());
                tokio::spawn(async move { endpoint.close().await });
                Err(Fault::Unreachable)
            }
        }
    }

    async fn bind(&self, key: &SecretKey, server: EndpointId, addrs: &[SocketAddr]) -> Res<Endpoint> {
        // Las direcciones de la última vez se prueban a la vez que se pregunta al directorio.
        let known = MemoryLookup::new();
        if !addrs.is_empty() { known.add_endpoint_info(EndpointAddr::new(server).with_addrs(addrs.iter().map(|&a| TransportAddr::Ip(a)))); }
        (self.net)(Endpoint::builder(presets::Minimal)).address_lookup(known).secret_key(key.clone()).transport_config(transport()).bind().await.map_err(|_| Fault::Unreachable)
    }

    async fn hang_up(&self) {
        *self.seen.lock().unwrap() = None;
        *self.failed.lock().unwrap() = None;
        if let Some(l) = self.live.lock().await.take() {
            l.conn.close(0u32.into(), b"");
            let _ = timeout(Duration::from_secs(2), l.endpoint.close()).await;
        }
    }

    /// Apunta por dónde se llega directamente: en casa sirve aunque no haya internet.
    fn remember(&self, conn: &Connection) {
        let now: Vec<SocketAddr> = conn.paths().iter().filter(|p| p.is_selected()).filter_map(|p| if let TransportAddr::Ip(a) = p.remote_addr() { Some(*a) } else { None }).collect();
        let Some(&a) = now.first() else { return };
        let Some(mut p) = self.paired.lock().unwrap().clone() else { return };
        if p.server != conn.remote_id() || p.addrs.contains(&a) { return; }
        p.addrs.insert(0, a);
        p.addrs.truncate(4);
        let _ = self.keep(Some(p));
    }

    fn keep(&self, p: Option<Paired>) -> Res<()> {
        let mut paired = self.paired.lock().unwrap();
        let done = match &p {
            Some(p) => write_private(&self.file, &obj! {
                key: HEXLOWER.encode(&p.key.to_bytes()), server: p.server.to_string(), addrs: p.addrs.iter().map(|a| a.to_string()).collect::<Vec<_>>()
            }.to_string()),
            None => std::fs::remove_file(&self.file).or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
        };
        done.map_err(|e| Fault::Storage(format!("No se ha podido guardar el vínculo: {e}")))?;
        *paired = p;
        Ok(())
    }
}

impl Fault {
    pub fn status(&self) -> u16 {
        match self { Self::Unpaired | Self::Revoked => 403, Self::Code(_) => 400, Self::Unreachable => 502, Self::Storage(_) => 500 }
    }
}

/// El fallo como lo contaría el servidor.
pub fn complaint(f: &Fault) -> String { obj! { error: f.to_string() }.to_string() }

/// Qué ha pasado con una conexión que falla.
fn why(conn: &Connection) -> Fault {
    match conn.close_reason() {
        Some(ConnectionError::ApplicationClosed(c)) if c.error_code == STRANGER.into() => Fault::Revoked,
        _ => Fault::Unreachable,
    }
}

fn read(text: &str) -> Option<Paired> {
    let j = Json::parse(text)?;
    Some(Paired { key: j.get("key").str().parse().ok()?, server: j.get("server").str().parse().ok()?, addrs: j.get("addrs").items().iter().filter_map(|a| a.str().parse().ok()).collect() })
}

fn head(mut r: BufReader<impl Read + Send + 'static>) -> io::Result<Answer> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "respuesta no válida");
    let mut line = String::new();
    (&mut r).take(4096).read_line(&mut line)?;
    let status = line.split(' ').nth(1).and_then(|s| s.parse().ok()).ok_or_else(bad)?;
    let (mut kind, mut size) = (String::new(), None);
    loop {
        line.clear();
        if (&mut r).take(4096).read_line(&mut line)? == 0 { return Err(bad()); }
        let Some((k, v)) = line.trim_end().split_once(':') else { break };
        match k.to_ascii_lowercase().as_str() { "content-type" => kind = v.trim().into(), "content-length" => size = v.trim().parse::<u64>().ok(), _ => {} }
    }
    Ok(Answer { status, kind, body: Box::new(Exact { r, left: size }) })
}

/// Con tamaño anunciado, quedarse corto es un error y no el final.
struct Exact<R> { r: R, left: Option<u64> }

impl<R: Read> Read for Exact<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = self.r.read(out)?;
        if let Some(left) = &mut self.left {
            if n == 0 && *left > 0 && !out.is_empty() { return Err(io::ErrorKind::UnexpectedEof.into()); }
            *left = left.saturating_sub(n as u64);
        }
        Ok(n)
    }
}
