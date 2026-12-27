# Zettel Note

Un fichero de notas enlazadas para lo que lees, escuchas y ves: libros, artículos, podcasts, vídeos y documentos.

![Fichero, fuentes, borradores y mapa](.github/assets/pantallas.png)

- **Borradores por fuente.** Apuntas mientras lees y decides después qué merece una ficha.
- **Fichas que se enlazan.** Se recorren en un cajón o en un mapa de conexiones.
- **Citas desde una foto.** Pasas el dedo por lo que quieres citar y se lee solo eso.
- **Búsqueda por significado y preguntas a tu fichero.** Con modelos que se ejecutan en tus equipos y respuestas que citan la ficha de la que salen.

- **Mismas fichas en todos tus dispositivos.** La conexión con tu servidor va cifrada de extremo a extremo y lo encuentra también fuera de casa, sin abrir puertos.

Las fichas viven en cada dispositivo y las apps funcionan sin conexión.

## Piezas

| Pieza | Qué es | Carpeta |
|---|---|---|
| **Escritorio** | App para Linux, autónoma | `apps/desktop` |
| **Móvil** | APK para Android, experimental | `apps/mobile` |
| **Web** | La interfaz como página, en su propio contenedor | `apps/web` |
| **Servidor** | Opcional. Sincroniza y presta sus modelos. No incluye interfaz | `crates/server` |

## Empezar

```sh
cargo build --release
./target/release/zettel                 # app de escritorio

docker compose up -d                              # servidor
docker compose exec server zettel-server pair     # código para vincular un dispositivo
```

La [wiki](https://github.com/cmc00150/zettel-note/wiki) explica la [instalación](https://github.com/cmc00150/zettel-note/wiki/Instalación), el [uso](https://github.com/cmc00150/zettel-note/wiki/Guía-de-uso), el [servidor](https://github.com/cmc00150/zettel-note/wiki/Servidor) y los [modelos](https://github.com/cmc00150/zettel-note/wiki/Modelos).

Componentes de terceros en [NOTICE.md](NOTICE.md).
