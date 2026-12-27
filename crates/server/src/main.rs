mod api;
mod desktop;
mod engine;
mod files;
mod http;
mod json;
mod ocr;
mod ollama;
mod repo;
mod semantic;
mod sqlite;

use engine::Engine;
use files::Files;
use json::Json;
use repo::SqliteRepo;
use semantic::Semantic;
use std::{error::Error, io::{Read, Write}, net::{TcpListener, UdpSocket}, os::unix::fs::OpenOptionsExt, sync::{Arc, Mutex}, time::Instant};
use zettel_core::{Note, NoteDraft, Page, Repository, Source, SourceDraft, SourceKind, Zettel};

const HELP: &str = "\
zettel — Zettel Note: app de escritorio y servidor

  zettel app
      Abre la app de escritorio. Funciona sola; el servidor es opcional.
      --install la añade al menú de aplicaciones y --uninstall la quita.
  zettel serve [--db zettel.db] [--addr 127.0.0.1:8787] [--web carpeta] [--origin URL]…
      Sincroniza tus dispositivos y ejecuta modelos para los que se lo pidan.
      Fuera de 127.0.0.1 exige la variable ZETTEL_TOKEN (16 caracteres o más).
  zettel demo  [--db zettel.db]
      Llena una base vacía con fichas de ejemplo.

  Los modelos los ejecuta Ollama. app, serve y dev admiten [--models-url http://127.0.0.1:11434 | no].

Desarrollo:
  zettel dev   [--db zettel.db] [--addr 0.0.0.0:8787] [--web apps/web]
      Como serve, con enlace para el móvil y recarga al guardar.
  zettel seed  [--db zettel.db] [--notes 12000]
      Llena una base vacía con fichas sintéticas.
  zettel bench [--db zettel.db]
      Mide las operaciones habituales.
";

type Res<T = ()> = Result<T, Box<dyn Error>>;

fn main() {
    if let Err(e) = run() {
        eprintln!("zettel: {e}");
        std::process::exit(1);
    }
}

fn run() -> Res {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let all = |k: &str| args.windows(2).filter(|w| w[0] == k).map(|w| w[1].clone()).collect::<Vec<_>>();
    let opt = |k: &str| all(k).pop();
    let db = opt("--db").unwrap_or_else(|| "zettel.db".into());
    let models = opt("--models-url").unwrap_or_else(|| "http://127.0.0.1:11434".into());
    match args.first().map(String::as_str) {
        Some("app") => desktop::run(args.get(1).map(String::as_str).filter(|a| *a != "--models-url"), &models),
        Some(cmd @ ("serve" | "dev")) => {
            let engine = if models == "no" { None } else { Some(Engine::open(&models, format!("{db}.modelos.json").into())?) };
            let o = Options { db, addr: opt("--addr"), web: opt("--web"), origins: all("--origin"), engine };
            if cmd == "dev" { dev(o) } else { serve(o) }
        }
        Some("demo") => demo(&db),
        Some("seed") => seed(&db, opt("--notes").map_or(Ok(12_000), |n| n.parse())?),
        Some("bench") => bench(&db),
        Some("--version" | "-V") => { println!("zettel {}", env!("CARGO_PKG_VERSION")); Ok(()) }
        None | Some("help" | "--help" | "-h") => { print!("{HELP}"); Ok(()) }
        Some(other) => Err(format!("no conozco «{other}». Prueba con zettel --help").into()),
    }
}

fn open(db: &str) -> Res<Zettel<SqliteRepo>> { Ok(Zettel::open(SqliteRepo::open(db)?)?) }

struct Options { db: String, addr: Option<String>, web: Option<String>, origins: Vec<String>, engine: Option<Arc<Engine>> }

fn serve(o: Options) -> Res {
    let listener = TcpListener::bind(o.addr.as_deref().unwrap_or("127.0.0.1:8787"))?;
    start(o, listener, env_token(), None)
}

fn env_token() -> Option<String> { std::env::var("ZETTEL_TOKEN").ok().filter(|t| !t.is_empty()) }

fn dev(mut o: Options) -> Res {
    let web = o.web.get_or_insert_with(|| "apps/web".into());
    if !std::path::Path::new(&*web).join("index.html").exists() {
        return Err(format!("no encuentro {web}/index.html: ejecútalo desde la raíz del proyecto o usa --web").into());
    }
    let listener = TcpListener::bind(o.addr.as_deref().unwrap_or("0.0.0.0:8787"))?;
    let port = listener.local_addr()?.port();
    let token = match env_token() { Some(t) => t, None => saved_token(&format!("{}.token", o.db))? };
    // Abrir un socket UDP no envía nada: solo dice con qué dirección saldría este equipo.
    let ip = UdpSocket::bind("0.0.0.0:0").and_then(|s| { s.connect("192.0.2.1:9")?; s.local_addr() }).map(|a| a.ip().to_string());
    println!("Este equipo:  http://127.0.0.1:{port}/#token={token}");
    if let Ok(ip) = ip {
        let link = format!("http://{ip}:{port}/#token={token}");
        println!("Tu móvil:     {link}");
        // Con `qrencode` instalado sale también el código para la cámara.
        let _ = std::process::Command::new("qrencode").args(["-t", "ansiutf8", &link]).status();
    }
    start(o, listener, Some(token), Some(std::process::id()))
}

/// El mismo token entre arranques, para no volver a emparejar el móvil.
fn saved_token(path: &str) -> Res<String> {
    if let Ok(t) = std::fs::read_to_string(path) { return Ok(t.trim().into()); }
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut b)?;
    let t: String = b.iter().map(|b| format!("{b:02x}")).collect();
    std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?.write_all(t.as_bytes())?;
    Ok(t)
}

