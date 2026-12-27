// El apartado «Servidor» de los ajustes: vincular este dispositivo, ver los demás y añadir otro.

import { h, icon } from './dom.js';

const local = u => /^http:\/\/(localhost|127\.0\.0\.1|\[::1\])(:|\/|$)/.test(u);
/** Va sin cifrar y sale de este equipo. */
const open = c => c?.url?.startsWith('http://') && !local(c.url);
const WAYS = { direct: 'conexión directa', relay: 'por repetidor' };

export const serverName = c => c.link ? 'Servidor vinculado' : c.url.replace(/^https?:\/\//, '');

/** `link`: la conexión cifrada, si esta app la tiene. `changed` redibuja el resto de los ajustes. */
export function serverBox({ toast, guard, get, set, apiFor, link, changed }) {
  const box = h('details.server-box', { open: !get().server }), who = h('summary'), about = h('p.by');
  let byUrl = !link || !!get().server?.url, sure = null, invite = null, timer, gone = false;

  // ---------------------------------------------------------------- conectar
  const field = (id, label, input) => h('div.field', {}, h('label', { htmlFor: id }, label), input);
  const input = (id, more) => h('input', { id, autocapitalize: 'off', spellcheck: false, autocomplete: 'off', ...more });
  const code = input('zn-code', { placeholder: '80 letras y números' }), name = input('zn-name', { value: link?.name ?? '', maxLength: 40 });
  const url = input('zn-url', { value: get().server?.url ?? '', placeholder: 'https://notas.ejemplo.com' }), token = input('zn-token', { type: 'password' });
  // Un enlace con `#token=…` trae las dos cosas: se puede pegar tal cual.
  url.addEventListener('input', () => { const m = url.value.trim().match(/^(https?:\/\/[^/#]+)\/?#token=(\w+)$/); if (m) { url.value = m[1]; token.value = m[2]; } });

  const save = server => { const was = get().server; set({ server }); box.open = false; code.value = token.value = ''; draw(); toast(was ? 'Conectado' : 'Conectado. Elige debajo para qué lo usas'); };
  const busy = (button, text, run) => guard(async () => {
    const label = button.textContent;
    button.disabled = true; button.textContent = text;
    try { await run(); } finally { button.disabled = false; button.textContent = label; }
  })();
  const pairBtn = h('button.solid', { type: 'submit' }, 'Vincular'), urlBtn = h('button.solid', { type: 'submit' }, 'Conectar');
  const forget = () => h('button.line', { type: 'button', hidden: !get().server, onclick: e => busy(e.currentTarget, 'Olvidando…', async () => {
    if (get().server.link) await link.forget();
    set({ server: null, models: get().models === 'server' ? 'off' : get().models });
    url.value = token.value = ''; box.open = true; invite = null;
    draw(); toast('Servidor olvidado. Las fichas siguen aquí');
  }) }, 'Olvidar');
  const other = text => h('button.link', { type: 'button', onclick: () => { byUrl = !byUrl; draw(); } }, text);
  const pairForm = h('form', { onsubmit: e => { e.preventDefault(); busy(pairBtn, 'Buscando el servidor…', async () => {
    if (!code.value.trim()) throw new Error('Falta el código');
    save({ link: (await link.pair(code.value, name.value.trim())).server });
  }); } });
  const urlForm = h('form', { onsubmit: e => { e.preventDefault(); busy(urlBtn, 'Conectando…', async () => {
    let u = url.value.trim().replace(/\/+$/, '');
    if (!u) throw new Error('Falta la dirección del servidor');
    if (!/^https?:\/\//.test(u)) u = `http://${u}`;
    const was = get().server, c = { url: u, token: token.value || (u === was?.url ? was.token : '') };
    await apiFor(c).json('GET', 'status'); // antes de guardarlo se prueba
    if (was?.link) await link.forget();
    save(c);
  }); } });

  // ---------------------------------------------------------------- dispositivos
  const others = h('div.devices');
  const ago = ms => { const m = Math.round((Date.now() - ms) / 60000), f = new Intl.RelativeTimeFormat('es-ES', { numeric: 'auto' }); return m < 2 ? 'ahora' : m < 60 ? f.format(-m, 'minute') : m < 1440 ? f.format(-Math.round(m / 60), 'hour') : f.format(-Math.round(m / 1440), 'day'); };
  const picture = rows => {
    const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg'), p = document.createElementNS(s.namespaceURI, 'path');
    s.setAttribute('viewBox', `0 0 ${rows.length} ${rows.length}`); s.setAttribute('role', 'img'); s.setAttribute('aria-label', 'El mismo código, para la cámara');
    p.setAttribute('d', rows.flatMap((r, y) => [...r.matchAll(/1+/g)].map(m => `M${m.index} ${y}h${m[0].length}v1h-${m[0].length}z`)).join(''));
    s.append(p);
    return s;
  };
  async function drawDevices() {
    clearTimeout(timer);
    const c = get().server;
    if (!c || gone) return others.replaceChildren();
    const api = apiFor(c);
    let list;
    try { list = await api.json('GET', 'devices'); } catch { return others.replaceChildren(); } // no contesta, o no admite vínculos
    if (gone || get().server !== c) return;
    if (invite && (Date.now() > invite.until || list.some(d => d.created > invite.at))) invite = null; // ya se ha usado, o ha caducado
    others.replaceChildren(
      h('h4', {}, 'Dispositivos vinculados'),
      list.length ? h('ul', {}, list.map(d => h('li', {}, h('span', {}, h('b', {}, d.name), h('small', {}, d.me ? 'Este dispositivo' : `Visto ${ago(d.seen)}`)),
        !d.me && h(`button.icon${sure === d.id ? '.sure' : ''}`, { type: 'button', ariaLabel: `Quitar ${d.name}`, onclick: guard(async () => {
          if (sure !== d.id) { sure = d.id; return drawDevices(); }
          sure = null; await api.call('DELETE', `devices/${d.id}`); toast(`${d.name} ya no tiene acceso`); await drawDevices();
        }) }, sure === d.id ? '¿Quitar?' : icon('trash'))))) : h('p.by', {}, 'Ninguno todavía.'),
      invite ? h('div.invite', {}, picture(invite.qr), h('p.by', {}, `En el otro dispositivo, pega este código en Ajustes, Servidor. Con la cámara del móvil puedes leerlo y copiarlo. Vale una vez y caduca en ${invite.minutes} minutos.`),
        h('code.cmd', {}, invite.code), h('button.line', { type: 'button', onclick: guard(async () => { await navigator.clipboard.writeText(invite.code); toast('Código copiado'); }) }, 'Copiar código'))
        : h('button.line', { type: 'button', onclick: guard(async () => { const at = Date.now(), i = await api.json('POST', 'devices/code'); invite = { ...i, at: Math.max(at, ...list.map(d => d.created)), until: at + i.minutes * 60000 }; await drawDevices(); }) }, 'Vincular otro dispositivo'));
    if (invite) timer = setTimeout(drawDevices, 3000);
  }

  // ---------------------------------------------------------------- dibujo
  async function drawWay() {
    const c = get().server;
    about.classList.toggle('bad', !!open(c));
    about.textContent = !c ? '' : open(c) ? 'Sin cifrar: quien esté en la misma red puede leer lo que viaja.' : c.link ? 'Cifrado de extremo a extremo.' : '';
    about.hidden = !about.textContent;
    if (!c?.link) return;
    const { via } = await link.state().catch(() => ({}));
    if (!gone && get().server === c && via) about.textContent = `Cifrado de extremo a extremo, ${WAYS[via]}.`;
  }
  function draw() {
    const c = get().server;
    who.textContent = c ? serverName(c) : 'Sin servidor';
    token.placeholder = c?.url ? 'Ya guardado' : '';
    pairForm.replaceChildren(h('p.by', {}, 'El código lo da el servidor con «zettel-server pair», u otro dispositivo ya vinculado en estos mismos ajustes.'),
      field('zn-code', 'Código', code), field('zn-name', 'Nombre de este dispositivo', name), h('div.row', {}, pairBtn, c?.link && forget()), other('Usar una dirección web'));
    urlForm.replaceChildren(field('zn-url', 'Dirección, o el enlace completo', url), field('zn-token', 'Token', token), h('div.row', {}, urlBtn, c?.url && forget()), ...(link ? [other('Usar un código, con conexión cifrada')] : []));
    pairForm.hidden = byUrl; urlForm.hidden = !byUrl;
    drawWay(); drawDevices(); changed();
  }
  box.append(who, pairForm, urlForm);
  return { el: [box, about, others], draw, drawWay, stop() { gone = true; clearTimeout(timer); } };
}
