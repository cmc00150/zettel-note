// Arranque de la app suelta (web, escritorio y móvil). Quien instale el paquete en su
// propia página no necesita este archivo: le basta con `mount` y `LocalStore` de app.js.

import { LocalStore, mount } from './app.js';
import { desktopLink, tauriLink } from './link.js';

const KEY = 'zettel-note:config', OLD = 'zettel-note:server';
const write = c => { try { localStorage.setItem(KEY, JSON.stringify(c)); localStorage.removeItem(OLD); } catch { /* sin almacenamiento */ } };
/** Los ajustes son de cada dispositivo: nunca se sincronizan. */
const read = () => {
  try {
    const old = JSON.parse(localStorage.getItem(OLD)); // antes solo había servidor, y servía para todo
    return JSON.parse(localStorage.getItem(KEY)) ?? (old && { server: old, sync: true, models: 'server' });
  } catch { return null; }
};

/** Quién sirve esta página: `desktop` si es la app de escritorio. Nulo si no es Zettel Note. */
async function host() {
  try { const r = await fetch('api/health'), j = await r.json(); return r.ok && j.ok ? j : null; } catch { return null; }
}
/** `…/#token=…` empareja esta web con su servidor. Lo que va tras la almohadilla no sale del navegador. */
function paired(was) {
  const token = location.hash.match(/^#token=(\w+)$/)?.[1];
  if (!token) return null;
  const c = { sync: true, models: 'server', ...was, server: { url: location.origin, token } };
  write(c);
  history.replaceState(null, '', location.pathname);
  return c;
}

const store = await LocalStore.open();
await store.migrate();
const on = await host(), saved = read();

window.zettel = mount(document.getElementById('app'), {
  store,
  examples: async () => (await fetch('demo/notes.json')).json(),
  // Si quien aloja la web reenvía /api a un servidor, se usa ese mientras no se elija otra cosa.
  config: paired(saved) ?? saved ?? (on && !on.desktop ? { server: { url: location.origin, token: '' }, sync: true, models: 'server' } : undefined),
  onConfig: write,
  device: on?.desktop ? location.origin : null,
  link: on?.desktop ? desktopLink(location.origin, on.name) : window.__TAURI__ ? tauriLink(window.__TAURI__.core) : null,
});
