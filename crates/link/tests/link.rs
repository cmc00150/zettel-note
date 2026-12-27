//! Servidor y dispositivo de verdad, en este equipo y sin salir a internet.

use iroh::{address_lookup::MemoryLookup, endpoint::Builder, RelayMode, RelayUrl, SecretKey};
use std::{collections::{HashMap, HashSet}, io::{Read, Write}, net::{TcpListener, TcpStream}, path::PathBuf, sync::{Arc, Mutex}, time::{Duration, Instant}};
use zettel_common::http::{Request, Response};
use zettel_link::{iroh, listen, public, Code, Doorman, Fault, Handler, Link, Listener, Net};

#[derive(Default)]
struct Door { codes: Mutex<HashSet<String>>, devices: Mutex<HashMap<String, String>> }
impl Doorman for Door {
    fn knows(&self, d: &str) -> bool { self.devices.lock().unwrap().contains_key(d) }
    fn admit(&self, d: &str, secret: &str, name: &str) -> bool {
        self.codes.lock().unwrap().remove(secret) && self.devices.lock().unwrap().insert(d.into(), name.into()).is_none()
    }
}

struct Bench { door: Arc<Door>, server: Listener, net: Net, dir: PathBuf }

impl Bench {
    fn new(name: &str, relayed: bool, net: impl Fn(Builder) -> Builder + Send + Sync + 'static) -> Self {
        let book = MemoryLookup::new();
        let shared = book.clone();
        let net: Net = Arc::new(move |b| net(b).address_lookup(shared.clone()));
        let door = Arc::new(Door::default());
        let handler: Handler = Arc::new(|device, r: &Request| match r.path.as_str() {
            "/api/echo" => Response::new(200, "application/octet-stream", r.body.clone()),
            "/api/who" => Response::new(200, "text/plain", format!("{} {device} {}", r.method, r.param("q").unwrap_or(""))),
            "/api/slow" => Response::streaming("application/x-ndjson", Box::new(|out| {
                for i in 0..3 { writeln!(out, "{i}")?; std::thread::sleep(Duration::from_millis(300)); }
                Ok(())
            })),
            _ => zettel_common::gate::error(404, "No existe"),
        });
        let server = listen(SecretKey::generate(), 0, net.clone(), door.clone(), handler).unwrap();
        let bench = Self { door, server, net, dir: std::env::temp_dir().join(format!("zettel-link-{name}-{}", std::process::id())) };
        let addr = || bench.server.endpoint().addr();
        let ready = || if relayed { addr().relay_urls().next().is_some() } else { !addr().is_empty() };
        for _ in 0..200 { if ready() { break; } std::thread::sleep(Duration::from_millis(50)); }
        book.add_endpoint_info(addr());
        bench
    }
    fn code(&self) -> String {
        let c = Code::new(self.server.id);
        self.door.codes.lock().unwrap().insert(c.secret.clone());
        c.to_string()
    }
    fn device(&self, name: &str) -> Link { Link::open(self.dir.join(name), self.net.clone()).unwrap() }
}
impl Drop for Bench { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }

fn text(l: &Link, method: &str, target: &str, body: &[u8]) -> Result<(u16, String), Fault> {
    let mut a = l.call(method, target, "", body)?;
    let mut t = String::new();
    a.body.read_to_string(&mut t).unwrap();
    Ok((a.status, t))
}

fn home(b: Builder) -> Builder { b.relay_mode(RelayMode::Disabled) }

