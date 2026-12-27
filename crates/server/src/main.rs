mod api;
mod devices;
mod repo;
mod semantic;
mod sqlite;

use devices::{key_file, Devices};
use repo::SqliteRepo;
use semantic::Semantic;
use std::{error::Error, net::TcpListener, sync::{Arc, Mutex}, time::Instant};
use zettel_common::{engine::Engine, gate::Gate, http, json::Json};
use zettel_core::{Note, NoteDraft, Page, Repository, Source, SourceDraft, SourceKind, Zettel};

const HELP: &str = "\
zettel-server — sincroniza Zettel Note y ejecuta modelos para tus dispositivos

  zettel-server [--db zettel.db] [--udp 8788 | no] [--models-url http://127.0.0.1:11434 | no]
      Los dispositivos se conectan cifrados y sin abrir puertos. Antes hay que vincular cada uno:

  zettel-server pair                Da un código de un solo uso, que caduca a los 10 minutos.
  zettel-server devices             Los dispositivos vinculados.
  zettel-server revoke NOMBRE       Deja de atender a uno. También vale el principio de su identificador.

Además hay HTTP sin cifrar, para la web y para la API. De serie solo en este equipo:

      [--addr 127.0.0.1:8787] [--origin URL]…
      Fuera de 127.0.0.1 exige la variable ZETTEL_TOKEN (16 caracteres o más).
      --origin admite la interfaz web alojada en otra dirección.

La variable ZETTEL_DB hace las veces de --db. Para desarrollar:

  zettel-server demo  [--db zettel.db]                    Llena una base vacía con fichas de ejemplo.
  zettel-server seed  [--db zettel.db] [--notes 12000]    Llena una base vacía con fichas sintéticas.
  zettel-server bench [--db zettel.db]                    Mide las operaciones habituales.
";

type Res<T = ()> = Result<T, Box<dyn Error>>;

fn main() {
    if let Err(e) = run() {
        eprintln!("zettel-server: {e}");
        std::process::exit(1);
    }
}

fn run() -> Res {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let all = |k: &str| args.windows(2).filter(|w| w[0] == k).map(|w| w[1].clone()).collect::<Vec<_>>();
    let opt = |k: &str| all(k).pop();
    let db = opt("--db").or_else(|| std::env::var("ZETTEL_DB").ok()).unwrap_or_else(|| "zettel.db".into());
    match args.first().map(String::as_str) {
        Some("pair") => pair(&devices(&db)?),
        Some("devices") => {
            let all = devices(&db)?.list()?;
            if all.is_empty() { println!("Ningún dispositivo vinculado. Para vincular uno: zettel-server pair"); }
            for d in all { println!("{}  {}  visto {}", &d.id[..12], d.name, ago(d.seen)); }
            Ok(())
        }
        Some("revoke") => {
            let who = args.get(1).filter(|a| !a.starts_with("--")).ok_or("di cuál: zettel-server revoke NOMBRE")?;
            let all = devices(&db)?;
            let d = all.find(who)?;
            all.remove(&d.id)?;
            println!("{} ya no tiene acceso. Lo que tuviera guardado sigue en él.", d.name);
            Ok(())
        }
        Some("demo") => demo(&db),
        Some("seed") => seed(&db, opt("--notes").map_or(Ok(12_000), |n| n.parse())?),
        Some("bench") => bench(&db),
        Some("--version" | "-V") => { println!("zettel-server {}", env!("CARGO_PKG_VERSION")); Ok(()) }
        Some("help" | "--help" | "-h") => { print!("{HELP}"); Ok(()) }
        Some(other) if !other.starts_with("--") => Err(format!("no conozco «{other}». Prueba con zettel-server --help").into()),
        _ => serve(&db, opt("--addr"), all("--origin"), opt("--udp"), &opt("--models-url").unwrap_or_else(|| "http://127.0.0.1:11434".into())),
    }
}

fn open(db: &str) -> Res<Zettel<SqliteRepo>> { Ok(Zettel::open(SqliteRepo::open(db)?)?) }

fn serve(db: &str, addr: Option<String>, origins: Vec<String>, udp: Option<String>, models: &str) -> Res {
    let listener = TcpListener::bind(addr.as_deref().unwrap_or("127.0.0.1:8787"))?;
    let addr = listener.local_addr()?;
    let token = std::env::var("ZETTEL_TOKEN").ok().filter(|t| !t.is_empty());
    if token.as_ref().map_or(!addr.ip().is_loopback(), |t| t.len() < 16) {
        return Err("para abrir el servidor a la red define ZETTEL_TOKEN con 16 caracteres o más".into());
    }
    let engine = if models == "no" { None } else { Some(Engine::open(models, format!("{db}.modelos.json").into())?) };
    let z = open(db)?;
    println!("{} fichas, {} enlaces. Escuchando en http://{addr}", z.len(), z.link_count());
    let zettel = Arc::new(Mutex::new(z));
    let semantic = engine.as_ref().map(|e| Semantic::start(zettel.clone(), e.clone()));
    let paired = if udp.as_deref() == Some("no") { None } else { Some(Arc::new(devices(db)?)) };
    let api = Arc::new(api::Api { gate: Gate { token, origins }, zettel, engine, semantic, devices: paired.clone() });
    let link = paired.map(|d| -> Res<_> {
        let port = udp.map_or(Ok(8788), |p| p.parse()).map_err(|_| "--udp necesita un puerto o «no»")?;
        let api = api.clone();
        let link = zettel_link::listen(zettel_link::key(&key_file(db))?, port, zettel_link::public(true), d.clone(), Arc::new(move |who, r| api.linked(who, r)))?;
        match d.list()?.len() {
            0 => println!("Ningún dispositivo vinculado todavía. Para vincular uno: zettel-server pair"),
            n => println!("Dispositivos vinculados: {n}"),
        }
        Ok(link)
    }).transpose()?;
    match link {
        None => http::serve(listener, move |r| api.handle(r)),
        Some(link) => { std::thread::spawn(move || http::serve(listener, move |r| api.handle(r))); link.wait(); }
    }
    Ok(())
}

fn devices(db: &str) -> Res<Devices> {
    SqliteRepo::open(db)?; // deja la base al día
    Ok(Devices::open(db, zettel_link::key(&key_file(db))?.public())?)
}

fn pair(d: &Devices) -> Res {
    let code = d.code()?.to_string();
    println!("{}\n{code}\n\nPégalo en los ajustes de Zettel Note, en el dispositivo que quieras vincular.\nVale una vez y caduca en {} minutos.", devices::drawn(&devices::qr(&code)), devices::MINUTES);
    Ok(())
}

fn ago(ms: i64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    match (now - ms) / 60_000 { m if m < 2 => "ahora".into(), m if m < 120 => format!("hace {m} minutos"), m if m < 2880 => format!("hace {} horas", m / 60), m => format!("hace {} días", m / 1440) }
}

/// Las mismas fichas de ejemplo que ofrece la interfaz.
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
