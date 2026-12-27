//! Adaptador SQLite del puerto [`Repository`].

use crate::{args, sqlite::{Db, Row}};
use zettel_core::{layout::Point, markup, sync::{Changes, DraftChange, DraftState, NoteChange, SourceChange}, Error, Id, Note, NoteRef, Page, Repository, Result, Source, SourceKind};

pub struct SqliteRepo(Db);

/// Cada entrada lleva la base de la versión `i` a la `i + 1`. Nunca se editan: se añaden.
const MIGRATIONS: &[&str] = &["
    CREATE TABLE sources(
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        uid TEXT NOT NULL UNIQUE DEFAULT (lower(hex(randomblob(16)))),
        kind INTEGER NOT NULL, title TEXT NOT NULL, author TEXT NOT NULL DEFAULT '', extent INTEGER NOT NULL DEFAULT 0);
    CREATE TABLE notes(
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        uid TEXT NOT NULL UNIQUE DEFAULT (lower(hex(randomblob(16)))),
        address TEXT NOT NULL UNIQUE, title TEXT NOT NULL, title_key TEXT NOT NULL UNIQUE,
        body TEXT NOT NULL DEFAULT '', quote TEXT NOT NULL DEFAULT '',
        source_id INTEGER REFERENCES sources(id) ON DELETE SET NULL, locator INTEGER,
        created INTEGER NOT NULL, updated INTEGER NOT NULL);
    CREATE INDEX notes_source ON notes(source_id, id);
    CREATE TABLE links(
        src INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
        dst INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
        PRIMARY KEY(src, dst)) WITHOUT ROWID;
    CREATE INDEX links_back ON links(dst);
    CREATE TABLE positions(
        note_id INTEGER PRIMARY KEY REFERENCES notes(id) ON DELETE CASCADE, x REAL NOT NULL, y REAL NOT NULL);
    CREATE VIRTUAL TABLE notes_fts USING fts5(
        title, body, quote, content='notes', content_rowid='id',
        tokenize=\"unicode61 remove_diacritics 2\", prefix='2 3');
    CREATE TRIGGER notes_ai AFTER INSERT ON notes BEGIN
        INSERT INTO notes_fts(rowid, title, body, quote) VALUES(new.id, new.title, new.body, new.quote); END;
    CREATE TRIGGER notes_ad AFTER DELETE ON notes BEGIN
        INSERT INTO notes_fts(notes_fts, rowid, title, body, quote) VALUES('delete', old.id, old.title, old.body, old.quote); END;
    CREATE TRIGGER notes_au AFTER UPDATE OF title, body, quote ON notes BEGIN
        INSERT INTO notes_fts(notes_fts, rowid, title, body, quote) VALUES('delete', old.id, old.title, old.body, old.quote);
        INSERT INTO notes_fts(rowid, title, body, quote) VALUES(new.id, new.title, new.body, new.quote); END;
", "
    ALTER TABLE notes ADD COLUMN parent_id INTEGER REFERENCES notes(id) ON DELETE SET NULL;
    ALTER TABLE notes ADD COLUMN rev INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE sources ADD COLUMN cover TEXT NOT NULL DEFAULT '';
    ALTER TABLE sources ADD COLUMN updated INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE sources ADD COLUMN rev INTEGER NOT NULL DEFAULT 0;
    UPDATE notes SET rev = id, parent_id = (
        SELECT p.id FROM links l JOIN notes p ON p.id = l.dst
        WHERE l.src = notes.id AND notes.address GLOB '*[a-z]*' AND length(p.address) < length(notes.address)
          AND substr(notes.address, 1, length(p.address)) = p.address
        ORDER BY length(p.address) DESC LIMIT 1);
    UPDATE sources SET rev = id + (SELECT coalesce(max(id), 0) FROM notes);
    CREATE INDEX notes_rev ON notes(rev);
    CREATE INDEX sources_rev ON sources(rev);
    CREATE TABLE counter(rev INTEGER NOT NULL, server TEXT NOT NULL);
    INSERT INTO counter SELECT (SELECT coalesce(max(id), 0) FROM notes) + (SELECT coalesce(max(id), 0) FROM sources), lower(hex(randomblob(16)));
    CREATE TABLE tombstones(uid TEXT PRIMARY KEY, is_note INTEGER NOT NULL, rev INTEGER NOT NULL);
    CREATE INDEX tombstones_rev ON tombstones(rev);
    CREATE TABLE blobs(id TEXT PRIMARY KEY, data BLOB NOT NULL);
    CREATE TABLE embeddings(
        note_id INTEGER PRIMARY KEY REFERENCES notes(id) ON DELETE CASCADE,
        model TEXT NOT NULL, rev INTEGER NOT NULL, v BLOB NOT NULL);
", "
    -- El mapa cambió de fuerzas: las posiciones guardadas se calculan de nuevo.
    DELETE FROM positions;
", "
    -- Y otra vez, al añadir la fuerza hacia el centro.
    DELETE FROM positions;
", "
    -- Y otra más: ahora cuenta el tamaño de cada tarjeta.
    DELETE FROM positions;
", "
    -- Borradores. Guardan fuente y ficha por `uid`: pueden llegar antes que ellas.
    CREATE TABLE drafts(
        uid TEXT PRIMARY KEY, rev INTEGER NOT NULL, source TEXT NOT NULL DEFAULT '', locator INTEGER,
        text TEXT NOT NULL DEFAULT '', quote TEXT NOT NULL DEFAULT '', image TEXT NOT NULL DEFAULT '',
        state INTEGER NOT NULL DEFAULT 0, note TEXT NOT NULL DEFAULT '', created INTEGER NOT NULL, updated INTEGER NOT NULL);
    CREATE INDEX drafts_rev ON drafts(rev);
    -- 0 fuente, 1 ficha, 2 borrador.
    ALTER TABLE tombstones RENAME COLUMN is_note TO what;
", "
    -- Dispositivos vinculados (ver devices.rs) y códigos pendientes de usar.
    CREATE TABLE devices(id TEXT PRIMARY KEY, name TEXT NOT NULL, created INTEGER NOT NULL, seen INTEGER NOT NULL);
    CREATE TABLE codes(secret TEXT PRIMARY KEY, expires INTEGER NOT NULL);
"];

const DRAFT: &str = "uid,rev,source,locator,text,quote,image,state,note,created,updated";

fn draft(r: &Row) -> DraftChange {
    let some = |i: usize| Some(r.text(i)).filter(|s| !s.is_empty());
    DraftChange {
        uid: r.text(0), rev: r.int(1), deleted: false, source: some(2), locator: r.opt(3), text: r.text(4), quote: r.text(5), image: r.text(6),
        state: match r.int(7) { 1 => DraftState::Card, 2 => DraftState::Kept, _ => DraftState::Open }, note: some(8), created: r.int(9), updated: r.int(10),
    }
}

const NOTE: &str = "n.id, n.address, n.title, n.body, n.quote, n.source_id, n.locator, n.created, n.updated, n.uid, n.parent_id, n.rev";

fn kind(k: i64) -> SourceKind { SourceKind::ALL.get(k as usize).copied().unwrap_or(SourceKind::Document) }

fn note(r: &Row) -> Note {
    Note {
        id: r.id(0), address: r.text(1), title: r.text(2), body: r.text(3), quote: r.text(4),
        source: r.opt(5), locator: r.opt(6), created: r.int(7), updated: r.int(8), uid: r.text(9), parent: r.opt(10), rev: r.int(11),
    }
}

impl SqliteRepo {
    pub fn open(path: &str) -> Result<Self> {
        let db = Db::open(path)?;
        db.batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA cache_size=-32000;")?;
        let version = db.query("PRAGMA user_version", &[], |r| r.int(0))?[0] as usize;
        if version > MIGRATIONS.len() {
            return Err(Error::Storage("La base de datos es de una versión más nueva de Zettel Note".into()));
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
            db.transaction(|| {
                db.batch(sql)?;
                db.batch(&format!("PRAGMA user_version={}", i + 1))
            })?;
        }
        Ok(Self(db))
    }

    /// Carga masiva para pruebas: una sola transacción.
    pub fn bulk(&mut self, notes: &[Note], links: &[(Id, Id)]) -> Result<()> {
        self.0.transaction(|| {
            let mut n = self.0.prepare("INSERT INTO notes(id,address,title,title_key,body,quote,source_id,locator,created,updated,rev) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?1 + (SELECT rev FROM counter))")?;
            for v in notes {
                n.run(args![v.id, &v.address, &v.title, &markup::fold(&v.title), &v.body, &v.quote, v.source, v.locator, v.created, v.updated])?;
            }
            let mut l = self.0.prepare("INSERT OR IGNORE INTO links VALUES(?,?)")?;
            for &(a, b) in links { l.run(args![a, b])?; }
            drop((n, l));
            self.0.batch("UPDATE counter SET rev = rev + (SELECT max(id) FROM notes)")
        })
    }
}

/// Lo que solo necesita el servidor: imágenes y vectores.
impl SqliteRepo {
    fn next_rev(&self) -> Result<i64> {
        self.0.run("UPDATE counter SET rev = rev + 1", &[])?;
        Ok(self.0.query("SELECT rev FROM counter", &[], |r| r.int(0))?[0])
    }

    /// Distingue esta base de cualquier otra.
    pub fn server_id(&self) -> Result<String> { Ok(self.0.query("SELECT server FROM counter", &[], |r| r.text(0))?.remove(0)) }

    pub fn blob(&self, id: &str) -> Result<Vec<u8>> {
        self.0.query("SELECT data FROM blobs WHERE id = ?", args![id], |r| r.blob(0))?.pop().ok_or(Error::NotFound)
    }
    pub fn save_blob(&mut self, id: &str, data: &[u8]) -> Result<()> {
        self.0.run("INSERT OR REPLACE INTO blobs VALUES(?,?)", args![id, data])?;
        self.0.run("DELETE FROM blobs WHERE id NOT IN (SELECT cover FROM sources UNION SELECT image FROM drafts)", &[])
    }
    /// Portadas y fotos de borradores que aún no han llegado.
    pub fn missing_blobs(&self) -> Result<Vec<String>> {
        self.0.query("SELECT id FROM (SELECT cover AS id FROM sources UNION SELECT image FROM drafts) WHERE id <> '' AND id NOT IN (SELECT id FROM blobs)", &[], |r| r.text(0))
    }

    /// Fichas sin vector, o con uno de otro modelo o de un texto anterior.
    pub fn unembedded(&self, model: &str, limit: usize) -> Result<Vec<Note>> {
        self.0.query(
            &format!("SELECT {NOTE} FROM notes n LEFT JOIN embeddings e ON e.note_id = n.id WHERE e.note_id IS NULL OR e.model <> ? OR e.rev <> n.rev ORDER BY n.id DESC LIMIT ?"),
            args![model, limit as i64], note)
    }
    pub fn save_embeddings(&mut self, model: &str, rows: &[(Id, i64, Vec<i8>)]) -> Result<()> {
        self.0.transaction(|| {
            // Una ficha borrada mientras se calculaba su vector no tiene dónde guardarlo.
            let mut st = self.0.prepare("INSERT OR REPLACE INTO embeddings SELECT id, ?2, ?3, ?4 FROM notes WHERE id = ?1")?;
            for (id, rev, v) in rows {
                let bytes: Vec<u8> = v.iter().map(|&x| x as u8).collect();
                st.run(args![*id, model, *rev, bytes.as_slice()])?;
            }
            Ok(())
        })
    }
    pub fn embeddings(&self, model: &str) -> Result<Vec<(Id, Vec<i8>)>> {
        self.0.query("SELECT note_id, v FROM embeddings WHERE model = ?", args![model], |r| (r.id(0), r.blob(1).into_iter().map(|x| x as i8).collect()))
    }
}

impl Repository for SqliteRepo {
    fn sources(&self) -> Result<Vec<Source>> {
        self.0.query(
            "SELECT s.id, s.kind, s.title, s.author, s.extent, (SELECT count(*) FROM notes WHERE source_id = s.id), s.uid, s.cover, s.updated, s.rev FROM sources s ORDER BY s.id DESC",
            &[],
            |r| Source {
                id: r.id(0), kind: kind(r.int(1)), title: r.text(2), author: r.text(3), extent: r.id(4), note_count: r.id(5),
                uid: r.text(6), cover: r.text(7), updated: r.int(8), rev: r.int(9),
            },
        )
    }

    fn save_source(&mut self, s: &Source) -> Result<Id> {
        let db = &self.0;
        db.transaction(|| {
            let (rev, k) = (self.next_rev()?, s.kind as u8 as u32);
            if s.id == 0 {
                db.run("INSERT INTO sources(uid,kind,title,author,extent,cover,updated,rev) VALUES(coalesce(nullif(?,''), lower(hex(randomblob(16)))),?,?,?,?,?,?,?)",
                    args![&s.uid, k, &s.title, &s.author, s.extent, &s.cover, s.updated, rev])?;
                db.run("DELETE FROM tombstones WHERE uid = ?", args![&s.uid])?;
                // `DELETE` no cambia el último id insertado.
                return Ok(db.last_id() as Id);
            }
            db.run("UPDATE sources SET kind=?, title=?, author=?, extent=?, cover=?, updated=?, rev=? WHERE id=?",
                args![k, &s.title, &s.author, s.extent, &s.cover, s.updated, rev, s.id])?;
            Ok(s.id)
        })
    }

    fn remove_source(&mut self, id: Id) -> Result<()> {
        self.0.transaction(|| {
            self.0.run("INSERT OR REPLACE INTO tombstones SELECT uid, 0, ? FROM sources WHERE id = ?", args![self.next_rev()?, id])?;
            self.0.run("DELETE FROM sources WHERE id = ?", args![id])
        })
    }

    fn note(&self, id: Id) -> Result<Note> {
        self.0.query(&format!("SELECT {NOTE} FROM notes n WHERE id = ?"), args![id], note)?.pop().ok_or(Error::NotFound)
    }

    fn note_refs(&self, ids: &[Id]) -> Result<Vec<NoteRef>> {
        let mut st = self.0.prepare("SELECT n.id, n.address, n.title, s.kind FROM notes n LEFT JOIN sources s ON s.id = n.source_id WHERE n.id = ?")?;
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            out.extend(st.query(args![id], |r| NoteRef {
                id: r.id(0), address: r.text(1), title: r.text(2),
                kind: r.opt(3).and_then(|k| SourceKind::ALL.get(k as usize).copied()),
            })?);
        }
        Ok(out)
    }

    fn recent(&self, p: Page) -> Result<Vec<Note>> {
        // La condición se escribe según el filtro para que SQLite use el índice adecuado.
        let (cond, arg) = match (p.source, p.kind) {
            (Some(s), _) => ("source_id = ?1", s),
            (None, Some(k)) => ("source_id IN (SELECT id FROM sources WHERE kind = ?1)", k as u8 as u32),
            (None, None) => ("?1 = 0", 0),
        };
        self.0.query(&format!("SELECT {NOTE} FROM notes n WHERE {cond} ORDER BY id DESC LIMIT ?2 OFFSET ?3"), args![arg, p.limit as i64, p.offset as i64], note)
    }

    fn search(&self, query: &str, limit: usize) -> Result<Vec<Note>> {
        // Cada palabra entre comillas: lo que se escribe nunca es sintaxis de FTS5.
        let terms: Vec<String> = query.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| format!("\"{w}\"*")).collect();
        if terms.is_empty() { return Ok(vec![]); }
        let mut out = self.0.query(&format!("SELECT {NOTE} FROM notes n WHERE address = ?"), args![query.trim()], note)?;
        let sql = format!("SELECT {NOTE} FROM notes_fts f JOIN notes n ON n.id = f.rowid WHERE notes_fts MATCH ? ORDER BY bm25(notes_fts, 8.0, 2.0, 1.0) LIMIT ?");
        let mut hits = self.0.query(&sql, args![&terms.join(" "), limit as i64], note)?;
        // Si ninguna ficha tiene todas las palabras, vale con alguna.
        if hits.is_empty() && terms.len() > 1 { hits = self.0.query(&sql, args![&terms.join(" OR "), limit as i64], note)?; }
        out.extend(hits);
        let first = out.first().map(|n| n.id);
        let mut k = 0;
        out.retain(|n| { k += 1; k == 1 || Some(n.id) != first });
        out.truncate(limit);
        Ok(out)
    }

    fn each_note(&self, f: &mut dyn FnMut(Note)) -> Result<()> {
        self.0.query(&format!("SELECT {NOTE} FROM notes n ORDER BY id"), &[], |r| f(note(r))).map(|_| ())
    }

    fn save(&mut self, n: &Note, links: &[Id], touched: &[Note]) -> Result<Id> {
        let db = &self.0;
        db.transaction(|| {
            let key = markup::fold(&n.title);
            let id = if n.id == 0 {
                db.run("INSERT INTO notes(uid,address,title,title_key,body,quote,source_id,locator,created,updated,parent_id,rev) VALUES(coalesce(nullif(?,''), lower(hex(randomblob(16)))),?,?,?,?,?,?,?,?,?,?,?)",
                    args![&n.uid, &n.address, &n.title, &key, &n.body, &n.quote, n.source, n.locator, n.created, n.updated, n.parent, self.next_rev()?])?;
                let id = db.last_id() as Id;
                db.run("DELETE FROM tombstones WHERE uid = ?", args![&n.uid])?;
                id
            } else {
                db.run("UPDATE notes SET title=?, title_key=?, body=?, quote=?, source_id=?, locator=?, updated=?, parent_id=?, rev=? WHERE id=?",
                    args![&n.title, &key, &n.body, &n.quote, n.source, n.locator, n.updated, n.parent, self.next_rev()?, n.id])?;
                db.run("DELETE FROM links WHERE src = ?", args![n.id])?;
                n.id
            };
            let mut st = db.prepare("INSERT OR IGNORE INTO links VALUES(?,?)")?;
            for &l in links { st.run(args![id, l])?; }
            for t in touched { db.run("UPDATE notes SET body = ?, updated = ?, rev = ? WHERE id = ?", args![&t.body, t.updated, self.next_rev()?, t.id])?; }
            Ok(id)
        })
    }

    fn remove(&mut self, id: Id) -> Result<()> {
        self.0.transaction(|| {
            self.0.run("INSERT OR REPLACE INTO tombstones SELECT uid, 1, ? FROM notes WHERE id = ?", args![self.next_rev()?, id])?;
            self.0.run("DELETE FROM notes WHERE id = ?", args![id])
        })
    }

    fn draft(&self, uid: &str) -> Result<Option<DraftChange>> {
        Ok(self.0.query(&format!("SELECT {DRAFT} FROM drafts WHERE uid = ?"), args![uid], draft)?.pop())
    }
    fn save_draft(&mut self, d: &DraftChange) -> Result<()> {
        self.0.transaction(|| {
            self.0.run(&format!("INSERT OR REPLACE INTO drafts({DRAFT}) VALUES(coalesce(nullif(?,''), lower(hex(randomblob(16)))),?,?,?,?,?,?,?,?,?,?)"), args![
                &d.uid, self.next_rev()?, d.source.as_deref().unwrap_or(""), d.locator, &d.text, &d.quote, &d.image, d.state as u8 as u32,
                d.note.as_deref().unwrap_or(""), d.created, d.updated])?;
            self.0.run("DELETE FROM tombstones WHERE uid = ?", args![&d.uid])
        })
    }
    fn remove_draft(&mut self, uid: &str) -> Result<()> {
        self.0.transaction(|| {
            self.0.run("INSERT OR REPLACE INTO tombstones VALUES(?, 2, ?)", args![uid, self.next_rev()?])?;
            self.0.run("DELETE FROM drafts WHERE uid = ?", args![uid])
        })
    }

    fn changes(&self, since: i64, limit: usize) -> Result<Changes> {
        // Primero hasta dónde llega este tramo; después, cada tabla por separado.
        let head = self.0.query("SELECT rev FROM counter", &[], |r| r.int(0))?[0];
        let last = self.0.query(
            "SELECT rev FROM (SELECT rev FROM notes WHERE rev > ?1 UNION ALL SELECT rev FROM sources WHERE rev > ?1 UNION ALL SELECT rev FROM drafts WHERE rev > ?1 UNION ALL SELECT rev FROM tombstones WHERE rev > ?1)
             ORDER BY rev LIMIT 1 OFFSET ?2",
            args![since, limit as i64 - 1], |r| r.int(0))?;
        let (to, more) = last.first().map_or((head, false), |&r| (r, r < head));
        let range = args![since, to];
        let mut sources = self.0.query("SELECT uid,rev,kind,title,author,extent,cover,updated FROM sources WHERE rev > ? AND rev <= ? ORDER BY rev", range, |r| SourceChange {
            uid: r.text(0), rev: r.int(1), deleted: false, kind: kind(r.int(2)), title: r.text(3), author: r.text(4), extent: r.id(5), cover: r.text(6), updated: r.int(7),
        })?;
        let uid = |r: &Row, i: usize| Some(r.text(i)).filter(|s| !s.is_empty());
        let mut notes = self.0.query(
            "SELECT n.uid,n.rev,n.address,n.title,n.body,n.quote,s.uid,n.locator,p.uid,n.created,n.updated FROM notes n
             LEFT JOIN sources s ON s.id = n.source_id LEFT JOIN notes p ON p.id = n.parent_id WHERE n.rev > ? AND n.rev <= ? ORDER BY n.rev",
            range, |r| NoteChange {
                uid: r.text(0), rev: r.int(1), deleted: false, address: r.text(2), title: r.text(3), body: r.text(4), quote: r.text(5),
                source: uid(r, 6), locator: r.opt(7), parent: uid(r, 8), created: r.int(9), updated: r.int(10),
            })?;
        let mut drafts = self.0.query(&format!("SELECT {DRAFT} FROM drafts WHERE rev > ? AND rev <= ? ORDER BY rev"), range, draft)?;
        for (uid, rev, what) in self.0.query("SELECT uid, rev, what FROM tombstones WHERE rev > ? AND rev <= ?", range, |r| (r.text(0), r.int(1), r.int(2)))? {
            if what == 1 { notes.push(NoteChange { uid, rev, deleted: true, ..Default::default() }); }
            else if what == 2 { drafts.push(DraftChange { uid, rev, deleted: true, ..Default::default() }); }
            else { sources.push(SourceChange { uid, rev, deleted: true, kind: SourceKind::Document, title: String::new(), author: String::new(), extent: 0, cover: String::new(), updated: 0 }); }
        }
        Ok(Changes { drafts, sources, notes, cursor: to, more })
    }
    fn links(&self) -> Result<Vec<(Id, Id)>> { self.0.query("SELECT src, dst FROM links", &[], |r| (r.id(0), r.id(1))) }
    fn add_link(&mut self, a: Id, b: Id) -> Result<()> { self.0.run("INSERT OR IGNORE INTO links VALUES(?,?)", args![a, b]) }

    fn positions(&self) -> Result<Vec<(Id, Point)>> {
        self.0.query("SELECT note_id, x, y FROM positions", &[], |r| (r.id(0), [r.real(1), r.real(2)]))
    }
    fn save_positions(&mut self, p: &[(Id, Point)]) -> Result<()> {
        self.0.transaction(|| {
            let mut st = self.0.prepare("INSERT OR REPLACE INTO positions VALUES(?,?,?)")?;
            for (id, [x, y]) in p { st.run(args![*id, *x, *y])?; }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zettel_core::{NoteDraft, SourceDraft, Zettel};

    fn draft(title: &str, body: &str) -> NoteDraft { NoteDraft { title: title.into(), body: body.into(), ..Default::default() } }
    fn names(v: &[NoteRef]) -> Vec<&str> { v.iter().map(|r| r.title.as_str()).collect() }

    #[test]
    fn the_life_of_a_note() {
        let mut z = Zettel::open(SqliteRepo::open(":memory:").unwrap()).unwrap();
        let a = z.create(draft("Memoria", "")).unwrap();
        // Enlaza a una ficha que todavía no existe…
        let b = z.create(draft("Olvido", "Lo contrario de [[memoria]]; ver [[Índice]]")).unwrap();
        assert_eq!(names(&z.view(b).unwrap().links), ["Memoria"]);
        // …y se conecta sola en cuanto aparece.
        let c = z.create(draft("Índice", "")).unwrap();
        assert_eq!(names(&z.view(c).unwrap().backlinks), ["Olvido"]);

        // Renombrar corrige el texto de quien enlaza.
        z.update(a, draft("Recuerdo", "")).unwrap();
        let v = z.view(b).unwrap();
        assert!(v.note.body.contains("[[Recuerdo]]"));
        assert_eq!(names(&v.links), ["Recuerdo", "Índice"]);

        // Títulos únicos sin distinguir tildes ni mayúsculas.
        assert!(matches!(z.create(draft("  INDICE ", "")), Err(Error::Invalid(_))));

        // Continuación: dirección propia y enlace a la madre, que sobrevive a una edición.
        let d = z.create(NoteDraft { parent: Some(b), ..draft("Curva del olvido", "") }).unwrap();
        assert_eq!(z.view(d).unwrap().note.address, "2a");
        z.update(d, draft("Curva del olvido", "texto nuevo")).unwrap();
        assert_eq!(names(&z.view(d).unwrap().links), ["Olvido"]);
        assert_eq!(z.path(a, d).unwrap().unwrap().len(), 3);

        // Búsqueda sin tildes, por prefijo, por dirección y con símbolos raros.
        assert_eq!(z.search("indi", 5).unwrap()[0].id, b.max(c));
        assert_eq!(z.search("2a", 5).unwrap()[0].id, d);
        assert!(z.search("\"* OR (", 5).is_ok());
        assert_eq!(z.search("indice inexistente", 5).unwrap().len(), 2);

        z.remove(c).unwrap();
        assert!(matches!(z.view(c), Err(Error::NotFound)));
        assert_eq!(names(&z.view(b).unwrap().links), ["Recuerdo"]);
        // Al volver a crearla, el enlace del texto revive.
        let c2 = z.create(draft("Índice", "")).unwrap();
        assert_eq!(names(&z.view(c2).unwrap().backlinks), ["Olvido"]);
        assert_eq!(&z.map().unwrap()[..4], b"ZGR1");
    }

    #[test]
    fn pages_by_source_and_kind() {
        let mut z = Zettel::open(SqliteRepo::open(":memory:").unwrap()).unwrap();
        let src = |k| SourceDraft { kind: k, title: "x".into(), author: "".into(), extent: 0 };
        let (book, pod) = (z.add_source(src(SourceKind::Book)).unwrap(), z.add_source(src(SourceKind::Podcast)).unwrap());
        for i in 0..6 { z.create(NoteDraft { source: Some(if i % 2 == 0 { book } else { pod }), ..draft(&format!("n{i}"), "") }).unwrap(); }
        let get = |source, kind, offset| z.recent(Page { source, kind, offset, limit: 2 }).unwrap().iter().map(|n| n.title.clone()).collect::<Vec<_>>();
        assert_eq!(get(None, None, 1), ["n4", "n3"]);
        assert_eq!(get(Some(book), None, 0), ["n4", "n2"]);
        assert_eq!(get(None, Some(SourceKind::Podcast), 2), ["n1"]);
    }

    /// Un dispositivo de mentira: recuerda qué versión vio de cada ficha.
    fn pull_all(z: &Zettel<SqliteRepo>, since: i64) -> (Vec<NoteChange>, i64) {
        let (mut out, mut at) = (vec![], since);
        loop {
            let c = z.pull(at, 2).unwrap(); // tramos cortos a propósito
            out.extend(c.notes);
            at = c.cursor;
            if !c.more { return (out, at); }
        }
    }
    fn change(uid: &str, title: &str, body: &str) -> NoteChange {
        NoteChange { uid: uid.into(), address: "1".into(), title: title.into(), body: body.into(), updated: 10, ..Default::default() }
    }

    #[test]
    fn two_devices_converge() {
        let mut z = Zettel::open(SqliteRepo::open(":memory:").unwrap()).unwrap();
        // El móvil y el PC crean sin conexión: mismo número y mismo título.
        z.push(vec![], vec![NoteChange { parent: Some("madre".into()), address: "1a".into(), ..change("hija", "Hija", "") }, change("madre", "Idea", "")]).unwrap();
        z.push(vec![], vec![change("otra", "idea", "")]).unwrap();
        let (all, at) = pull_all(&z, 0);
        let get = |v: &[NoteChange], u: &str| v.iter().rev().find(|n| n.uid == u).unwrap().clone();
        assert_eq!(get(&all, "hija").parent.as_deref(), Some("madre"));
        assert_eq!((get(&all, "otra").title.as_str(), get(&all, "otra").address.as_str()), ("idea (2)", "2"));

        // Subir lo mismo otra vez no cambia nada.
        z.push(vec![], vec![change("madre", "Idea", "")]).unwrap();
        assert!(pull_all(&z, at).0.is_empty());

        // Los dos editan la misma versión: gana la última y la otra se conserva.
        let base = get(&all, "madre");
        z.push(vec![], vec![NoteChange { body: "desde el PC".into(), updated: 20, ..base.clone() }]).unwrap();
        z.push(vec![], vec![NoteChange { body: "desde el móvil".into(), updated: 30, ..base.clone() }]).unwrap();
        let (new, at) = pull_all(&z, at);
        assert_eq!(get(&new, "madre").body, "desde el móvil");
        assert!(new.iter().any(|n| n.title == "Idea (otra versión)" && n.body == "desde el PC"));

        // Borrar una versión vieja no borra lo que otro ha editado después…
        z.push(vec![], vec![NoteChange { deleted: true, ..base }]).unwrap();
        assert!(z.by_uid("madre").is_some());
        // …y borrar la actual sí, y se propaga.
        z.push(vec![], vec![NoteChange { deleted: true, ..get(&new, "madre") }]).unwrap();
        let (gone, _) = pull_all(&z, at);
        assert!(gone.iter().any(|n| n.uid == "madre" && n.deleted));
        assert!(z.by_uid("madre").is_none());
    }

    #[test]
    fn drafts_sync_and_never_lose_text() {
        let mut z = Zettel::open(SqliteRepo::open(":memory:").unwrap()).unwrap();
        let d = |text: &str, rev, updated| DraftChange { uid: "d".into(), rev, text: text.into(), source: Some("s".into()), locator: Some(42), image: "foto".into(), updated, ..Default::default() };
        z.push_drafts(vec![d("uno", 0, 10)]).unwrap();
        assert_eq!(z.repo().missing_blobs().unwrap(), ["foto"]);
        z.repo_mut().save_blob("foto", b"jpg").unwrap();
        assert!(z.repo().missing_blobs().unwrap().is_empty());
        let c = z.pull(0, 50).unwrap();
        assert_eq!((c.drafts.len(), c.drafts[0].locator, c.drafts[0].source.as_deref()), (1, Some(42), Some("s")));
        let rev = c.drafts[0].rev;
        z.push_drafts(vec![d("uno", rev, 10)]).unwrap(); // el eco no cuenta como cambio
        assert_eq!(z.pull(c.cursor, 50).unwrap().drafts.len(), 0);

        // Dos dispositivos lo editan a la vez: quedan los dos textos.
        z.push_drafts(vec![d("desde el PC", rev, 20)]).unwrap();
        z.push_drafts(vec![d("desde el móvil", rev, 30)]).unwrap();
        let mut texts: Vec<_> = z.pull(c.cursor, 50).unwrap().drafts.into_iter().map(|d| d.text).collect();
        texts.sort();
        assert_eq!(texts, ["desde el PC", "desde el móvil"]);

        let now = z.repo().draft("d").unwrap().unwrap();
        z.push_drafts(vec![DraftChange { deleted: true, rev, ..now.clone() }]).unwrap(); // borrar una versión vieja no borra
        assert!(z.repo().draft("d").unwrap().is_some());
        z.push_drafts(vec![DraftChange { deleted: true, ..now }]).unwrap();
        assert!(z.pull(0, 50).unwrap().drafts.iter().any(|d| d.uid == "d" && d.deleted));
    }

    #[test]
    fn sources_sync_and_leave_their_notes() {
        let mut z = Zettel::open(SqliteRepo::open(":memory:").unwrap()).unwrap();
        let s = SourceChange { uid: "s".into(), rev: 0, deleted: false, kind: SourceKind::Book, title: "Walden".into(), author: "".into(), extent: 9, cover: "c0".into(), updated: 1 };
        z.push(vec![s.clone()], vec![NoteChange { source: Some("s".into()), ..change("n", "N", "") }]).unwrap();
        assert_eq!(z.repo().missing_blobs().unwrap(), ["c0"]);
        z.repo_mut().save_blob("c0", b"jpg").unwrap();
        assert!(z.repo().missing_blobs().unwrap().is_empty());
        let c = z.pull(0, 50).unwrap();
        assert_eq!(c.notes[0].source.as_deref(), Some("s"));
        z.push(vec![SourceChange { deleted: true, ..c.sources[0].clone() }], vec![]).unwrap();
        assert!(z.sources().unwrap().is_empty());
        assert_eq!(z.pull(0, 50).unwrap().notes[0].source, None);
    }

    #[test]
    fn only_new_text_is_embedded() {
        let mut z = Zettel::open(SqliteRepo::open(":memory:").unwrap()).unwrap();
        let a = z.create(draft("A", "")).unwrap();
        let todo = |z: &Zettel<SqliteRepo>, m| z.repo().unembedded(m, 9).unwrap().len();
        let rev = z.repo().note(a).unwrap().rev;
        z.repo_mut().save_embeddings("m1", &[(a, rev, vec![1, -2]), (999, 1, vec![0, 0])]).unwrap();
        assert_eq!((todo(&z, "m1"), todo(&z, "m2")), (0, 1));
        assert_eq!(z.repo().embeddings("m1").unwrap(), [(a, vec![1, -2])]);
        z.update(a, draft("A", "cambia")).unwrap();
        assert_eq!(todo(&z, "m1"), 1);
    }

    #[test]
    fn reopening_gives_the_same_graph() {
        let path = std::env::temp_dir().join(format!("zettel-test-{}.db", std::process::id()));
        let p = path.to_str().unwrap();
        {
            let mut z = Zettel::open(SqliteRepo::open(p).unwrap()).unwrap();
            z.create(draft("A", "[[B]] [[C]]")).unwrap();
            z.create(draft("B", "[[A]]")).unwrap();
        }
        let mut z = Zettel::open(SqliteRepo::open(p).unwrap()).unwrap();
        assert_eq!((z.len(), z.link_count()), (2, 2));
        z.create(draft("C", "")).unwrap(); // el enlace pendiente también sobrevive
        assert_eq!(z.link_count(), 3);
        drop(z);
        for ext in ["", "-wal", "-shm"] { let _ = std::fs::remove_file(format!("{p}{ext}")); }
    }
}