#[test]
fn pairs_once_and_talks() {
    let b = Bench::new("habla", false, home);
    let (pc, code) = (b.device("pc"), b.code());
    assert_eq!(text(&pc, "GET", "/api/who", b"").unwrap_err(), Fault::Unpaired);
    pc.pair(&code, "Portátil\n de César").unwrap();
    assert_eq!(b.door.devices.lock().unwrap().values().collect::<Vec<_>>(), ["Portátil de César"]);
    let (status, who) = text(&pc, "GET", "/api/who?q=a%20b", b"").unwrap();
    assert!(status == 200 && who.starts_with("GET ") && who.ends_with(" a b"), "{who}");
    assert_eq!(text(&pc, "GET", "/api/nada", b"").unwrap().0, 404);
    assert_eq!(pc.state().get("via").str(), "direct");

    // El código ya está gastado y uno inventado tampoco vale. Lo que había sigue funcionando.
    let phone = b.device("movil");
    assert!(matches!(phone.pair(&code, "Móvil"), Err(Fault::Code(_))));
    assert!(matches!(phone.pair(&Code::new(b.server.id).to_string(), "Móvil"), Err(Fault::Code(_))));
    assert!(matches!(pc.pair(&code, "Otra vez"), Err(Fault::Code(_))));
    assert_eq!(text(&pc, "GET", "/api/who", b"").unwrap().0, 200);

    // Al abrir la app otra vez no hay que repetir nada.
    drop(pc);
    assert_eq!(text(&b.device("pc"), "GET", "/api/who", b"").unwrap().0, 200);
}

#[test]
fn big_bodies_and_many_at_once() {
    let b = Bench::new("grande", false, home);
    let pc = Arc::new(b.device("pc"));
    pc.pair(&b.code(), "PC").unwrap();
    let photo: Vec<u8> = (0..4_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect();
    let all: Vec<_> = (0..8).map(|_| { let (pc, photo) = (pc.clone(), photo.clone()); std::thread::spawn(move || {
        let mut back = Vec::new();
        pc.call("PUT", "/api/echo", "image/jpeg", &photo).unwrap().body.read_to_end(&mut back).unwrap();
        assert!(back == photo);
    }) }).collect();
    for t in all { t.join().unwrap(); }
    assert_eq!(text(&pc, "PUT", "/api/echo", &vec![0; 13 << 20]).unwrap().0, 413);
}

#[test]
fn answers_arrive_little_by_little() {
    let b = Bench::new("poco", false, home);
    let pc = b.device("pc");
    pc.pair(&b.code(), "PC").unwrap();
    let from = Instant::now();
    let mut body = pc.call("POST", "/api/slow", "", b"").unwrap().body;
    let mut first = [0; 2];
    body.read_exact(&mut first).unwrap();
    assert!(&first == b"0\n" && from.elapsed() < Duration::from_millis(280), "{:?}", from.elapsed());
}

#[test]
fn strangers_and_removed_devices_stay_out() {
    let b = Bench::new("fuera", false, home);
    let pc = b.device("pc");
    pc.pair(&b.code(), "PC").unwrap();
    text(&pc, "GET", "/api/who", b"").unwrap();
    // Se quita con la conexión abierta: la siguiente petición ya no pasa, ni las de después.
    b.door.devices.lock().unwrap().clear();
    for _ in 0..3 { assert_eq!(text(&pc, "GET", "/api/who", b"").unwrap_err(), Fault::Revoked); }

    // Quien conoce la dirección del servidor pero no está en la lista.
    let thief = b.device("ladron");
    std::fs::write(b.dir.join("ladron"), format!(r#"{{"key":"{}","server":"{}","addrs":[]}}"#, data_encoding::HEXLOWER.encode(&SecretKey::generate().to_bytes()), b.server.id)).unwrap();
    drop(thief);
    assert_eq!(text(&b.device("ladron"), "GET", "/api/who", b"").unwrap_err(), Fault::Revoked);
}

#[test]
fn headers_cannot_be_smuggled() {
    let b = Bench::new("cuela", false, home);
    let pc = b.device("pc");
    pc.pair(&b.code(), "PC").unwrap();
    for t in ["/api/who HTTP/1.1\r\nX: y", "/api/who\n", "/api/who x"] { assert!(matches!(pc.call("GET", t, "", b""), Err(Fault::Code(_))), "{t:?}"); }
}

/// El intercambio de claves tiene que ser el híbrido poscuántico: quien grabe hoy no podrá descifrar mañana.
#[test]
fn key_exchange_is_post_quantum() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let make = || home(iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)).alpns(vec![b"x".to_vec()]).bind();
        let (a, b) = (make().await.unwrap(), make().await.unwrap());
        let (to, b2) = (b.addr(), b.clone());
        let other = tokio::spawn(async move { b2.accept().await.unwrap().await.unwrap() });
        let conn = a.connect(to, b"x").await.unwrap();
        let data = conn.handshake_data().unwrap().downcast::<noq_proto::crypto::rustls::HandshakeData>().unwrap();
        assert_eq!(format!("{:?}", data.negotiated_key_exchange_group.unwrap()), "X25519MLKEM768");
        drop(other.await);
    });
}

