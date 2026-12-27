//! El índice común del servidor: mantiene al día los vectores de las fichas sincronizadas
//! y responde búsquedas por significado. Nunca se llama al modelo con el fichero
//! bloqueado: si va lento, lo demás sigue.

use crate::repo::SqliteRepo;
use std::{sync::{Arc, Condvar, Mutex, RwLock}, time::{Duration, Instant}};
use zettel_common::engine::{Engine, Role};
use zettel_core::{semantic::Vectors, Id, Result, Zettel};

type Shared = Arc<Mutex<Zettel<SqliteRepo>>>;
type Pairs = Arc<Vec<(Id, Id, f32)>>;

pub struct Semantic {
    zettel: Shared,
    engine: Arc<Engine>,
    /// Modelo del que son los vectores. Al elegir otro se vacía y se llena de nuevo.
    index: RwLock<(String, Vectors)>,
    state: Mutex<State>,
    bell: Condvar,
}

#[derive(Default, Clone)]
struct State { error: Option<String>, ready: bool, rung: bool, version: u64, pairs: Option<(u64, Pairs)> }

pub struct Status { pub model: String, pub ready: bool, pub indexed: usize, pub error: Option<String> }

impl Semantic {
    pub fn start(zettel: Shared, engine: Arc<Engine>) -> Arc<Self> {
        let me = Arc::new(Self { zettel, engine, index: Default::default(), state: Default::default(), bell: Condvar::new() });
        let worker = me.clone();
        std::thread::spawn(move || loop {
            let wait = match worker.index() {
                Ok(()) => { worker.note(None); 60 }
                Err(e) => { worker.note(Some(e.to_string())); 20 }
            };
            let state = worker.state.lock().unwrap();
            let (mut state, _) = worker.bell.wait_timeout_while(state, Duration::from_secs(wait), |s| !s.rung).unwrap();
            state.rung = false;
        });
        me
    }

    /// Avisa de que hay fichas nuevas o cambiadas, u otro modelo.
    pub fn wake(&self) { self.state.lock().unwrap().rung = true; self.bell.notify_one(); }

    /// Nada si no hay modelo de búsqueda elegido.
    pub fn status(&self) -> Option<Status> {
        let model = self.engine.chosen(Role::Embed)?;
        let index = self.index.read().unwrap();
        let s = self.state.lock().unwrap();
        let same = index.0 == model;
        Some(Status { ready: same && s.ready, indexed: if same { index.1.len() } else { 0 }, error: s.error.clone(), model })
    }

    fn note(&self, error: Option<String>) {
        let mut s = self.state.lock().unwrap();
        if error.is_some() && error != s.error { eprintln!("semántica: {}", error.as_deref().unwrap()); }
        s.ready = error.is_none();
        s.error = error;
    }

    fn index(&self) -> Result<()> {
        let (started, mut done) = (Instant::now(), 0);
        // En cada vuelta se mira qué modelo toca: puede cambiar a mitad.
        while let Some(model) = self.engine.chosen(Role::Embed) {
            if self.index.read().unwrap().0 != model {
                let mut v = Vectors::default();
                for (id, row) in self.zettel.lock().unwrap().repo().embeddings(&model)? { v.set(id, &row); }
                *self.index.write().unwrap() = (model.clone(), v);
                self.state.lock().unwrap().version += 1;
            }
            let notes = self.zettel.lock().unwrap().repo().unembedded(&model, 16)?;
            if notes.is_empty() {
                if done == 0 { self.engine.query(&model, "prueba")?; } // ¿sigue ahí el modelo?
                break;
            }
            let texts: Vec<_> = notes.iter().map(|n| (n.title.clone(), format!("{} {}", n.body.replace("[[", "").replace("]]", ""), n.quote).trim().into())).collect();
            let rows: Vec<_> = self.engine.documents(&model, &texts)?.into_iter().zip(&notes).map(|(v, n)| (n.id, n.rev, v)).collect();
            self.zettel.lock().unwrap().repo_mut().save_embeddings(&model, &rows)?;
            let mut index = self.index.write().unwrap();
            for (id, _, row) in &rows { index.1.set(*id, row); }
            drop(index);
            done += rows.len();
            let mut s = self.state.lock().unwrap();
            s.version += 1;
            (s.ready, s.error) = (true, None);
        }
        if done > 0 { println!("semántica: {done} fichas en {:.1?}", started.elapsed()); }
        Ok(())
    }

    pub fn search(&self, text: &str, k: usize) -> Result<Vec<(Id, f32)>> {
        let q = self.engine.query(&self.engine.embedder()?, text)?;
        Ok(self.index.read().unwrap().1.nearest(&q, k))
    }

    /// Parejas de fichas que hablan de lo mismo, estén enlazadas o no.
    pub fn pairs(&self) -> Pairs {
        let version = {
            let s = self.state.lock().unwrap();
            if let Some((v, p)) = &s.pairs { if *v == s.version { return p.clone(); } }
            s.version
        };
        let copy = self.index.read().unwrap().1.clone();
        let pairs = Arc::new(copy.pairs(4));
        self.state.lock().unwrap().pairs = Some((version, pairs.clone()));
        pairs
    }
}
