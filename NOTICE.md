# Componentes de terceros

| Componente | Dónde | Licencia |
|---|---|---|
| Bitter | `apps/web/fonts` | [SIL OFL 1.1](apps/web/fonts/OFL-Bitter.txt) |
| DM Sans | `apps/web/fonts` | [SIL OFL 1.1](apps/web/fonts/OFL-DMSans.txt) |
| Datos de español de Tesseract | `apps/web/vendor/spa.json` | [Apache 2.0](apps/web/vendor/LICENSE-tessdata.txt) |

La conexión cifrada usa [iroh](https://github.com/n0-computer/iroh) (MIT o Apache 2.0). Sus dependencias, con sus versiones, están en `Cargo.lock`.

[Tesseract.js](https://github.com/naptha/tesseract.js) (Apache 2.0) no va en el repositorio: se descarga la primera vez que hace falta. Los modelos los descarga Ollama y cada uno tiene su licencia.