fn start(o: Options, listener: TcpListener, token: Option<String>, dev: Option<u32>) -> Res {
    let addr = listener.local_addr()?;
    if token.as_ref().map_or(!addr.ip().is_loopback(), |t| t.len() < 16) {
        return Err("para abrir el fichero a la red define ZETTEL_TOKEN con 16 caracteres o más".into());
    }
    let z = open(&o.db)?;
    println!("{} fichas, {} enlaces. Escuchando en http://{addr}", z.len(), z.link_count());
    let zettel = Arc::new(Mutex::new(z));
    let semantic = o.engine.as_ref().map(|e| Semantic::start(zettel.clone(), e.clone()));
    let api = api::Api { zettel: Some(zettel), engine: o.engine, semantic, token, origins: o.origins, files: Files { dir: o.web.map(Into::into), dev } };
    http::serve(listener, move |r| api.handle(r));
    Ok(())
}

/// Las mismas fichas de ejemplo que usa la web cuando no hay servidor.
const DEMO: &str = include_str!("../../../apps/web/demo/notes.json");

fn demo(db: &str) -> Res {
    let mut z = open(db)?;
    if !z.is_empty() { return Err("la base ya tiene fichas".into()); }
    let demo = Json::parse(DEMO).ok_or("notes.json no es válido")?;
    let mut sources = Vec::new();
    for s in demo.get("sources").items() {
        sources.push(z.add_source(SourceDraft {
            kind: SourceKind::parse(s.get("kind").str()).ok_or("tipo de fuente desconocido")?,
            title: s.get("title").str().into(), author: s.get("author").str().into(), extent: s.get("extent").uint().unwrap_or(0),
        })?);
    }
    let mut ids = Vec::new();
    for n in demo.get("notes").items() {
        let at = |k: &str, v: &[u32]| n.get(k).uint().and_then(|i| v.get(i as usize).copied());
        ids.push(z.create(NoteDraft { source: at("source", &sources), parent: at("parent", &ids), ..api::draft(n)? })?);
    }
    println!("{} fichas y {} enlaces en {db}", z.len(), z.link_count());
    Ok(())
}

