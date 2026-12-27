//! El lado del servidor: a quién se abre y qué se le contesta.

use crate::{runtime, transport, Net, PAIR, STRANGER, WORK};
use iroh::{endpoint::{presets, Connection, Endpoint, Incoming}, EndpointId, SecretKey};
use std::{io::{self, BufReader}, sync::Arc, time::Duration};
use tokio::{runtime::{Handle, Runtime}, sync::Semaphore, time::timeout};
use tokio_util::io::SyncIoBridge;
use zettel_common::http::{exchange, Request, Response};

/// Quién decide a qué dispositivos se atiende. Se le pregunta en cada petición:
/// al quitar uno, deja de entrar en el acto.
pub trait Doorman: Send + Sync + 'static {
    fn knows(&self, device: &str) -> bool;
    /// Gasta el secreto de un código y apunta el dispositivo. Falso si no vale.
    fn admit(&self, device: &str, secret: &str, name: &str) -> bool;
}

/// Atiende una petición de un dispositivo vinculado. El primer dato es cuál.
pub type Handler = Arc<dyn Fn(&str, &Request) -> Response + Send + Sync>;

/// Mientras exista, el servidor escucha.
pub struct Listener { pub id: EndpointId, endpoint: Endpoint, rt: Option<Runtime> }

impl Listener {
    pub fn endpoint(&self) -> &Endpoint { &self.endpoint }

    /// Espera a que se pida parar (Ctrl+C, `docker stop`). Al soltarlo después se despide de
    /// los dispositivos, que así vuelven a conectar en cuanto pueden.
    pub fn wait(&self) {
        let Some(rt) = &self.rt else { return };
        rt.block_on(async {
            #[cfg(unix)]
            if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
                return;
            }
            let _ = tokio::signal::ctrl_c().await;
        });
    }
}
impl Drop for Listener {
    fn drop(&mut self) {
        let Some(rt) = self.rt.take() else { return };
        rt.block_on(async { let _ = timeout(Duration::from_secs(2), self.endpoint.close()).await; });
        rt.shutdown_background();
    }
}

/// `port`: puerto UDP fijo, para que los dispositivos vuelvan a encontrarlo en la red de casa
/// aunque no haya internet. Si está ocupado se usa otro cualquiera.
pub fn listen(key: SecretKey, port: u16, net: Net, doorman: Arc<dyn Doorman>, handler: Handler) -> io::Result<Listener> {
    let rt = runtime()?;
    let endpoint = rt.block_on(async {
        match open(&key, port, &net).await {
            Err(e) if port != 0 => { eprintln!("el puerto UDP {port} no está libre ({e}): uso otro"); open(&key, 0, &net).await }
            r => r,
        }
    })?;
    let (ep, strangers) = (endpoint.clone(), Arc::new(Semaphore::new(16)));
    rt.spawn(async move {
        while let Some(incoming) = ep.accept().await {
            tokio::spawn(welcome(incoming, doorman.clone(), handler.clone(), strangers.clone()));
        }
    });
    Ok(Listener { id: endpoint.id(), endpoint, rt: Some(rt) })
}

async fn open(key: &SecretKey, port: u16, net: &Net) -> io::Result<Endpoint> {
    let b = net(Endpoint::builder(presets::Minimal)).secret_key(key.clone()).transport_config(transport()).alpns(vec![WORK.to_vec(), PAIR.to_vec()]);
    let b = b.bind_addr(("0.0.0.0", port)).map_err(io::Error::other)?;
    b.bind().await.map_err(io::Error::other)
}

async fn welcome(incoming: Incoming, doorman: Arc<dyn Doorman>, handler: Handler, strangers: Arc<Semaphore>) {
    let Ok(Ok(conn)) = timeout(Duration::from_secs(20), incoming).await else { return };
    // La identidad ya está probada: sin la clave privada no se llega hasta aquí.
    let device = conn.remote_id().to_string();
    if conn.alpn() == PAIR {
        let Ok(_turn) = strangers.try_acquire() else { return conn.close(STRANGER.into(), b"") };
        let _ = timeout(Duration::from_secs(20), pair(&conn, device, doorman)).await;
        return conn.close(0u32.into(), b"");
    }
    while let Ok((send, recv)) = conn.accept_bi().await {
        let (conn, device, doorman, handler, rt) = (conn.clone(), device.clone(), doorman.clone(), handler.clone(), Handle::current());
        // SQLite y los modelos bloquean: cada petición va en su hilo, como por HTTP.
        tokio::task::spawn_blocking(move || {
            if !doorman.knows(&device) { return conn.close(STRANGER.into(), b""); }
            let mut out = SyncIoBridge::new_with_handle(send, rt.clone());
            let mut input = BufReader::new(SyncIoBridge::new_with_handle(recv, rt));
            // Si falla, es que quien preguntaba se ha ido.
            let _ = exchange(&mut input, &mut out, &|r| handler(&device, r)).and_then(|_| out.shutdown());
        });
    }
}

async fn pair(conn: &Connection, device: String, doorman: Arc<dyn Doorman>) -> Option<()> {
    let (mut send, mut recv) = conn.accept_bi().await.ok()?;
    let text = String::from_utf8(recv.read_to_end(1024).await.ok()?).ok()?;
    let good = tokio::task::spawn_blocking(move || {
        let (secret, name) = text.split_once('\n').unwrap_or((&text, ""));
        let name: String = name.chars().filter(|c| !c.is_control()).take(40).collect();
        doorman.admit(&device, secret, if name.trim().is_empty() { "Sin nombre" } else { name.trim() })
    }).await.ok()?;
    send.write_all(if good { b"1" } else { b"0" }).await.ok()?;
    send.finish().ok()?;
    conn.closed().await; // que le llegue la respuesta antes de cerrar
    Some(())
}
