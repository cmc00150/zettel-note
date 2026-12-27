/// La interfaz guarda las fichas en el propio móvil y se sincroniza sola; aquí solo se abre la ventana.
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .run(tauri::generate_context!())
        .expect("no se pudo abrir Zettel Note");
}