/// Red sintética con la forma de un fichero real: cada ficha suele continuar una
/// reciente de su tema, a veces enlaza otra del mismo hilo y rara vez salta de tema.
fn seed(db: &str, n: u32) -> Res {
    let mut repo = SqliteRepo::open(db)?;
    if !repo.recent(Page { source: None, kind: None, offset: 0, limit: 1 })?.is_empty() { return Err("la base ya tiene fichas".into()); }
    let t = Instant::now();
    let mut s = 0x9E37_79B9u32;
    let mut rnd = move |m: u32| { s ^= s << 13; s ^= s >> 17; s ^= s << 5; s % m.max(1) };
    let topics = (n / 260).clamp(1, 400);
    let per_topic = 5;
    let mut sources = Vec::new();
    for i in 0..topics * per_topic {
        let kind = SourceKind::ALL[[0, 0, 0, 1, 1, 2, 2, 3, 4][rnd(9) as usize]];
        sources.push(repo.save_source(&Source { id: 0, uid: String::new(), kind, title: format!("Fuente de prueba {}", i + 1), author: String::new(), extent: 300, cover: String::new(), updated: 0, rev: 0, note_count: 0 })?);
    }
    let words: Vec<String> = (0..6000).map(|_| (0..3).map(|_| ["ba", "ce", "di", "fo", "gu", "la", "me", "ni", "po", "ru", "sa", "te", "vi", "xo"][rnd(14) as usize]).collect()).collect();
    let mut members: Vec<Vec<u32>> = vec![vec![]; topics as usize];
    let (mut notes, mut links) = (Vec::new(), Vec::new());
    for id in 1..=n {
        let topic = (rnd(topics) * (rnd(1000) + 200) / 1200) as usize; // temas de tamaño desigual
        let mine = &members[topic];
        if !mine.is_empty() && rnd(12) > 0 {
            let len = mine.len() as u32;
            let mother = mine[if rnd(10) < 7 { len - 1 - rnd(len.min(6)) } else { rnd(len) } as usize];
            links.push((id, mother));
            if let (0, Some(&(_, aunt))) = (rnd(5), links.iter().rev().skip(1).take(2000).find(|l| l.0 == mother)) { links.push((id, aunt)); }
        }
        if id > 50 && rnd(60) == 0 { links.push((id, 1 + rnd(id - 1))); }
        members[topic].push(id);
        let mut body = String::new();
        for k in 0..40 {
            let base = if k % 3 == 0 { rnd(6000) } else { (topic as u32 * 14 + rnd(60)) % 6000 };
            body.push_str(&words[base as usize]);
            body.push(' ');
        }
        let reach = rnd(per_topic) + 1; // la primera fuente de cada tema es la más leída
        notes.push(Note {
            id, uid: String::new(), parent: None, rev: 0, address: id.to_string(), title: format!("Ficha de prueba {id}"), body, quote: String::new(),
            source: Some(sources[topic * per_topic as usize + rnd(reach) as usize]),
            locator: Some(rnd(300)), created: 1_767_225_600_000 + id as i64 * 60_000, updated: 0,
        });
    }
    repo.bulk(&notes, &links)?;
    println!("{n} fichas en {:.1?}", t.elapsed());
    Ok(())
}

fn bench(db: &str) -> Res {
    let t = Instant::now();
    let mut z = open(db)?;
    let (n, m) = (z.len() as u32, z.link_count());
    println!("{n} fichas, {m} enlaces\nabrir                {:>10.2?}", t.elapsed());
    let t = Instant::now();
    let bytes = z.map()?.len();
    println!("mapa                 {:>10.2?}   {} KB", t.elapsed(), bytes / 1024);
    let ids: Vec<u32> = (0..200).map(|i| 1 + (i * 7919) % n).collect();
    let words: Vec<String> = ids.iter().map(|&id| Ok(z.view(id)?.note.body.split(' ').next().unwrap_or("").to_string())).collect::<Res<_>>()?;
    let mut time = |name: &str, f: &mut dyn FnMut(&mut Zettel<SqliteRepo>, u32) -> Res| -> Res {
        let mut v = Vec::new();
        for &id in &ids { let t = Instant::now(); f(&mut z, id)?; v.push(t.elapsed()); }
        v.sort();
        println!("{name:<20} {:>10.2?}   p99 {:.2?}", v[v.len() / 2], v[v.len() * 99 / 100]);
        Ok(())
    };
    time("abrir ficha", &mut |z, id| { z.view(id)?; Ok(()) })?;
    let mut word = words.iter();
    time("buscar", &mut |z, _| { z.search(word.next().unwrap(), 50)?; Ok(()) })?;
    time("camino entre dos", &mut |z, id| { z.path(id, 1 + (id * 31) % n)?; Ok(()) })?;
    let mut k = 0;
    time("crear ficha", &mut |z, id| {
        k += 1;
        z.create(NoteDraft { title: format!("Banco {k} {:?}", Instant::now()), body: format!("[[Ficha de prueba {id}]]"), ..Default::default() })?;
        Ok(())
    })?;
    let t = Instant::now();
    z.map()?;
    println!("mapa tras 200 altas  {:>10.2?}", t.elapsed());
    Ok(())
}
