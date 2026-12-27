//! Envoltorio mínimo y seguro sobre la API C de SQLite.
//! Es lo único del proyecto con `unsafe`; se puede cambiar por `rusqlite` sin tocar nada más que `repo.rs`.

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::marker::PhantomData;
use std::ptr::{null, null_mut};
use zettel_core::{Error, Result};

extern "C" {
    fn sqlite3_open_v2(f: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_close_v2(db: *mut c_void) -> c_int;
    fn sqlite3_errmsg(db: *mut c_void) -> *const c_char;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_exec(db: *mut c_void, sql: *const c_char, cb: *const c_void, arg: *mut c_void, err: *mut *mut c_char) -> c_int;
    fn sqlite3_prepare_v2(db: *mut c_void, sql: *const c_char, n: c_int, st: *mut *mut c_void, tail: *mut *const c_char) -> c_int;
    fn sqlite3_step(st: *mut c_void) -> c_int;
    fn sqlite3_reset(st: *mut c_void) -> c_int;
    fn sqlite3_finalize(st: *mut c_void) -> c_int;
    fn sqlite3_bind_int64(st: *mut c_void, i: c_int, v: i64) -> c_int;
    fn sqlite3_bind_double(st: *mut c_void, i: c_int, v: f64) -> c_int;
    fn sqlite3_bind_null(st: *mut c_void, i: c_int) -> c_int;
    fn sqlite3_bind_text(st: *mut c_void, i: c_int, v: *const c_char, n: c_int, free: isize) -> c_int;
    fn sqlite3_bind_blob(st: *mut c_void, i: c_int, v: *const c_void, n: c_int, free: isize) -> c_int;
    fn sqlite3_column_blob(st: *mut c_void, i: c_int) -> *const u8;
    fn sqlite3_column_type(st: *mut c_void, i: c_int) -> c_int;
    fn sqlite3_column_int64(st: *mut c_void, i: c_int) -> i64;
    fn sqlite3_column_double(st: *mut c_void, i: c_int) -> f64;
    fn sqlite3_column_text(st: *mut c_void, i: c_int) -> *const u8;
    fn sqlite3_column_bytes(st: *mut c_void, i: c_int) -> c_int;
    fn sqlite3_last_insert_rowid(db: *mut c_void) -> i64;
}

const OK: c_int = 0;
const ROW: c_int = 100;
const DONE: c_int = 101;
/// SQLite copia el texto antes de volver (`SQLITE_TRANSIENT`).
const COPY: isize = -1;

pub struct Db(*mut c_void);
// SAFETY: se abre en modo serializado (FULLMUTEX): SQLite protege la conexión.
unsafe impl Send for Db {}

pub enum Value<'a> { Null, Int(i64), Real(f64), Text(&'a str), Blob(&'a [u8]) }
impl From<u32> for Value<'_> { fn from(v: u32) -> Self { Value::Int(v.into()) } }
impl From<i64> for Value<'_> { fn from(v: i64) -> Self { Value::Int(v) } }
impl From<f32> for Value<'_> { fn from(v: f32) -> Self { Value::Real(v.into()) } }
impl From<Option<u32>> for Value<'_> { fn from(v: Option<u32>) -> Self { v.map_or(Value::Null, Value::from) } }
impl<'a> From<&'a [u8]> for Value<'a> { fn from(v: &'a [u8]) -> Self { Value::Blob(v) } }
impl<'a> From<&'a str> for Value<'a> { fn from(v: &'a str) -> Self { Value::Text(v) } }
impl<'a> From<&'a String> for Value<'a> { fn from(v: &'a String) -> Self { Value::Text(v) } }

#[macro_export]
macro_rules! args { ($($v:expr),* $(,)?) => { &[$($crate::sqlite::Value::from($v)),*] } }

impl Db {
    pub fn open(path: &str) -> Result<Self> {
        let path = CString::new(path).map_err(|_| Error::Invalid("Ruta no válida".into()))?;
        let mut p = null_mut();
        const READWRITE_CREATE_FULLMUTEX: c_int = 0x2 | 0x4 | 0x10000;
        // SAFETY: `path` vive durante la llamada; `p` se cierra en Drop incluso si falla.
        let rc = unsafe { sqlite3_open_v2(path.as_ptr(), &mut p, READWRITE_CREATE_FULLMUTEX, null()) };
        let db = Db(p);
        db.check(rc)?;
        unsafe { sqlite3_busy_timeout(db.0, 5000) };
        Ok(db)
    }

    fn check(&self, rc: c_int) -> Result<()> {
        if matches!(rc, OK | ROW | DONE) { return Ok(()); }
        if self.0.is_null() { return Err(Error::Storage("SQLite sin memoria".into())); }
        // SAFETY: errmsg devuelve una cadena válida hasta la siguiente llamada; se copia aquí.
        let m = unsafe { CStr::from_ptr(sqlite3_errmsg(self.0)) }.to_string_lossy().into_owned();
        Err(Error::Storage(format!("SQLite ({rc}): {m}")))
    }

