//! Conexión cifrada entre el servidor y sus dispositivos, con iroh.
//!
//! Cada lado tiene una clave y se identifica con ella: el cifrado (TLS 1.3 sobre QUIC)
//! va de extremo a extremo y no hacen falta dominio, certificados ni abrir puertos. Si
//! no hay camino directo se pasa por un repetidor, que solo ve paquetes cifrados.
//!
//! Dentro viajan las mismas peticiones que por HTTP, una por flujo. El servidor solo
//! atiende a los dispositivos vinculados, y para vincular uno hace falta un [`Code`]
//! de un solo uso.

mod client;
mod server;

pub use client::{complaint, Answer, Fault, Link};
pub use iroh;
pub use server::{listen, Doorman, Handler, Listener};

use data_encoding::{BASE32_NOPAD, HEXLOWER, HEXLOWER_PERMISSIVE};
use iroh::{address_lookup::{DnsAddressLookup, PkarrPublisher, PkarrResolver}, endpoint::{presets, Builder, QuicTransportConfig}, EndpointId, RelayMode, SecretKey};
use std::{io, path::Path, sync::Arc, time::Duration};

const WORK: &[u8] = b"zettel/1";
const PAIR: &[u8] = b"zettel-pair/1";
/// Con este código cierra el servidor a quien no está vinculado.
const STRANGER: u32 = 1;

/// Cómo se encuentran los equipos: repetidores y directorio. Las pruebas ponen los suyos.
pub type Net = Arc<dyn Fn(Builder) -> Builder + Send + Sync>;

/// Los servicios públicos de iroh. `publish`: anuncia en el directorio por qué repetidor se llega
/// a este equipo. Solo lo necesita el servidor, y no incluye su dirección IP.
pub fn public(publish: bool) -> Net {
    Arc::new(move |b| {
        let b = b.preset(presets::Minimal).relay_mode(RelayMode::Default).address_lookup(PkarrResolver::n0_dns()).address_lookup(DnsAddressLookup::n0_dns());
        if publish { b.address_lookup(PkarrPublisher::n0_dns()) } else { b }
    })
}

/// Lo que se copia de un lado a otro para vincular: quién es el servidor y un secreto de un solo uso.
#[derive(Clone, Debug, PartialEq)]
pub struct Code { pub server: EndpointId, pub secret: String }

impl Code {
    /// Un código nuevo para este servidor. El secreto son 128 bits al azar.
    pub fn new(server: EndpointId) -> Self { Self { server, secret: HEXLOWER.encode(&SecretKey::generate().to_bytes()[..16]) } }

    pub fn parse(s: &str) -> Option<Self> {
        let clean: String = s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_uppercase();
        let raw = BASE32_NOPAD.decode(clean.as_bytes()).ok().filter(|r| r.len() == 50)?;
        if raw[48..] != check(&raw[..48]) { return None; }
        Some(Self { server: EndpointId::from_bytes(raw[..32].try_into().ok()?).ok()?, secret: HEXLOWER.encode(&raw[32..48]) })
    }
}

impl std::fmt::Display for Code {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut raw = self.server.as_bytes().to_vec();
        raw.extend(HEXLOWER_PERMISSIVE.decode(self.secret.as_bytes()).map_err(|_| std::fmt::Error)?);
        raw.extend(check(&raw));
        f.write_str(&BASE32_NOPAD.encode(&raw))
    }
}

/// Dos letras de control: un código a medias se nota al pegarlo, sin salir a la red.
fn check(b: &[u8]) -> [u8; 2] {
    let h = b.iter().fold(0x811c_9dc5u32, |h, &x| (h ^ x as u32).wrapping_mul(0x0100_0193));
    ((h ^ (h >> 16)) as u16).to_be_bytes()
}

/// La clave de este equipo. Se crea la primera vez y solo la puede leer quien ejecuta el programa.
pub fn key(path: &Path) -> io::Result<SecretKey> {
    match std::fs::read_to_string(path) {
        Ok(t) => t.trim().parse().map_err(|_| io::Error::new(io::ErrorKind::InvalidData, format!("{} no contiene una clave", path.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let k = SecretKey::generate();
            write_private(path, &HEXLOWER.encode(&k.to_bytes()))?;
            Ok(k)
        }
        Err(e) => Err(e),
    }
}

/// Guarda de una vez, sin que otros usuarios del equipo lo puedan leer.
fn write_private(path: &Path, text: &str) -> io::Result<()> {
    if let Some(d) = path.parent() { std::fs::create_dir_all(d)?; }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".nuevo");
    let _ = std::fs::remove_file(&tmp);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    io::Write::write_all(&mut o.open(&tmp)?, text.as_bytes())?;
    std::fs::rename(tmp, path)
}

/// Una conexión muerta se nota en 15 segundos, tres latidos sin respuesta.
fn transport() -> QuicTransportConfig {
    QuicTransportConfig::builder().max_idle_timeout(Some(Duration::from_secs(15).try_into().unwrap())).build()
}

fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("iroh").enable_all().build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_survive_the_trip() {
        let c = Code::new(SecretKey::generate().public());
        let text = c.to_string();
        assert_eq!(text.len(), 80);
        assert_eq!(Code::parse(&text), Some(c.clone()));
        assert_eq!(Code::parse(&format!("  {}\n{}", &text[..40].to_lowercase(), &text[40..])), Some(c), "da igual cómo se pegue");
        assert_eq!(Code::parse(&text[..79]), None);
        let last = if text.ends_with('A') { 'B' } else { 'A' };
        assert_eq!(Code::parse(&format!("{last}{}", &text[1..])).filter(|_| !text.starts_with(last)), None);
        assert_eq!(Code::parse("http://192.168.1.20:8787"), None);
    }

    #[test]
    fn the_key_is_kept_and_private() {
        let dir = std::env::temp_dir().join(format!("zettel-clave-{}", std::process::id()));
        let file = dir.join("x.clave");
        let k = key(&file).unwrap();
        assert_eq!(key(&file).unwrap().to_bytes(), k.to_bytes());
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&file).unwrap().permissions()) & 0o777, 0o600);
        std::fs::write(&file, "otra cosa").unwrap();
        assert!(key(&file).is_err(), "una clave dañada no se cambia por otra sin avisar");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
