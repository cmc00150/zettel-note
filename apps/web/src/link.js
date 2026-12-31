// Conexión cifrada con el servidor vinculado. La hace la parte nativa de la app (crates/link);
// desde aquí solo se le pasan las peticiones. Un navegador suelto no la tiene.
//
// Las dos versiones ofrecen lo mismo:
//   name                nombre que se propone para este dispositivo
//   state()             { server, via: 'direct' | 'relay' | null }
//   pair(code, name)    vincula y devuelve el estado
//   forget()            olvida el servidor
//   send(path, opts)    como `fetch`, contra la API del servidor

async function answer(res) {
  const j = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(j.error ?? 'La app no responde');
  return j;
}

/** App de escritorio: el propio ejecutable atiende en `base`. */
export const desktopLink = (base, name) => ({
  name: name || 'Escritorio',
  state: async () => answer(await fetch(`${base}/api/link`)),
  pair: async (code, name) => answer(await fetch(`${base}/api/link`, { method: 'POST', body: JSON.stringify({ code, name }) })),
  forget: async () => answer(await fetch(`${base}/api/link`, { method: 'DELETE' })),
  send: (path, opts) => fetch(`${base}/api/remote/api/${path}`, opts),
});

const toBase64 = async body => {
  if (body == null) return '';
  const blob = await new Response(body).blob();
  return new Promise((ok, no) => { const r = new FileReader(); r.onload = () => ok(r.result.slice(r.result.indexOf(',') + 1)); r.onerror = () => no(r.error); r.readAsDataURL(blob); });
};
const fromBase64 = s => Uint8Array.from(atob(s), c => c.charCodeAt(0));
const EMPTY = new Set([204, 205, 304]);
let last = 0;

/** APK: habla con src/lib.rs de apps/mobile por el puente de Tauri. */
export const tauriLink = ({ invoke, Channel }) => {
  const plain = p => p.catch(e => { throw new Error(typeof e === 'string' ? e : 'La app no responde'); });
  return {
    name: navigator.userAgent.match(/Android [\d.]+; ([^;)]+?)(?: Build|\))/)?.[1] ?? 'Móvil',
    state: async () => JSON.parse(await plain(invoke('link_state'))),
    pair: async (code, name) => JSON.parse(await plain(invoke('link_pair', { code, name }))),
    forget: () => plain(invoke('link_forget')),
    async send(path, { method = 'GET', headers = {}, body, signal } = {}) {
      signal?.throwIfAborted();
      const id = ++last, on = new Channel(), data = await toBase64(body);
      return new Promise((ok, no) => {
        let out;
        const over = () => signal?.removeEventListener('abort', quit);
        const quit = () => { invoke('link_stop', { id }); over(); try { out?.error(signal.reason); } catch { /* ya había acabado */ } no(signal.reason); };
        signal?.addEventListener('abort', quit);
        const stream = new ReadableStream({ start(c) { out = c; }, cancel() { invoke('link_stop', { id }); over(); } });
        on.onmessage = m => {
          try {
            if (m.head) ok(new Response(EMPTY.has(m.head.status) ? null : stream, { status: m.head.status, headers: { 'Content-Type': m.head.kind || 'application/octet-stream' } }));
            else if (m.data) out.enqueue(fromBase64(m.data));
            else if (m === 'end') { out.close(); over(); }
            else { out.error(new TypeError('Se ha cortado la conexión')); over(); }
          } catch { /* ya no lo espera nadie */ }
        };
        invoke('link_send', { id, method, path, kind: headers['Content-Type'] ?? '', body: data, on }).catch(e => { over(); no(new TypeError(String(e))); });
      });
    },
  };
};