    /// Varias sentencias sin parámetros. Solo para SQL escrito en el código.
    pub fn batch(&self, sql: &str) -> Result<()> {
        let sql = CString::new(sql).unwrap();
        self.check(unsafe { sqlite3_exec(self.0, sql.as_ptr(), null(), null_mut(), null_mut()) })
    }

    pub fn prepare(&self, sql: &str) -> Result<Stmt<'_>> {
        let mut st = null_mut();
        let rc = unsafe { sqlite3_prepare_v2(self.0, sql.as_ptr().cast(), sql.len() as c_int, &mut st, null_mut()) };
        self.check(rc)?;
        Ok(Stmt { st, db: self })
    }

    pub fn run(&self, sql: &str, args: &[Value]) -> Result<()> { self.prepare(sql)?.run(args) }

    pub fn query<T>(&self, sql: &str, args: &[Value], f: impl FnMut(&Row) -> T) -> Result<Vec<T>> {
        self.prepare(sql)?.query(args, f)
    }

    pub fn last_id(&self) -> i64 { unsafe { sqlite3_last_insert_rowid(self.0) } }

    /// Todo o nada.
    pub fn transaction<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        self.batch("BEGIN IMMEDIATE")?;
        let r = f().and_then(|v| self.batch("COMMIT").map(|_| v));
        if r.is_err() { let _ = self.batch("ROLLBACK"); }
        r
    }
}
impl Drop for Db { fn drop(&mut self) { unsafe { sqlite3_close_v2(self.0) }; } }

pub struct Stmt<'d> { st: *mut c_void, db: &'d Db }

impl Stmt<'_> {
    fn bind(&mut self, args: &[Value]) -> Result<()> {
        unsafe { sqlite3_reset(self.st) };
        for (i, a) in args.iter().enumerate() {
            let i = i as c_int + 1;
            // SAFETY: el índice fuera de rango lo detecta SQLite; el texto se copia (COPY).
            self.db.check(unsafe {
                match a {
                    Value::Null => sqlite3_bind_null(self.st, i),
                    Value::Int(v) => sqlite3_bind_int64(self.st, i, *v),
                    Value::Real(v) => sqlite3_bind_double(self.st, i, *v),
                    Value::Text(s) => sqlite3_bind_text(self.st, i, s.as_ptr().cast(), s.len() as c_int, COPY),
                    Value::Blob(b) => sqlite3_bind_blob(self.st, i, b.as_ptr().cast(), b.len() as c_int, COPY),
                }
            })?;
        }
        Ok(())
    }

    pub fn run(&mut self, args: &[Value]) -> Result<()> { self.query(args, |_| ()).map(|_| ()) }

    pub fn query<T>(&mut self, args: &[Value], mut f: impl FnMut(&Row) -> T) -> Result<Vec<T>> {
        self.bind(args)?;
        let mut out = Vec::new();
        loop {
            let rc = unsafe { sqlite3_step(self.st) };
            self.db.check(rc)?;
            if rc != ROW { break; }
            out.push(f(&Row { st: self.st, _life: PhantomData }));
        }
        unsafe { sqlite3_reset(self.st) };
        Ok(out)
    }
}
impl Drop for Stmt<'_> { fn drop(&mut self) { unsafe { sqlite3_finalize(self.st) }; } }

pub struct Row<'s> { st: *mut c_void, _life: PhantomData<&'s ()> }

impl Row<'_> {
    pub fn int(&self, i: usize) -> i64 { unsafe { sqlite3_column_int64(self.st, i as c_int) } }
    pub fn id(&self, i: usize) -> u32 { self.int(i) as u32 }
    pub fn real(&self, i: usize) -> f32 { unsafe { sqlite3_column_double(self.st, i as c_int) as f32 } }
    pub fn opt(&self, i: usize) -> Option<u32> {
        const NULL: c_int = 5;
        (unsafe { sqlite3_column_type(self.st, i as c_int) } != NULL).then(|| self.id(i))
    }
    pub fn blob(&self, i: usize) -> Vec<u8> {
        // SAFETY: igual que en `text`; column_bytes va después de column_blob.
        unsafe {
            let p = sqlite3_column_blob(self.st, i as c_int);
            if p.is_null() { return vec![]; }
            std::slice::from_raw_parts(p, sqlite3_column_bytes(self.st, i as c_int) as usize).to_vec()
        }
    }
    pub fn text(&self, i: usize) -> String {
        // SAFETY: el puntero vale hasta el siguiente step; se copia antes de volver.
        unsafe {
            let p = sqlite3_column_text(self.st, i as c_int);
            if p.is_null() { return String::new(); }
            let n = sqlite3_column_bytes(self.st, i as c_int) as usize;
            String::from_utf8_lossy(std::slice::from_raw_parts(p, n)).into_owned()
        }
    }
}
