//! La interfaz guarda las fichas en el propio móvil y se sincroniza sola. Aquí se abre la
//! ventana y se lleva, cifrado, lo que va al servidor vinculado (apps/web/src/link.js).

use data_encoding::BASE64;
use std::{collections::HashSet, io::Read, sync::{Arc, Mutex}};
use tauri::{async_runtime::spawn_blocking, ipc::Channel, Manager, State};
use zettel_link::{public, Link};

#[derive(Clone)]
struct App { link: Arc<Link>, open: Arc<Mutex<HashSet<u32>>> }

/// La respuesta, a trozos: primero el estado y luego el cuerpo.
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum Part { Head { status: u16, kind: String }, Data(String), End, Cut }

type Res<T> = Result<T, String>;

/// Lo del vínculo bloquea: va fuera del hilo de la interfaz.
async fn away<T: Send + 'static>(app: State<'_, App>, f: impl FnOnce(App) -> Res<T> + Send + 'static) -> Res<T> {
    let app = app.inner().clone();
    spawn_blocking(move || f(app)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn link_state(app: State<'_, App>) -> Res<String> { away(app, |a| Ok(a.link.state().to_string())).await }

#[tauri::command]
async fn link_pair(app: State<'_, App>, code: String, name: String) -> Res<String> {
    away(app, move |a| { a.link.pair(&code, &name).map_err(|e| e.to_string())?; Ok(a.link.state().to_string()) }).await
}

#[tauri::command]
async fn link_forget(app: State<'_, App>) -> Res<()> { away(app, |a| a.link.forget().map_err(|e| e.to_string())).await }

/// `body` viene en base64: el puente de Android no admite binario.
#[tauri::command]
async fn link_send(app: State<'_, App>, id: u32, method: String, path: String, kind: String, body: String, on: Channel<Part>) -> Res<()> {
    away(app, move |a| {
        let body = BASE64.decode(body.as_bytes()).map_err(|e| e.to_string())?;
        a.open.lock().unwrap().insert(id);
        let say = |p| on.send(p).is_ok();
        let live = || a.open.lock().unwrap().contains(&id);
        match a.link.call(&method, &format!("/api/{path}"), &kind, &body) {
            Err(e) => { say(Part::Head { status: e.status(), kind: "application/json".into() }); say(Part::Data(BASE64.encode(zettel_link::complaint(&e).as_bytes()))); say(Part::End); }
            Ok(mut r) => {
                say(Part::Head { status: r.status, kind: r.kind });
                let mut buf = vec![0; 48 * 1024];
                while live() {
                    match r.body.read(&mut buf) {
                        Ok(0) => { say(Part::End); break; }
                        Ok(n) => if !say(Part::Data(BASE64.encode(&buf[..n]))) { break },
                        Err(_) => { say(Part::Cut); break; }
                    }
                }
            }
        }
        a.open.lock().unwrap().remove(&id);
        Ok(())
    }).await
}

/// Ya no hace falta el resto de la respuesta.
#[tauri::command]
fn link_stop(app: State<'_, App>, id: u32) { app.open.lock().unwrap().remove(&id); }

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let link = Link::open(app.path().app_data_dir()?.join("vinculo.json"), public(false))?;
            app.manage(App { link: Arc::new(link), open: Default::default() });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![link_state, link_pair, link_forget, link_send, link_stop])
        .run(tauri::generate_context!())
        .expect("no se pudo abrir Zettel Note");
}
