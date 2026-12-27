// Ajustes de este dispositivo. Sincronizar y qué modelos usar son cosas aparte:
// cada una se enciende o se apaga sin tocar la otra ni los demás dispositivos.

import { h, icon } from './dom.js';
import { nf, plural } from './format.js';

const weight = mb => mb >= 1000 ? `${(mb / 1000).toLocaleString('es-ES', { maximumFractionDigits: 1 })} GB` : `${nf.format(mb)} MB`;
const memory = mb => `${nf.format(Math.round(mb / 1024))} GB`;
const DOCKER = {
  nvidia: 'docker run -d --name ollama --restart unless-stopped --gpus=all -p 127.0.0.1:11434:11434 -v ollama:/root/.ollama ollama/ollama',
  amd: 'docker run -d --name ollama --restart unless-stopped --device /dev/kfd --device /dev/dri -p 127.0.0.1:11434:11434 -v ollama:/root/.ollama ollama/ollama:rocm',
  none: 'docker run -d --name ollama --restart unless-stopped -p 127.0.0.1:11434:11434 -v ollama:/root/.ollama ollama/ollama',
};

/**
 * `ctx.get()` da la configuración, `ctx.set(parche)` la cambia y reconecta.
 * `ctx.state()` da { sync, brain, waiting, device }. Devuelve cómo redibujar.
 */
