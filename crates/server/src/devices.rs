//! Los dispositivos vinculados y los códigos para vincular otro. Usa su propia conexión
//! a la base: así `zettel-server pair` y `revoke` valen con el servidor en marcha.

use crate::{args, sqlite::{Db, Row}};
use std::{path::PathBuf, sync::{Mutex, MutexGuard}, time::{SystemTime, UNIX_EPOCH}};
use zettel_core::{Error, Result};
use zettel_link::{iroh::EndpointId, Code, Doorman};

pub const MINUTES: i64 = 10;

pub struct Devices { db: Mutex<Db>, pub server: EndpointId }

pub struct Device { pub id: String, pub name: String, pub created: i64, pub seen: i64 }

/// La clave del servidor va en su propio archivo: una copia de la base no sirve para hacerse pasar por él.
pub fn key_file(db: &str) -> PathBuf { format!("{db}.clave").into() }

fn now() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64) }
fn device(r: &Row) -> Device { Device { id: r.text(0), name: r.text(1), created: r.int(2), seen: r.int(3) } }

impl Devices {
    /// La base tiene que estar ya al día (`SqliteRepo::open`).
    pub fn open(db: &str, server: EndpointId) -> Result<Self> { Ok(Self { db: Mutex::new(Db::open(db)?), server }) }

    fn db(&self) -> MutexGuard<'_, Db> { self.db.lock().unwrap_or_else(|p| p.into_inner()) }

    pub fn list(&self) -> Result<Vec<Device>> { self.db().query("SELECT id, name, created, seen FROM devices ORDER BY created", &[], device) }

    pub fn code(&self) -> Result<Code> {
        let (code, db) = (Code::new(self.server), self.db());
        db.run("DELETE FROM codes WHERE expires < ?", args![now()])?;
        db.run("INSERT INTO codes VALUES(?, ?)", args![&code.secret, now() + MINUTES * 60_000])?;
        Ok(code)
    }

    pub fn remove(&self, id: &str) -> Result<()> {
        if self.db().query("DELETE FROM devices WHERE id = ? RETURNING 1", args![id], |_| ())?.is_empty() { Err(Error::NotFound) } else { Ok(()) }
    }

    /// Por nombre o por el principio de su identificador. Tiene que quedar claro cuál es.
    pub fn find(&self, who: &str) -> Result<Device> {
        let mut v: Vec<_> = self.list()?.into_iter().filter(|d| d.name.eq_ignore_ascii_case(who) || (who.len() >= 6 && d.id.starts_with(who))).collect();
        match v.len() {
            0 => Err(Error::Invalid(format!("no hay ningún dispositivo «{who}»"))),
            1 => Ok(v.remove(0)),
            _ => Err(Error::Invalid(format!("hay varios «{who}»: usa el principio de su identificador"))),
        }
    }
}

impl Doorman for Devices {
    fn knows(&self, id: &str) -> bool {
        let db = self.db();
        let Ok(seen) = db.query("SELECT seen FROM devices WHERE id = ?", args![id], |r| r.int(0)) else { return false };
        let Some(&seen) = seen.first() else { return false };
        if now() - seen > 60_000 { let _ = db.run("UPDATE devices SET seen = ? WHERE id = ?", args![now(), id]); }
        true
    }

    fn admit(&self, id: &str, secret: &str, name: &str) -> bool {
        let db = self.db();
        let done = db.transaction(|| {
            // Borrarlo y comprobarlo es un solo paso: dos a la vez no pueden usar el mismo.
            let good = !db.query("DELETE FROM codes WHERE secret = ? AND expires >= ? RETURNING 1", args![secret, now()], |_| ())?.is_empty();
            if good { db.run("INSERT OR REPLACE INTO devices VALUES(?, ?, ?, ?)", args![id, name, now(), now()])?; }
            Ok(good)
        });
        if let Ok(true) = done { println!("Vinculado: {name}"); }
        done.unwrap_or(false)
    }
}

/// El código como cuadrícula para la cámara: una cadena de unos y ceros por fila, con su margen.
pub fn qr(text: &str) -> Vec<String> {
    let Ok(q) = qrcode::QrCode::new(text) else { return vec![] };
    let (w, c) = (q.width(), q.to_colors());
    let side = w + 4;
    (0..side).map(|y| (0..side).map(|x| {
        let inside = (2..w + 2).contains(&x) && (2..w + 2).contains(&y);
        if inside && c[(y - 2) * w + x - 2] == qrcode::Color::Dark { '1' } else { '0' }
    }).collect()).collect()
}

/// Para la terminal: dos filas por línea. Claro sobre oscuro, que es como lo leen todas las cámaras.
pub fn drawn(rows: &[String]) -> String {
    rows.chunks(2).map(|p| {
        let line: String = p[0].bytes().enumerate().map(|(x, top)| match (top == b'0', p.get(1).is_none_or(|r| r.as_bytes()[x] == b'0')) {
            (true, true) => '█', (true, false) => '▀', (false, true) => '▄', _ => ' ',
        }).collect();
        format!("\x1b[97;40m{line}\x1b[0m\n")
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::SqliteRepo;

    #[test]
    fn a_code_works_once_and_expires() {
        let path = std::env::temp_dir().join(format!("zettel-dispositivos-{}.db", std::process::id()));
        let db = path.to_str().unwrap();
        SqliteRepo::open(db).unwrap();
        let d = Devices::open(db, zettel_link::iroh::SecretKey::generate().public()).unwrap();
        let code = d.code().unwrap();
        assert!(!d.admit("aaaaaaaa", "otra cosa", "Intruso"));
        assert!(d.admit("aaaaaaaa", &code.secret, "PC"));
        assert!(!d.admit("bbbbbbbb", &code.secret, "Móvil"));
        assert!(d.knows("aaaaaaaa") && !d.knows("bbbbbbbb"));

        let old = d.code().unwrap();
        d.db().run("UPDATE codes SET expires = ?", args![now() - 1]).unwrap();
        assert!(!d.admit("bbbbbbbb", &old.secret, "Móvil"));

        assert_eq!(d.find("pc").unwrap().id, "aaaaaaaa");
        assert_eq!(d.find("aaaaaa").unwrap().name, "PC");
        assert!(d.find("aaa").is_err());
        d.remove("aaaaaaaa").unwrap();
        assert!(!d.knows("aaaaaaaa") && matches!(d.remove("aaaaaaaa"), Err(Error::NotFound)));
        drop(d);
        for end in ["", "-wal", "-shm"] { let _ = std::fs::remove_file(format!("{db}{end}")); }
    }
}
