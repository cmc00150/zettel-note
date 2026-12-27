//! Texto de una foto con Tesseract, si está instalado en el servidor.

use std::{io::{Read, Write}, process::{Command, Stdio}, sync::OnceLock};
use zettel_core::{Error, Result};

/// Idiomas que se usan, de los instalados. Vacío si no hay Tesseract.
pub fn languages() -> &'static str {
    static LANGS: OnceLock<String> = OnceLock::new();
    LANGS.get_or_init(|| {
        let out = Command::new("tesseract").arg("--list-langs").output().map_or(vec![], |o| [o.stdout, o.stderr].concat());
        let list = String::from_utf8_lossy(&out).into_owned();
        ["spa", "eng"].into_iter().filter(|l| list.lines().any(|x| x.trim() == *l)).collect::<Vec<_>>().join("+")
    })
}

/// Devuelve el TSV de Tesseract: cada palabra con su caja y su confianza.
pub fn read(image: Vec<u8>) -> Result<String> {
    let known = image.starts_with(b"\x89PNG") || image.starts_with(b"\xff\xd8\xff");
    if !known { return Err(Error::Invalid("Manda la foto en PNG o JPEG".into())); }
    if languages().is_empty() { return Err(Error::Invalid("El servidor no tiene Tesseract".into())); }
    let fail = |e: std::io::Error| Error::Storage(format!("tesseract: {e}"));
    let mut child = Command::new("tesseract").args(["stdin", "stdout", "-l", languages(), "--psm", "3", "tsv"])
        .env("OMP_THREAD_LIMIT", "2").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(fail)?;
    let mut stdin = child.stdin.take().unwrap();
    let feed = std::thread::spawn(move || stdin.write_all(&image)); // en paralelo: si no, los dos podrían esperarse
    let mut out = String::new();
    child.stdout.take().unwrap().read_to_string(&mut out).map_err(fail)?;
    let _ = feed.join();
    if !child.wait().map_err(fail)?.success() { return Err(Error::Invalid("No se ha podido leer la foto".into())); }
    Ok(out)
}