export function openSettings({ notice, openSheet, toast, guard, get, set, state, apiFor }) {
  const cfg = get();
  const url = h('input', { id: 'zn-url', value: cfg.server?.url ?? '', placeholder: 'http://192.168.1.20:8787', autocapitalize: 'off', spellcheck: false, autocomplete: 'off' });
  const token = h('input', { id: 'zn-token', type: 'password', autocomplete: 'off', placeholder: cfg.server ? 'Ya guardado' : '' });
  // El enlace que imprime `zettel dev` trae las dos cosas: se puede pegar tal cual.
  url.addEventListener('input', () => { const m = url.value.trim().match(/^(https?:\/\/[^/#]+)\/?#token=(\w+)$/); if (m) { url.value = m[1]; token.value = m[2]; } });

  // ---------------------------------------------------------------- servidor
  const server = h('details.server-box', { open: !cfg.server }), who = h('summary');
  const forget = h('button.line', { type: 'button', onclick: () => { set({ server: null, models: get().models === 'server' ? 'off' : get().models }); url.value = token.value = ''; token.placeholder = ''; server.open = true; draw(); toast('Servidor olvidado. Las fichas siguen aquí'); } }, 'Olvidar');
  server.append(who, h('form', { onsubmit: e => { e.preventDefault(); guard(async () => {
    let u = url.value.trim().replace(/\/+$/, '');
    if (!u) throw new Error('Falta la dirección del servidor');
    if (!/^https?:\/\//.test(u)) u = `http://${u}`;
    const was = get().server, c = { url: u, token: token.value || (u === was?.url ? was.token : '') };
    await apiFor(c).json('GET', 'status'); // antes de guardarlo se prueba
    set({ server: c });
    token.value = ''; token.placeholder = 'Ya guardado'; server.open = false;
    draw(); toast(was ? 'Conectado' : 'Conectado. Elige debajo para qué lo usas');
  })(); } },
    h('div.field', {}, h('label', { htmlFor: 'zn-url' }, 'Dirección, o el enlace completo'), url), h('div.field', {}, h('label', { htmlFor: 'zn-token' }, 'Token'), token),
    h('div.row', {}, h('button.solid', { type: 'submit' }, 'Conectar'), forget)));

  // ---------------------------------------------------------------- sincronizar
  const syncText = h('p.by', { id: 'zn-sync-d', role: 'status' });
  const toggle = h('button.switch', { type: 'button', role: 'switch', 'aria-labelledby': 'zn-sync', 'aria-describedby': 'zn-sync-d', onclick: () => { set({ sync: !get().sync }); draw(); } });
  const drawSync = () => {
    const c = get(), { sync, waiting } = state(), i = sync?.info, on = !!c.server && c.sync;
    who.textContent = c.server ? c.server.url.replace(/^https?:\/\//, '') : 'Sin servidor';
    forget.hidden = !c.server;
    toggle.setAttribute('aria-checked', String(on));
    toggle.disabled = !c.server;
    syncText.classList.toggle('bad', i?.state === 'error');
    syncText.textContent = !c.server ? 'Para tenerlas en varios dispositivos hace falta un servidor.'
      : !on ? c.models === 'server' ? 'Apagado: tus fichas se guardan solo aquí. Al servidor le llega el texto para calcular, y no lo conserva.' : 'Apagado: tus fichas no salen de este dispositivo.'
      : i?.state === 'error' ? `${i.error}. ${waiting ? plural(waiting, 'cambio espera', 'cambios esperan') : 'Nada pendiente'}; se reintenta solo.`
      : !i?.at ? 'Sincronizando…' : waiting ? `${plural(waiting, 'cambio', 'cambios')} por subir` : `Al día desde las ${new Date(i.at).toLocaleTimeString('es-ES', { hour: '2-digit', minute: '2-digit' })}`;
  };

  // ---------------------------------------------------------------- modelos
  const places = h('div.seg.on-paper', { role: 'group', ariaLabel: 'Dónde se ejecutan los modelos' }), about = h('p.by'), panel = h('div.models');
  let info = null, shown = null, timer, gone = false, sure = null;
  const api = () => { const c = get(); return c.models === 'device' ? state().device : c.models === 'server' && c.server ? apiFor(c.server) : null; };
  const drawPlaces = () => {
    const c = get(), { device } = state();
    const opt = (v, name, off) => h('button', { type: 'button', disabled: off, ariaPressed: String(c.models === v), onclick: () => { set({ models: v }); info = null; sure = null; draw(); poll(); } }, name);
    places.replaceChildren(opt('off', 'Ninguno'), opt('device', 'Este equipo', !device), opt('server', 'Servidor', !c.server));
    const own = device ? '' : ' Los modelos propios necesitan la app de escritorio; en el móvil todavía no están.';
    about.textContent = c.models === 'device' ? 'Se ejecutan aquí, también sin conexión. No se usa nada de lo que calcule el servidor.'
      : c.models === 'server' ? (c.sync ? 'Los ejecuta el servidor, con un índice común de las fichas sincronizadas. ' : 'El servidor solo hace el cálculo: recibe el texto, responde y no guarda nada. El índice queda aquí. ') + 'La lista es la del servidor, igual para todos los que lo usan.'
      : `Buscas por palabras, sin descargar nada.${own}`;
  };

  /** Un segundo toque confirma lo que afecta a otros o borra. */
  const ask = (key, run) => guard(async () => { if (sure !== key) { sure = key; drawPanel(); return; } sure = null; await run(); });
  const act = (...a) => guard(async () => { await api().call(...a); await poll(); state().brain?.soon(200); })();
  function row(m, shared) {
    const pull = info.pull?.tag === m.tag && !info.pull.over ? info.pull : null, failed = info.pull?.tag === m.tag && info.pull.error;
    const other = info.models.find(x => x.role === m.role && x.active && x !== m);
    const use = () => act('PUT', 'models/choice', { role: m.role, tag: m.tag });
    const warn = shared && m.role === 'embed' && other;
    const badge = m.best ? h('span.tag.best', {}, 'Recomendado') : null;
    const fit = m.fit === 'slow' ? h('span.tag', {}, 'Irá lento') : m.fit === 'no' ? h('span.tag.bad', {}, 'No cabe') : null;
    const btn = (cls, name, fn, more = {}) => h(`button.${cls}`, { type: 'button', onclick: fn, ...more }, name);
    return h(`div.model${m.active ? '.active' : ''}`, {},
      h('div.what', {}, h('b', {}, m.name), h('span.tags', {}, badge, fit), h('small', {}, [m.size, weight(m.mb)].filter(Boolean).join(', '), `. ${m.about}`),
        failed && h('small.bad', { role: 'alert' }, failed),
        sure === `use:${m.tag}` && h('small.bad', { role: 'alert' }, 'Cambia para todos los que usan los modelos de este servidor, y su índice se calcula de nuevo.')),
      pull ? btn('line', 'Cancelar', () => act('DELETE', 'models/pull'))
        : !m.installed ? btn(m.best ? 'solid' : 'line', failed ? 'Reintentar' : 'Descargar', () => act('POST', 'models/pull', { tag: m.tag }), { disabled: m.fit === 'no' || !!(info.pull && !info.pull.over) })
        : h('div.row', {}, m.active ? btn('line', 'Dejar de usar', shared ? ask(`off:${m.tag}`, () => act('PUT', 'models/choice', { role: m.role, tag: '' })) : () => act('PUT', 'models/choice', { role: m.role, tag: '' }))
          : btn('solid', sure === `use:${m.tag}` ? 'Sí, cambiar' : 'Usar', warn ? ask(`use:${m.tag}`, use) : use),
          h(`button.icon${sure === `del:${m.tag}` ? '.sure' : ''}`, { type: 'button', ariaLabel: `Borrar ${m.name}`, onclick: ask(`del:${m.tag}`, () => act('POST', 'models/remove', { tag: m.tag })) }, sure === `del:${m.tag}` ? '¿Borrar?' : icon('trash'))),
      sure === `off:${m.tag}` && h('small.bad.whole', { role: 'alert' }, 'Se apaga para todos los que usan este servidor. Toca otra vez para confirmar.'),
      pull && h('div.bar', { role: 'progressbar', ariaLabel: `Descargando ${m.name}`, ariaValueNow: String(Math.round(100 * pull.done / pull.total)) }, h('i', { style: `transform:scaleX(${(pull.done / pull.total).toFixed(4)})` })),
      pull && h('small.whole', {}, `${weight(pull.done)} de ${weight(pull.total)}`));
  }
  function drawPanel() {
    const c = get(), shared = c.models === 'server', { brain } = state();
    if (c.models === 'off') return panel.replaceChildren();
    if (!info) return panel.replaceChildren(h('p.by', {}, 'Mirando qué hay…'));
    if (info.failed) return panel.replaceChildren(h('p.by.bad', {}, `${info.failed}. Mientras tanto se busca por palabras.`));
    const hw = info.hardware, gpu = hw?.gpu, place = shared ? 'El servidor' : 'Este equipo', p = brain?.progress;
    const code = DOCKER[!gpu ? 'none' : /amd|radeon/i.test(gpu.name) ? 'amd' : 'nvidia'];
    const group = (role, title, text) => h('section', {}, h('h3', {}, title), h('p.by', {}, text), info.models.filter(m => m.role === role).map(m => row(m, shared)));
    const y = body.scrollTop;
    panel.replaceChildren(
      h('p.by', {}, hw ? `${place} tiene ${memory(hw.ram)} de memoria${gpu ? ` y ${gpu.name} con ${memory(gpu.vram)}` : ' y ninguna gráfica dedicada'}.` : `Ollama está en ${info.host}: desde aquí no puedo medir ese equipo, así que no recomiendo ninguno.`),
      ...(info.ok ? [
        p && p.total > 0 && h('p.by', { role: 'status' }, p.indexed < p.total ? `Preparando el índice: ${nf.format(p.indexed)} de ${nf.format(p.total)} fichas` : `Índice al día: ${plural(p.total, 'ficha', 'fichas')}`),
        group('embed', 'Para buscar por significado', 'Encuentra fichas que dicen lo mismo con otras palabras.'),
        group('chat', 'Para preguntar a tu fichero', 'Responde solo con tus fichas y te dice de cuál sale cada cosa.'),
      ].filter(Boolean) : [
        h('p.by.bad', { role: 'alert' }, info.error),
        h('p.by', {}, `Los modelos los ejecuta Ollama. Para tenerlo sin instalar nada en el sistema, lanza esto en ${shared ? 'el servidor' : 'este equipo'}:`),
        h('code.cmd', {}, code), h('button.line', { type: 'button', onclick: guard(async () => { await navigator.clipboard.writeText(code); toast('Copiado'); }) }, 'Copiar')]));
    body.scrollTop = y;
  }
  async function poll() {
    clearTimeout(timer);
    const a = api(), key = a?.url;
    if (gone || !a) return drawPanel();
    let next;
    try { next = await a.json('GET', 'models'); } catch (e) { next = { failed: e.message }; }
    if (gone || api()?.url !== key) return;
    const using = i => i?.models?.filter(m => m.active).map(m => m.tag).join();
    if (info && using(info) !== using(next)) state().brain?.soon(0); // recién descargado, o cambiado desde otro sitio
    const text = JSON.stringify([next, state().brain?.progress]);
    info = next;
    if (text !== shown || !panel.firstChild) { shown = text; drawPanel(); }
    timer = setTimeout(poll, next.pull && !next.pull.over ? 700 : 4000);
  }

  function draw() { drawSync(); drawPlaces(); shown = null; drawPanel(); }
  const body = h('div.sheet-body.settings', {},
    h('h2', {}, 'Este dispositivo'), notice && h('p.notice', {}, notice), h('p.by', {}, 'Cada dispositivo tiene sus ajustes. Cambiar estos no toca los de los demás.'),
    h('section', {}, h('h3', {}, 'Servidor'), server),
    h('section', {}, h('div.split', {}, h('h3', { id: 'zn-sync' }, 'Sincronizar fichas y borradores'), toggle), syncText),
    h('section', {}, h('h3', {}, 'Modelos'), places, about, panel));
  draw();
  openSheet(body, { label: 'Ajustes de este dispositivo', onClose: () => { gone = true; clearTimeout(timer); } });
  poll();
  return () => { if (!gone) drawSync(); };
}
