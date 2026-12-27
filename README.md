# Zettel Note

Un fichero de notas enlazadas para lo que lees, escuchas y ves: libros, artículos, podcasts, vídeos y documentos.

![Fichero, fuentes, borradores y mapa](.github/assets/pantallas.png)

- **Borradores por fuente.** Apuntas mientras lees y decides después qué merece una ficha.
- **Fichas que se enlazan.** Se recorren en un cajón o en un mapa de conexiones.
- **Citas desde una foto.** Pasas el dedo por lo que quieres citar y se lee solo eso.
- **Búsqueda por significado y preguntas a tu fichero.** Con modelos que se ejecutan en tus equipos y respuestas que citan la ficha de la que salen.

Las fichas viven en cada dispositivo y la app funciona sin conexión. El servidor es opcional: sincroniza y presta sus modelos a quien los quiera.

## Empezar

```sh
cargo build --release
./target/release/zettel app
```

Para lo demás está la **[wiki](https://github.com/cmc00150/zettel-note/wiki)**: [instalación](https://github.com/cmc00150/zettel-note/wiki/Instalación), [guía de uso](https://github.com/cmc00150/zettel-note/wiki/Guía-de-uso), [servidor](https://github.com/cmc00150/zettel-note/wiki/Servidor) y [modelos](https://github.com/cmc00150/zettel-note/wiki/Modelos).

## Estructura

| Carpeta | Contenido |
|---|---|
| `crates/core` | Lógica del fichero, en Rust y sin dependencias |
| `crates/server` | `zettel`: app de escritorio y servidor |
| `apps/web` | Interfaz, también utilizable dentro de otra página |
| `apps/mobile` | Envoltorio para Android, experimental |

Componentes de terceros en [NOTICE.md](NOTICE.md).