/// Un repetidor de paso que apunta todo lo que ve en los dos sentidos.
fn spy(to: std::net::SocketAddr) -> (RelayUrl, Arc<Mutex<Vec<u8>>>) {
    let (l, seen) = (TcpListener::bind("127.0.0.1:0").unwrap(), Arc::new(Mutex::new(Vec::new())));
    let (url, log) = (format!("http://{}", l.local_addr().unwrap()).parse().unwrap(), seen.clone());
    std::thread::spawn(move || for a in l.incoming().flatten() {
        let b = TcpStream::connect(to).unwrap();
        for (mut from, mut to) in [(a.try_clone().unwrap(), b.try_clone().unwrap()), (b, a)] {
            let log = log.clone();
            std::thread::spawn(move || {
                let mut buf = [0; 65536];
                while let Ok(n @ 1..) = from.read(&mut buf) { log.lock().unwrap().extend(&buf[..n]); if to.write_all(&buf[..n]).is_err() { break; } }
            });
        }
    });
    (url, seen)
}

/// Sin camino directo entre los dos, como con datos móviles y dos routers por medio.
#[test]
fn through_a_relay_that_reads_nothing() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut config = iroh_relay::server::ServerConfig::default();
    config.relay = Some(iroh_relay::server::RelayConfig::new(([127, 0, 0, 1], 0)));
    let relay = rt.block_on(iroh_relay::server::Server::spawn(config)).unwrap();
    let (url, seen) = spy(relay.http_addr().unwrap());
    let b = Bench::new("repetidor", true, move |b| b.clear_ip_transports().relay_mode(RelayMode::custom([url.clone()])));
    let phone = b.device("movil");
    let code = b.code();
    phone.pair(&code, "Móvil").unwrap();
    let secret = "LA-FICHA-QUE-NADIE-MAS-DEBE-LEER".repeat(200);
    assert_eq!(text(&phone, "POST", "/api/echo", secret.as_bytes()).unwrap(), (200, secret.clone()));
    assert_eq!(phone.state().get("via").str(), "relay");
    let seen = seen.lock().unwrap();
    assert!(seen.len() > 2 * secret.len(), "ha pasado por el repetidor: {} bytes", seen.len());
    let has = |x: &[u8]| seen.windows(x.len()).any(|w| w == x);
    for x in ["LA-FICHA-QUE", "/api/echo", "Content-Length", &Code::parse(&code).unwrap().secret] { assert!(!has(x.as_bytes()), "el repetidor ha leído «{x}»"); }
}

/// Con los servicios públicos de iroh: `cargo test -p zettel-link -- --ignored`.
/// El dispositivo solo conoce el código. No hay dirección ni camino directo.
#[test]
#[ignore = "necesita internet"]
fn over_the_internet() {
    let door = Arc::new(Door::default());
    let far = |net: Net| -> Net { Arc::new(move |b| net(b).clear_ip_transports()) };
    let server = listen(SecretKey::generate(), 0, far(public(true)), door.clone(), Arc::new(|_, _| Response::new(200, "text/plain", "hola"))).unwrap();
    let code = Code::new(server.id);
    let file = std::env::temp_dir().join(format!("zettel-internet-{}", std::process::id()));
    let phone = Link::open(file.clone(), far(public(false))).unwrap();
    let from = Instant::now();
    loop { // el anuncio en el directorio tarda unos segundos
        door.codes.lock().unwrap().insert(code.secret.clone());
        match phone.pair(&code.to_string(), "Móvil") { Ok(()) => break, Err(e) => assert!(from.elapsed() < Duration::from_secs(120), "{e}") }
    }
    println!("vinculado en {:?}", from.elapsed());
    assert_eq!(text(&phone, "GET", "/api/hola", b"").unwrap(), (200, "hola".into()));
    assert_eq!(phone.state().get("via").str(), "relay");
    let _ = std::fs::remove_file(file);
}
