// Zettel Note como paquete: `mount(elemento, { store })` y nada más.
// No asume dónde está el servidor ni toca nada fuera de `elemento`.

import { h, icon } from './dom.js';
import { Drawer } from './drawer.js';
import { GraphMap } from './map.js';
import { reduced, Spring, tracker } from './motion.js';
import { Api } from './api.js';
import { citer, openAsk } from './ask.js';
import { Brain } from './brain.js';
import { makeDesk } from './desk.js';
import { clock, dressLocator, EASE, nf, plural, readLocator, showLocator, stock, STOCK, where } from './format.js';
import { fold, KINDS, KIND_LIST } from './kinds.js';
import { telling } from './local.js';
import { cover, quoteFromPhoto } from './photo.js';
import { openSettings } from './settings.js';
import { Sync } from './sync.js';

export { LocalStore } from './local.js';

/**
 * @param {HTMLElement} host
 * @param {object} o
 * @param {object} o.store          LocalStore: el fichero de este dispositivo
 * @param {object} [o.config]       ajustes de este dispositivo:
 *   { server: {url, token} | {link} | null, sync: boolean, models: 'off' | 'device' | 'server' }
 * @param {(c:object)=>void} [o.onConfig]  avisa al cambiarlos, para guardarlos; sin esto no se ofrecen
 * @param {string|Api|null} [o.device]  los modelos de este equipo, si los tiene (app de escritorio): su dirección o un cliente propio
 * @param {object|null} [o.link]  conexión cifrada con el servidor, si la app la tiene (ver link.js)
 * @param {string} [o.notice]  aviso al principio de los ajustes
 * @param {()=>Promise<object>} [o.examples]  fichas de ejemplo, para ofrecerlas en un fichero vacío
 */
export function mount(host, { store, config = {}, onConfig, device = null, link: secure = null, notice, examples }) {
  const root = h('div.zn');
  host.replaceChildren(root);
  let sources = [], srcById = new Map(), route = 'drawer', stats = { notes: 0 }, wide = false, graphStale = true, dead = false, sync = null, brain = null;
  config = { server: null, sync: false, models: 'off', ...config };
  // Tipo → null (el tipo entero) o las fuentes elegidas. Lo de un tipo se suma a lo de los demás.
  const filter = new Map();
  let opened = null;
  const overlays = [];

  // ------------------------------------------------------------- avisos
  const toastBox = h('div.toasts', { role: 'status' });
  function toast(text, opt = {}) {
    const bad = opt === true, t = h('p', { className: bad ? 'bad' : '' }, text, opt.action && h('button', { onclick: () => { t.remove(); opt.run(); } }, opt.action));
    toastBox.replaceChildren(t);
    t.animate([{ transform: 'translateY(16px)', opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 220, easing: EASE });
    setTimeout(() => t.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 200, fill: 'forwards' }).finished.then(() => t.remove(), () => {}), bad || opt.action ? 5000 : 2600);
  }
  const guard = fn => async (...a) => { try { return await fn(...a); } catch (e) { if (!(e instanceof Error) || e.name !== 'Error') console.error(e); if (!dead) toast(e.message, true); } };

  // ------------------------------------------------------------- cajón
  function paint(el, n) {
    const s = srcById.get(n.source);
    el.style.setProperty('--stock', stock(s?.kind));
    el.append(
      h('header', {}, h('b', {}, n.address), h('h2', {}, n.title)),
      h('div.lines', {}, n.quote && h('q', {}, n.quote), h('p', {}, n.body.replace(/\[\[([^[\]\n]+)\]\]/g, '$1'))),
      h('footer', {}, s ? [icon(s.kind), h('span', {}, s.title), h('span.at', {}, where(n, s))] : [h('span', {}, 'Idea propia')]),
    );
  }
  const drawer = new Drawer({
    load: q => store.notes({ ...q, filter }),
    paint, onOpen: (n, el) => openNote(n.id, el),
    onMove: (i, total) => {
      scrub.max = Math.max(0, total - 1); scrub.value = i; scrub.disabled = total < 2;
      const n = drawer.items[i];
      plate.textContent = total ? `Ficha ${n ? n.address : '…'}` : 'Cajón vacío';
      count.textContent = total ? `${nf.format(i + 1)} de ${nf.format(total)}` : '';
      emptyMsg.hidden = total > 0;
    },
  });
  const scrub = h('input', { type: 'range', id: 'zn-scrub', min: 0, max: 0, value: 0, ariaLabel: 'Recorrer el cajón', oninput: () => drawer.jump(+scrub.value) });
  const plate = h('b'), count = h('span');
  const emptyMsg = h('div.empty', { hidden: true }, h('p', {}, 'Aquí todavía no hay fichas.'), h('button.solid', { onclick: () => compose() }, 'Escribir la primera'),
    examples && h('button.line', { onclick: guard(async () => { await store.load(await examples()); await changed(); await deal(); }) }, 'Probar con ejemplos'));
  const tabs = h('div.tabs', { role: 'group', ariaLabel: 'Tipo de fuente' });
  const picks = h('div.tabs.picks', { role: 'group', hidden: true });
  const refilter = guard(async () => { drawTabs(); await deal(); });
  /** Tocar un tipo lo añade y abre sus fuentes; tocarlo otra vez estando abierto lo quita. */
  function toggleKind(k) {
    if (!filter.has(k)) { filter.set(k, null); opened = k; }
    else if (opened !== k) opened = k;
    else { filter.delete(k); opened = [...filter.keys()].at(-1) ?? null; }
    refilter();
  }
  function toggleSource(s) {
    const set = new Set(filter.get(s.kind));
    set.delete(s.id) || set.add(s.id);
    filter.set(s.kind, set.size ? set : null);
    refilter();
  }
  function drawTabs() {
    const by = k => sources.filter(s => s.kind === k && s.notes);
    for (const [k, set] of filter) { // lo que ya no existe deja de filtrar
      for (const id of set ?? []) if (!srcById.has(id)) set.delete(id);
      if (!by(k).length) { filter.delete(k); if (opened === k) opened = null; } else if (set && !set.size) filter.set(k, null);
    }
    const tab = (on, open, name, n, tone, act) => h('button', { className: open ? 'open' : '', ariaPressed: String(on), style: `--stock:${tone}`, onclick: act }, name, n != null && h('small', {}, n));
    const keep = (box, kids) => { const x = box.scrollLeft; box.replaceChildren(...kids); box.scrollLeft = x; };
    keep(tabs, [tab(!filter.size, false, 'Todas', nf.format(stats.notes), STOCK.none, () => { filter.clear(); opened = null; refilter(); }),
      ...KIND_LIST.filter(k => by(k).length).map(k => {
        const set = filter.get(k), total = by(k).length;
        return tab(filter.has(k), opened === k, KINDS[k].many, set ? `${set.size} de ${total}` : nf.format(by(k).reduce((a, s) => a + s.notes, 0)), stock(k), () => toggleKind(k));
      })]);
    const was = picks.dataset.kind;
    picks.hidden = !opened;
    picks.dataset.kind = opened ?? '';
    if (!opened) return;
    const set = filter.get(opened), tone = stock(opened);
    picks.ariaLabel = KINDS[opened].many;
    keep(picks, [tab(!set, false, KINDS[opened].every, null, tone, () => { filter.set(opened, null); refilter(); }),
      ...by(opened).sort((a, b) => b.notes - a.notes).slice(0, 80).map(s => tab(!!set?.has(s.id), false, s.title, nf.format(s.notes), tone, () => toggleSource(s)))]);
    if (was !== opened) {
      picks.scrollLeft = 0;
      if (!reduced()) [...picks.children].slice(0, 6).forEach((c, i) => c.animate([{ transform: 'translateX(24px)', opacity: 0 }, {}], { duration: 260, delay: i * 30, easing: EASE, fill: 'backwards' }));
    }
  }
  const inDrawer = () => filter.size ? store.matching(filter).length : stats.notes;
  /** Rellena el cajón y hace subir las fichas una detrás de otra. */
  async function deal(at = 0) {
    await drawer.reset(inDrawer(), { at });
    if (reduced()) return;
    for (const c of drawer.cards) if (c.shown) {
      const d = c.i - at;
      c.el.animate([{ transform: `translate3d(0,${260 - d * 20}px,0) scale(.94)`, opacity: 0 }, {}], { duration: 520, delay: Math.max(0, 5 - d) * 42, easing: EASE, fill: 'backwards' });
    }
  }
  const serverBtn = onConfig && h('button.icon.server', { ariaLabel: 'Ajustes de este dispositivo', onclick: () => settings() }, icon('tune'));
  const viewDrawer = h('section.view.v-drawer', { ariaLabel: 'Fichero' },
    h('div.top', {}, h('h1', {}, 'Zettel Note'), serverBtn),
    tabs, picks, drawer.stage, emptyMsg,
    h('div.front', {}, h('div.plate', {}, plate, count), scrub));

  // ------------------------------------------------------------- mapa
  const mapHost = h('div.gl');
  const peek = h('div.peek', { hidden: true });
  const map = new GraphMap(mapHost, {
    colors: [...KIND_LIST.map(stock), STOCK.none], ground: '#0c2f2e', line: '#7fb3a8', hot: '#ff5a5f', red: '#d8343f', ink: '#1b2430',
    onPick: i => pickNode(i),
    refs: ids => store.refs(ids),
  });
  let picked = -1, routing = false;
  const seg = h('div.seg', { role: 'group', ariaLabel: 'Ordenar el mapa' });
  const drawSeg = () => seg.replaceChildren(...[['ideas', 'Enlaces'], ['meaning', 'Significado'], ['sources', 'Fuentes']].filter(([v]) => v !== 'meaning' || map.g?.views.meaning)
    .map(([v, t]) => h('button', { ariaPressed: String(map.view === v), onclick: () => { pickNode(-1); map.setView(v); drawSeg(); } }, t)));
  drawSeg();
  const viewMap = h('section.view.v-map', { ariaLabel: 'Mapa' }, mapHost,
    !map.ok && h('p.nogl', {}, 'Este navegador no tiene WebGL2, que el mapa necesita. El resto de la app funciona igual.'),
    h('div.mapbar', {}, seg, h('button.icon', { ariaLabel: 'Ver todo el mapa', onclick: () => map.fit() }, icon('map'))), peek);
  map.pad = { top: 120, bottom: 110 };

  async function loadGraph(fresh) {
    const g = await store.graph();
    graphStale = false;
    map.setGraph(g, { fresh });
    drawSeg();
  }
  const pickNode = guard(async i => {
    if (routing && i >= 0 && i !== picked) return showPath(picked, i);
    routing = false; picked = i;
    if (i < 0) { map.focus(null); return hidePeek(); }
    const id = map.g.ids[i], n = map.adj[i].length;
    const [r] = await store.refs([id]);
    if (picked !== i || !r) return;
    map.focus({ centre: i });
    if (!wide) map.pad.bottom = 230;
    map.fit(false, [i, ...map.adj[i]]);
    showPeek(KIND_LIST[map.g.kind[i]], h('div', {}, h('b', {}, r.address), h('h3', {}, r.title), h('p', {}, map.view === 'meaning' ? plural(n, 'ficha habla de algo parecido', 'fichas hablan de algo parecido') : plural(n, 'conexión', 'conexiones'))),
      h('div.row', {},
        h('button.solid', { onclick: () => openNote(id, peek) }, 'Abrir'),
        n > 0 && map.view !== 'meaning' && h('button.line', { onclick: () => { routing = true; showPeek(KIND_LIST[map.g.kind[i]], h('div', {}, h('h3', {}, 'Toca otra ficha'), h('p', {}, `Se dibuja el camino más corto desde «${r.title}».`)), h('div.row', {}, h('button.line', { onclick: () => pickNode(i) }, 'Cancelar'))); } }, icon('route'), 'Camino hasta…')));
  });
  const showPath = guard(async (a, b) => {
    routing = false;
    const ids = map.g.ids;
    const path = await store.path(ids[a], ids[b]);
    picked = b;
    if (!path) { map.focus({ set: [a, b] }); return showPeek(null, h('div', {}, h('h3', {}, 'No hay camino'), h('p', {}, 'Estas dos fichas están en grupos sin conexión. Quizá falte un enlace.'))); }
    const nodes = path.map(p => map.at.get(p.id));
    if (!wide) map.pad.bottom = 250;
    map.focus({ path: nodes });
    map.fit(false, nodes);
    showPeek(null, h('div', {}, h('h3', {}, path.length === 2 ? 'Conexión directa' : `A ${path.length - 1} pasos`),
      h('ol.trail', {}, path.map((p, k) => h('li', {}, h('button', { onclick: () => openNote(p.id, peek) }, p.title))))));
  });
  function showPeek(k, ...kids) {
    const was = peek.hidden;
    if (!wide) map.pad.bottom = 230;
    peek.hidden = false;
    peek.style.setProperty('--stock', stock(k));
    peek.replaceChildren(h('button.x', { ariaLabel: 'Cerrar', onclick: () => pickNode(-1) }, icon('close')), ...kids);
    if (was) peek.animate([{ transform: 'translateY(120%)' }, { transform: 'none' }], { duration: 340, easing: EASE });
  }
  function hidePeek() {
    if (!wide) map.pad.bottom = 110;
    if (peek.hidden || peek.leaving) return;
    peek.leaving = true;
    peek.animate([{ transform: 'none' }, { transform: 'translateY(120%)' }], { duration: 200, easing: 'ease-in' }).finished.then(() => { peek.leaving = false; if (picked < 0) peek.hidden = true; }, () => { peek.leaving = false; });
  }

  // ------------------------------------------------------------- fuentes
  const shelf = h('div.scroll');
  let asGrid = true;
  try { asGrid = localStorage.getItem('zettel-note:shelf') !== 'list'; } catch { /* sin almacenamiento */ }
  const shape = h('button.icon', { onclick: () => { asGrid = !asGrid; try { localStorage.setItem('zettel-note:shelf', asGrid ? 'grid' : 'list'); } catch { /* idem */ } drawSources(); } });
  const viewSources = h('section.view.v-sources', { ariaLabel: 'Fuentes' }, h('div.top', {}, h('h1', {}, 'Fuentes'), h('div.row', {}, shape, h('button.line', { onclick: () => editSource() }, 'Añadir'))), shelf);
  const waiting = id => store.draftsOf(id).length;
  const todo = n => n > 0 && h('span.todo', {}, icon('edit'), nf.format(n));
  const within = s => store.list.filter(n => n.source === s.id && n.locator != null && n.locator <= s.extent).map(n => n.locator / s.extent);
  const dress = (el, s) => { if (s.cover) store.imageUrl(s.cover).then(u => { if (u) { el.style.backgroundImage = `url(${u})`; el.classList.add('dressed'); } }, () => {}); return el; };

  /** Onda propia de cada audio, siempre la misma; en rojo, los momentos con ficha. */
  function wave(s) {
    let seed = [...s.id].reduce((a, c) => (a * 31 + c.charCodeAt(0)) >>> 0, 7);
    const bars = 44, hits = new Set(within(s).map(x => Math.min(bars - 1, Math.floor(x * bars))));
    return h('span.wave', { ariaHidden: 'true' }, Array.from({ length: bars }, (_, i) => {
      seed = (seed * 1103515245 + 12345) >>> 0;
      const swell = 0.45 + 0.55 * Math.abs(Math.sin(i * 0.31 + seed % 3 * 0.1));
      return h('i', { className: hits.has(i) ? 'noted' : '', style: `height:${Math.round((hits.has(i) ? 0.55 : 0.18) * 100 + (seed >>> 16) % 45 * swell)}%` });
    }));
  }
  /** Cada tipo tiene su silueta: libro alto, vídeo apaisado, audio en onda, hoja con esquina doblada y carpeta. */
  function thing(s) {
    const label = [h('b', {}, s.title), s.author && h('small', {}, s.author)], n = h('span.n', {}, nf.format(s.notes));
    const face = h(`span.face.${s.kind}`, {}, s.kind === 'podcast' ? [wave(s)] : [h('span.on', {}, label)], s.kind === 'video' && [h('span.play', { ariaHidden: 'true' }), s.extent > 0 && h('span.long', {}, clock(s.extent))], n, todo(waiting(s.id)));
    // El título entra entero: la letra se ajusta a la palabra más larga.
    face.style.setProperty('--long', Math.max(...s.title.split(/\s+/).map(w => w.length)));
    if (s.kind === 'book') face.style.setProperty('--thick', `${Math.round(3 + Math.min(1, s.extent / 900) * 7)}px`);
    dress(s.kind === 'podcast' ? face.insertBefore(h('span.art', {}, icon('podcast')), face.firstChild) : face, s);
    return h('button.thing', { style: `--stock:${stock(s.kind)}`, ariaLabel: `${s.title}, ${plural(s.notes, 'ficha', 'fichas')}${waiting(s.id) ? `, ${plural(waiting(s.id), 'borrador', 'borradores')} por procesar` : ''}`, onclick: e => openSource(s, e.currentTarget) }, face, h('span.under', {}, label.map(x => x && x.cloneNode(true))));
  }
  const row = s => h('button.source', { style: `--stock:${stock(s.kind)}`, onclick: e => openSource(s, e.currentTarget) },
    dress(h('span.spine', {}, icon(s.kind)), s), h('span.what', {}, h('b', {}, s.title), h('small', {}, [s.author || KINDS[s.kind].one, waiting(s.id) && plural(waiting(s.id), 'borrador', 'borradores')].filter(Boolean).join(', '))), h('span.n', {}, nf.format(s.notes)),
    s.extent ? h('span.track', { ariaHidden: 'true' }, within(s).map(x => h('i', { style: `left:${(x * 100).toFixed(1)}%` }))) : null);
  function drawSources() {
    shape.ariaLabel = asGrid ? 'Ver en lista' : 'Ver en estantería';
    shape.replaceChildren(icon(asGrid ? 'list' : 'grid'));
    const all = store.draftsOf(undefined).length, bar = all > 0 && h('button.pile', { onclick: () => desk.process() }, h('b', {}, plural(all, 'borrador', 'borradores')), h('span', {}, 'por procesar'), h('span.go', {}, 'Procesar'));
    if (!sources.length) return shelf.replaceChildren(...[bar, h('div.empty', {}, h('p', {}, 'Añade el libro, podcast o vídeo del que estás tomando notas.'))].filter(Boolean));
    const y = shelf.scrollTop;
    shelf.replaceChildren(...(bar ? [bar] : []), ...(asGrid ? KIND_LIST.filter(k => sources.some(s => s.kind === k)).map(k => h('section', {}, h('h2', {}, KINDS[k].many), h(`div.things.${k}`, {}, sources.filter(s => s.kind === k).map(thing)))) : sources.map(row)));
    shelf.scrollTop = y;
  }

  function openSource(s, from, tab = 'notes') {
    const part = h('div.part'), seg = h('div.seg.on-paper', { role: 'group', ariaLabel: 'Qué ver de esta fuente' });
    const art = s.cover && h('img.cover', { alt: '' });
    if (art) store.imageUrl(s.cover).then(u => { if (u) art.src = u; else art.remove(); });
    const draw = guard(async () => {
      const n = waiting(s.id), ns = (await store.notes({ source: s.id, limit: 200 })).sort((a, b) => (a.locator ?? 1e9) - (b.locator ?? 1e9));
      seg.replaceChildren(...[['notes', 'Fichas', ns.length], ['drafts', 'Borradores', n]].map(([v, t, c]) => h('button', { ariaPressed: String(tab === v), onclick: () => { tab = v; draw(); } }, t, h('small', {}, nf.format(c)))));
      part.replaceChildren(...(tab === 'drafts' ? desk.list(s.id, draw) : ns.length ? [h('div.stops', {}, ns.map(n => h('button', { onclick: e => openNote(n.id, e.currentTarget) }, h('small', {}, where(n, s) || 'Sin localizar'), h('b', {}, n.title))))]
        : [h('p.by.none', {}, 'Sin fichas todavía.')]));
    });
    const body = h('div.sheet-body', {}, art,
      h('h2', {}, s.title), h('p.by', {}, [s.author, s.extent ? (KINDS[s.kind].timed ? clock(s.extent) : `${s.extent} páginas`) : ''].filter(Boolean).join(', ')), seg, part);
    const foot = h('div.foot', {}, h('button.solid', { onclick: () => desk.jot({ from: s.id, then: () => { tab = 'drafts'; draw(); } }) }, icon('edit'), 'Apuntar'), h('button.line', { onclick: () => compose({ source: s.id }) }, 'Nueva ficha'));
    const me = openSheet(body, { from, foot, stock: stock(s.kind), label: s.title, actions: [h('button.icon', { ariaLabel: 'Editar fuente', onclick: () => editSource(null, s, me) }, icon('edit'))] });
    draw();
  }

  // ------------------------------------------------------------- búsqueda
  const results = h('div.scroll');
  let asked = 0;
  const find = h('input', { type: 'search', id: 'zn-find', placeholder: 'Palabra, título o número de ficha', autocomplete: 'off', enterKeyHint: 'search', ariaLabel: 'Buscar fichas', oninput: guard(async () => {
    const mine = ++asked, q = find.value.trim();
    if (!q) { map.focus(null); return results.replaceChildren(...askBtn(''), hint()); }
    const found = await store.search(q);
    if (mine !== asked) return;
    const terms = telling(q);
    const hit = n => {
      const s = srcById.get(n.source);
      return h('button.hit', { style: `--stock:${stock(s?.kind)}`, onclick: e => openNote(n.id, e.currentTarget) }, h('b', {}, n.address), h('span', {}, h('strong', {}, mark(n.title, terms)), h('small', {}, mark(excerpt(n.body, terms), terms))));
    };
    results.replaceChildren(...askBtn(q), ...found.map(hit));
    if (!found.length) results.append(h('div.empty', {}, h('p', {}, `Ninguna ficha habla de «${q}».`), h('button.solid', { onclick: () => compose({ title: q }) }, 'Escribir una')));
    if (q.length > 2 && brain?.semantic) setTimeout(async () => { // sin prisa: espera a que se deje de escribir
      if (mine !== asked) return;
      const near = await brain.similar(q).catch(() => []), had = new Set(found.map(n => n.id));
      const more = near.filter(x => !had.has(x.id) && store.byId.has(x.id)).slice(0, 6).map(x => hit(store.get(x.id)));
      if (mine !== asked || !more.length) return;
      results.querySelector('.empty')?.remove();
      results.append(h('h3.apart', {}, found.length ? 'También hablan de esto' : 'Con otras palabras'), ...more);
      if (!reduced()) more.forEach((c, i) => c.animate([{ transform: 'translateY(14px)', opacity: 0 }, {}], { duration: 260, delay: i * 40, easing: EASE, fill: 'backwards' }));
    }, 260);
    if (map.g) map.focus(found.length ? { set: found.map(n => map.at.get(n.id)).filter(i => i != null) } : null);
  }) });
  const askBtn = q => brain?.chat ? [h('button.asker', { onclick: () => openAsk({ openSheet, brain: () => brain, source: id => srcById.get(id), openNote, cited, question: q.split(/\s+/).length > 2 ? q : '' }) }, icon('ask'), h('span', {}, 'Pregunta a tu fichero', h('small', {}, q.split(/\s+/).length > 2 ? `«${q}»` : 'Responde solo con tus fichas')))] : [];
  const hint = () => h('p.hint', {}, wide ? 'Los resultados también se encienden en el mapa.' : brain?.semantic ? 'Busca palabras o describe la idea: también encuentra fichas que lo dicen de otra manera.' : 'Busca en títulos, ideas y citas. No hacen falta tildes.');
  const viewSearch = h('section.view.v-search', { ariaLabel: 'Buscar' }, h('label.find', {}, icon('search'), find), results);
  /** Parte el texto en trozos y marca los que empiezan por lo buscado. */
  function mark(text, terms) {
    return text.split(/([\p{L}\p{N}]+)/u).map((w, i) => i % 2 && terms.some(t => fold(w).startsWith(t)) ? h('mark', {}, w) : w);
  }
  function excerpt(body, terms) {
    const t = body.replace(/\[\[|\]\]/g, ''), at = Math.max(0, ...terms.map(w => fold(t).indexOf(w)));
    const from = at > 70 ? t.lastIndexOf(' ', at - 30) + 1 : 0;
    return (from ? '… ' : '') + t.slice(from, from + 130) + (t.length > from + 130 ? '…' : '');
  }

  // ------------------------------------------------------------- hojas
  /** Hoja que crece desde `from` y se cierra arrastrando, con Escape o con el gesto Atrás. */
  function openSheet(body, { from, stock: tone = STOCK.none, label, actions = [], foot = null, onClose } = {}) {
    const back = document.activeElement;
    const grip = h('div.grip', {}, h('button.icon', { ariaLabel: 'Cerrar', onclick: () => close() }, icon('close')), h('span.bar'), h('span.acts', {}, actions));
    const sheet = h('div.sheet', { role: 'dialog', ariaModal: 'true', ariaLabel: label, tabIndex: -1, style: `--stock:${tone}` }, ...[grip, body, foot].filter(Boolean));
    const veil = h('div.veil', { onclick: () => close() });
    const box = h('div.overlay', {}, veil, sheet);
    pane.append(box);
    const H = () => sheet.offsetHeight;
    const y = new Spring(0, v => { sheet.style.transform = v ? `translate3d(0,${v.toFixed(1)}px,0)` : ''; veil.style.opacity = Math.max(0, 1 - Math.max(0, v) / H()).toFixed(3); }, { stiffness: 260, damping: 30 });
    y.eps = 0.3;
    if (!reduced()) {
      const a = from?.isConnected && from.getBoundingClientRect(), b = sheet.getBoundingClientRect();
      if (a && a.width) {
        const k = a.width / b.width;
        sheet.style.transformOrigin = '0 0';
        sheet.animate([{ transform: `translate3d(${a.left - b.left}px,${a.top - b.top}px,0) scale(${k})`, opacity: 0.2 }, { opacity: 1, offset: 0.3 }, { transform: 'none', opacity: 1 }], { duration: 400, easing: EASE });
        veil.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 300 });
      } else { y.set(H()); y.to(0); }
    }
    let closed = false, watcher = null;
    const entry = { close, sheet };
    async function close(opt = {}) {
      if (closed) return;
      closed = true;
      onClose?.();
      watcher?.destroy();
      overlays.splice(overlays.indexOf(entry), 1);
      shield();
      box.style.pointerEvents = 'none';
      await (opt.fly ? opt.fly(sheet, veil) : y.to(H() + 30, { velocity: opt.velocity ?? 0, stiffness: 240, damping: 31 }));
      box.remove();
      if (back?.isConnected) back.focus({ preventScroll: true });
    }
    // En Android, CloseWatcher convierte el gesto Atrás en «cerrar esta hoja».
    if ('CloseWatcher' in window) { try { watcher = new CloseWatcher(); watcher.onclose = () => close(); } catch { watcher = null; } }
    if (!watcher) sheet.addEventListener('keydown', e => { if (e.key === 'Escape') { e.stopPropagation(); close(); } });
    let y0 = null, v;
    grip.addEventListener('pointerdown', e => { if (e.target.closest('button')) return; y0 = e.clientY - y.value; v = tracker(); grip.setPointerCapture(e.pointerId); });
    grip.addEventListener('pointermove', e => { if (y0 == null) return; const d = e.clientY - y0; v.add(e.clientY); y.set(d > 0 ? d : d * 0.15); });
    const end = () => { if (y0 == null) return; y0 = null; const vel = v.velocity(); if (y.value > H() * 0.3 || vel > 700) close({ velocity: vel }); else y.to(0, { velocity: vel }); };
    grip.addEventListener('pointerup', end); grip.addEventListener('pointercancel', end);
    overlays.push(entry);
    shield();
    sheet.focus({ preventScroll: true });
    return entry;
  }
  /** Solo la hoja de arriba recibe foco. */
  function shield() {
    views.inert = nav.inert = overlays.length > 0;
    overlays.forEach((o, i) => { o.sheet.inert = i < overlays.length - 1; });
  }
  async function closeAll() { await Promise.all([...overlays].reverse().map(o => o.close())); }

  // ------------------------------------------------------------- ficha
  const openNote = guard(async (id, from) => {
    const v = await store.note(id), n = v.note, s = srcById.get(n.source);
    const refs = new Map([...v.links, ...v.backlinks].map(r => [fold(r.title), r]));
    const text = h('div.text');
    for (const par of n.body.split(/\n{2,}/)) text.append(h('p', {}, par.split(/(\[\[[^[\]\n]+\]\])/).map(t => {
      if (!t.startsWith('[[')) return t;
      const title = t.slice(2, -2).trim(), r = refs.get(fold(title));
      return r ? h('button.wiki', { onclick: e => openNote(r.id, e.currentTarget) }, title) : h('button.wiki.missing', { title: 'Aún no existe: tócala para escribirla', onclick: () => compose({ title }) }, title);
    })));
    const chip = (r, extra) => h('button.chip', { style: `--stock:${stock(r.kind)}`, onclick: e => openNote(r.id, e.currentTarget) }, h('b', {}, r.address), h('span', {}, r.title, extra && h('small', {}, extra)));
    const group = (title, list) => list.length ? h('section', {}, h('h4', {}, title), list) : null;
    const related = v.related.map(r => {
      const why = r.alike && !r.terms.length ? 'Hablan de lo mismo' : r.terms.length ? `Comparten ${r.terms.join(', ')}` : plural(r.common, 'conexión en común', 'conexiones en común');
      const row = h('div.maybe', {}, chip(r, why), h('button.line', { onclick: guard(async () => {
        await store.update(n.id, { ...n, body: `${n.body}${n.body ? '\n\n' : ''}Ver [[${r.title}]].` });
        row.classList.add('tied');
        await row.animate([{ transform: 'none', opacity: 1 }, { transform: 'scale(.96) translateY(-14px)', opacity: 0 }], { duration: reduced() ? 0 : 260, easing: 'ease-in' }).finished;
        toast(`Enlazada con «${r.title}»`);
        await changed();
        me.close({ fly: async () => {} });
        openNote(n.id);
      }) }, 'Enlazar'));
      return row;
    });
    const body = h('div.sheet-body.note', {},
      h('div.addr', {}, n.address), h('h2', {}, n.title), h('div.rule'),
      n.quote && h('blockquote', {}, n.quote), text,
      s && h('button.from', { onclick: e => openSource(s, e.currentTarget) }, icon(s.kind), h('span', {}, h('b', {}, s.title), s.author && `, ${s.author}`), h('span.at', {}, where(n, s))),
      group('Enlaza con', v.links.map(r => chip(r))), group('La mencionan', v.backlinks.map(r => chip(r))), group('Podría conectar con', related), group('Salió de', desk.origins(n.id)),
      h('div.row', {},
        h('button.solid', { onclick: () => compose({ parent: n }) }, 'Continuar la idea'),
        map.ok && h('button.line', { onclick: guard(async () => { await closeAll(); if (graphStale || !map.g) await loadGraph(false); go('map'); pickNode(map.at.get(n.id)); }) }, 'Ver en el mapa')));
    let sure = false;
    const del = h('button.icon', { ariaLabel: 'Borrar ficha', onclick: guard(async () => {
      if (!sure) { sure = true; del.classList.add('sure'); del.replaceChildren('¿Borrar?'); setTimeout(() => { sure = false; del.classList.remove('sure'); del.replaceChildren(icon('trash')); }, 3000); return; }
      const back = await store.remove(n.id);
      await closeAll();
      toast(back ? 'Ficha borrada. Sus borradores vuelven a la mesa' : 'Ficha borrada');
      await changed(); await deal(Math.max(0, Math.min(drawer.near ?? 0, stats.notes - 1)));
    }) }, icon('trash'));
    const me = openSheet(body, { from, stock: stock(s?.kind), label: n.title, actions: [h('button.icon', { ariaLabel: 'Editar ficha', onclick: () => compose({ edit: n, reopen: me }) }, icon('edit')), del] });
  });

  // ------------------------------------------------------------- escribir
  /** `drafts`: borradores de los que sale la ficha; entonces, en vez de volver al cajón, avisa a `then(id)`. */
  function compose({ source = null, parent = null, title = '', edit = null, reopen = null, drafts = null, then = null } = {}) {
    let src = edit ? edit.source : source ?? parent?.source ?? drafts?.[0].source ?? null;
    const gather = k => drafts?.map(d => d[k]).filter(Boolean).join('\n\n') ?? '';
    const f = {
      title: h('input', { id: 'zn-title', value: edit?.title ?? title, placeholder: 'Una idea, en una frase', autocomplete: 'off', maxLength: 160 }),
      body: h('textarea', { id: 'zn-body', value: edit?.body ?? gather('text'), rows: 5, placeholder: 'Con tus palabras. Escribe [[ para enlazar otra ficha.' }),
      quote: h('textarea', { id: 'zn-quote', value: edit?.quote ?? gather('quote'), rows: 2, placeholder: 'Opcional: el fragmento exacto' }),
      at: h('input', { id: 'zn-at', autocomplete: 'off' }),
    };
    const row = h('div.picker', { role: 'group', ariaLabel: 'Fuente' }), atLabel = h('label', { htmlFor: 'zn-at' });
    const atBox = h('div.field.at', {}, atLabel, f.at);
    const drawPicker = () => {
      const s = srcById.get(src);
      row.replaceChildren(
        h('button', { type: 'button', ariaPressed: String(src == null), style: `--stock:${STOCK.none}`, onclick: () => { src = null; drawPicker(); } }, 'Idea propia'),
        ...sources.slice(0, 40).sort((a, b) => (b.id === src) - (a.id === src)).map(x => h('button', { type: 'button', ariaPressed: String(src === x.id), style: `--stock:${stock(x.kind)}`, onclick: () => { src = x.id; drawPicker(); } }, icon(x.kind), x.title)),
        h('button', { type: 'button', className: 'add', onclick: () => editSource(id => { src = id; drawPicker(); }) }, icon('plus'), 'Fuente'));
      row.scrollLeft = 0;
      atBox.hidden = !s;
      if (s) dressLocator(atLabel, f.at, s);
      form.style.setProperty('--stock', stock(s?.kind));
    };
    const locator = () => readLocator(f.at.value, srcById.get(src));
    const ideas = h('div.ideas', { ariaLive: 'polite' });
    let timer, run = 0;
    const insert = (t, from, to) => { f.body.setRangeText(t, from, to, 'end'); f.body.focus(); think(); };
    const think = () => { clearTimeout(timer); timer = setTimeout(guard(async () => {
      const mine = ++run, before = f.body.value.slice(0, f.body.selectionEnd), open = before.match(/\[\[([^\]\n]*)$/);
      let list, label;
      if (open) { // completar un [[enlace a medias
        list = open[1].trim() ? (await store.search(open[1])).slice(0, 4).map(n => ({ ...n, kind: srcById.get(n.source)?.kind })) : (await store.notes({ limit: 4 })).map(n => ({ ...n, kind: srcById.get(n.source)?.kind }));
        label = 'Enlazar con';
      } else {
        const t = `${f.title.value} ${f.body.value}`;
        list = t.trim().length > 8 ? await store.suggest(t, edit?.id) : [];
        if (t.trim().length > 14 && brain?.semantic) {
          const near = await brain.similar(t).catch(() => []), linked = new Set([...f.body.value.matchAll(/\[\[([^\]]+)\]\]/g)].map(m => fold(m[1])));
          const alike = near.filter(x => store.byId.has(x.id)).slice(0, 4).map(x => ({ ...store.ref(store.get(x.id)), alike: x.score })).filter(x => !linked.has(fold(x.title)));
          list = [...alike, ...list.filter(x => !alike.some(a => a.id === x.id))].slice(0, 5);
        }
        label = 'Esto te suena de';
      }
      list = list.filter(r => r.id !== edit?.id);
      if (mine !== run) return;
      const had = new Set([...ideas.querySelectorAll('.chip')].map(c => c.dataset.id));
      ideas.replaceChildren(...(list.length ? [h('h4', {}, label), ...list.map(r => h('button.chip', { type: 'button', data: { id: r.id }, style: `--stock:${stock(r.kind)}`, onclick: () => {
        const end = f.body.selectionEnd;
        if (open) insert(`[[${r.title}]]`, end - open[0].length, end);
        else insert(`${f.body.value && !/\s$/.test(f.body.value) ? ' ' : ''}[[${r.title}]]`, f.body.value.length, f.body.value.length);
      } }, h('b', {}, r.address), h('span', {}, r.title, r.terms?.length ? h('small', {}, `Comparten ${r.terms.join(', ')}`) : r.alike ? h('small', {}, 'Habla de lo mismo') : null)))] : []));
      if (!reduced()) [...ideas.querySelectorAll('.chip')].filter(c => !had.has(c.dataset.id)).forEach((c, i) => c.animate([{ transform: 'translateY(12px)', opacity: 0 }, {}], { duration: 260, delay: i * 40, easing: EASE, fill: 'backwards' }));
    }), 180); };
    f.title.addEventListener('input', think); f.body.addEventListener('input', think);

    const save = h('button.solid.wide', { type: 'submit' }, edit ? 'Guardar cambios' : 'Archivar ficha');
    const form = h('form.sheet-body.compose', { onsubmit: e => { e.preventDefault(); submit(); } },
      drafts && h('p.by', {}, drafts.length > 1 ? `Sale de ${drafts.length} borradores. Quédate con una sola idea, dicha con tus palabras.` : 'Sale de un borrador. Una sola idea, dicha con tus palabras.'),
      parent && h('p.by', {}, `Continúa ${parent.address}, «${parent.title}»`),
      h('div.field', {}, h('label', { htmlFor: 'zn-title' }, 'Título'), f.title), row, atBox,
      h('div.field', {}, h('label', { htmlFor: 'zn-body' }, 'Tu idea'), f.body), ideas,
      h('div.field', {}, h('div.split', {}, h('label', { htmlFor: 'zn-quote' }, 'Cita'), h('button.quiet', { type: 'button', onclick: () => quoteFromPhoto({ openSheet }, brain, t => { f.quote.value = [f.quote.value.trim(), t].filter(Boolean).join('\n'); }) }, icon('camera'), 'Desde una foto')), f.quote), save,
      !edit && !drafts && h('button.line.wide', { type: 'button', onclick: guard(async () => {
        await store.saveDraft({ source: src, locator: locator(), text: [f.title.value.trim(), f.body.value.trim()].filter(Boolean).join('\n'), quote: f.quote.value });
        await changed(); sheet.close(); toast('Guardado en borradores');
      }) }, 'Dejarlo en borradores'));
    drawPicker();
    f.at.value = showLocator(edit?.locator ?? drafts?.find(d => d.locator != null)?.locator, srcById.get(src));
    const sheet = openSheet(form, { label: edit ? 'Editar ficha' : 'Nueva ficha' });
    f.title.focus({ preventScroll: true });
    if (title || parent || edit || drafts) think();

    const submit = guard(async () => {
      save.disabled = true;
      try {
        const d = { title: f.title.value, body: f.body.value, quote: f.quote.value, source: src, locator: locator(), parent: parent?.id ?? null };
        if (edit) {
          await store.update(edit.id, d);
          await Promise.all([sheet.close(), reopen?.close({ fly: async () => {} })]);
          await changed(); await drawer.reset(inDrawer(), { at: drawer.near ?? 0 });
          toast('Cambios guardados');
          return void openNote(edit.id);
        }
        const { id } = await store.create(d);
        if (drafts) { await sheet.close(); await then(id); await drawer.reset(inDrawer()); return; }
        filter.clear(); opened = null;
        go('drawer');
        for (const o of [...overlays]) if (o !== sheet) o.close({ fly: async () => {} });
        await changed();
        await drawer.reset(inDrawer());
        // La hoja encoge hasta el tamaño de una ficha y cae dentro del cajón.
        const target = drawer.front()?.el;
        await sheet.close({ fly: async (el, veil) => {
          if (!target || reduced()) return;
          target.style.visibility = 'hidden';
          const a = el.getBoundingClientRect(), b = target.getBoundingClientRect(), k = b.width / a.width;
          veil.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 380, fill: 'forwards' });
          el.style.transformOrigin = '0 0';
          form.animate([{ opacity: 1 }, { opacity: 0 }], { duration: 200, fill: 'forwards' });
          await el.animate([{ transform: 'none', opacity: 1 }, { transform: `translate3d(${b.left - a.left}px,${b.top - a.top - 70}px,0) scale(${k})`, opacity: 1, offset: 0.7 }, { transform: `translate3d(${b.left - a.left}px,${b.top - a.top}px,0) scale(${k})`, opacity: 0 }], { duration: 460, easing: 'cubic-bezier(.4,0,.2,1)', fill: 'forwards' }).finished;
          target.style.visibility = '';
          target.animate([{ transform: 'translate3d(0,-16px,0)' }, { transform: 'translate3d(0,5px,0)', offset: 0.55 }, { transform: 'none' }], { duration: 300, easing: 'ease-out' });
        } });
        toast(`Archivada como ${drawer.items[0]?.address ?? 'nueva ficha'}`);
      } finally { save.disabled = false; }
    });
  }

  /** Alta o edición de una fuente, con portada opcional. */
  function editSource(then, edit = null, reopen = null) {
    let k = edit?.kind ?? 'book', art = edit?.cover ?? '', fresh = null;
    const title = h('input', { id: 'zn-stitle', autocomplete: 'off', value: edit?.title ?? '' }), author = h('input', { id: 'zn-sauthor', autocomplete: 'off', value: edit?.author ?? '' });
    const extent = h('input', { id: 'zn-sextent', inputMode: 'numeric', autocomplete: 'off', value: edit?.extent ? (KINDS[k].timed ? Math.round(edit.extent / 60) : edit.extent) : '' });
    const label = h('label', { htmlFor: 'zn-sextent' }), kinds = h('div.picker', { role: 'group', ariaLabel: 'Tipo' });
    const draw = () => {
      kinds.replaceChildren(...KIND_LIST.map(x => h('button', { type: 'button', ariaPressed: String(x === k), style: `--stock:${stock(x)}`, onclick: () => { k = x; draw(); } }, icon(x), KINDS[x].one)));
      label.textContent = KINDS[k].timed ? 'Duración en minutos' : 'Páginas';
    };
    draw();
    const file = h('input', { type: 'file', accept: 'image/*', hidden: true, onchange: guard(async () => { const f = file.files[0]; file.value = ''; if (f) { fresh = await cover(f); drawArt(); } }) });
    const artBox = h('div.art-pick');
    const drawArt = async () => {
      const url = fresh ? URL.createObjectURL(fresh) : art && await store.imageUrl(art);
      artBox.replaceChildren(url ? h('img.cover', { src: url, alt: 'Portada' }) : '', h('button.line', { type: 'button', onclick: () => file.click() }, icon('camera'), url ? 'Cambiar imagen' : 'Poner una imagen'),
        url ? h('button.line', { type: 'button', onclick: () => { fresh = null; art = ''; drawArt(); } }, 'Quitar') : '', file);
    };
    drawArt();
    const form = h('form.sheet-body.compose', { onsubmit: e => { e.preventDefault(); guard(async () => {
      const n = extent.value.trim();
      if (n && !/^\d{1,6}$/.test(n)) throw new Error(`${label.textContent}: escribe un número`);
      if (!title.value.trim()) throw new Error('La fuente necesita un título');
      if (fresh) art = await store.saveImage(fresh);
      const { id } = await store.saveSource({ id: edit?.id, kind: k, title: title.value, author: author.value, cover: art, extent: (+n || 0) * (KINDS[k].timed ? 60 : 1) });
      await changed(); drawSources();
      me.close(); reopen?.close({ fly: async () => {} });
      if (edit) { await drawer.reset(inDrawer(), { at: drawer.near ?? 0 }); openSource(srcById.get(id)); }
      toast(edit ? 'Cambios guardados' : 'Fuente añadida');
      then?.(id);
    })(); } }, h('h2', {}, edit ? 'Editar fuente' : 'Nueva fuente'), kinds,
      h('div.field', {}, h('label', { htmlFor: 'zn-stitle' }, 'Título'), title), h('div.field', {}, h('label', { htmlFor: 'zn-sauthor' }, 'Autoría o canal'), author), h('div.field', {}, label, extent), artBox,
      h('button.solid.wide', { type: 'submit' }, edit ? 'Guardar cambios' : 'Añadir fuente'));
    let sure = false;
    const del = edit && h('button.icon', { ariaLabel: 'Borrar fuente', onclick: guard(async () => {
      if (!sure) { sure = true; del.classList.add('sure'); del.replaceChildren('¿Borrar?'); setTimeout(() => { sure = false; del.classList.remove('sure'); del.replaceChildren(icon('trash')); }, 3000); return; }
      await store.removeSource(edit.id);
      await closeAll(); await changed(); drawSources(); await deal();
      toast('Fuente borrada. Sus fichas se quedan como ideas propias');
    }) }, icon('trash'));
    const me = openSheet(form, { label: edit ? 'Editar fuente' : 'Nueva fuente', actions: del ? [del] : [] });
    if (!edit) title.focus({ preventScroll: true });
  }

  // ------------------------------------------------------------- este dispositivo
  const apiFor = c => new Api(c.link ? { url: `vínculo:${c.link}`, send: secure?.send ?? (() => Promise.reject(new TypeError('sin vínculo'))) } : c), own = typeof device === 'string' ? new Api({ url: device }, 'los modelos de este equipo') : device;
  let drawSettings = null;
  const news = guard(async () => { await changed(); await drawer.reset(inDrawer(), { at: drawer.near ?? 0 }); });
  /** Arranca y para solo lo que toca: cambiar los modelos no corta la sincronización, ni al revés. */
  function link() {
    const { server } = config, syncs = !!server && config.sync, key = syncs ? JSON.stringify(server) : '';
    if (key !== (sync?.key ?? '')) {
      sync?.stop();
      sync = syncs ? Object.assign(new Sync(store, apiFor(server), info => { if (serverBtn) serverBtn.dataset.state = info.state; drawSettings?.(); }, news), { key }) : null;
      if (serverBtn && !sync) delete serverBtn.dataset.state;
    }
    const place = config.models === 'device' && own ? 'device' : config.models === 'server' && server ? 'server' : null;
    const think = place ? JSON.stringify([place, place === 'server' && [server, syncs]]) : '';
    if (think !== (brain?.key ?? '')) {
      brain?.stop();
      brain = place ? Object.assign(new Brain(store, place === 'device' ? own : apiFor(server), { place, shared: place === 'server' && syncs }, () => drawSettings?.(), guard(async () => { graphStale = true; if (wide || route === 'map') await loadGraph(false); })), { key: think }) : null;
      // Sin modelos no queda nada de lo que calcularon otros.
      if (!brain && store.meta.has('meaning')) guard(async () => { await store.commit([['meta', 'meaning', true]], { quiet: true }); graphStale = true; if (wide || route === 'map') await loadGraph(false); })();
    }
    drawSettings?.();
  }
  function settings() {
    drawSettings = openSettings({ notice, openSheet, toast, guard, apiFor, link: secure, get: () => config, state: () => ({ sync, brain, waiting: store.waiting, device: own }), set: patch => { config = { ...config, ...patch }; onConfig(config); link(); } });
  }
  const cited = citer((id, from) => openNote(id, from));
  const desk = makeDesk({ store, openSheet, toast, guard, compose, changed, cited, source: id => srcById.get(id) ?? null, brain: () => brain, openNote });

  // ------------------------------------------------------------- estructura
  const VIEWS = { drawer: viewDrawer, map: viewMap, sources: viewSources, search: viewSearch };
  const ORDER = ['drawer', 'map', 'sources', 'search'];
  const views = h('div.views', {}, viewDrawer, viewSources, viewSearch);
  const navBtn = (r, name, ic) => h('button', { data: { r }, onclick: () => { if (r === route && r === 'drawer') drawer.jump(0); go(r); } }, icon(ic), h('span', {}, name));
  const nav = h('nav', { ariaLabel: 'Secciones' }, navBtn('drawer', 'Fichero', 'drawer'), navBtn('map', 'Mapa', 'map'),
    h('button.new', { ariaLabel: 'Nueva ficha', onclick: () => compose({ source: null }) }, icon('plus')), navBtn('sources', 'Fuentes', 'shelf'), navBtn('search', 'Buscar', 'search'));
  const pane = h('div.pane', {}, views, nav, toastBox), side = h('div.side');
  root.append(pane, side);

  function go(r) {
    if (wide && r === 'map') r = route === 'map' ? 'drawer' : route;
    const from = route;
    route = r;
    for (const [k, v] of Object.entries(VIEWS)) if (!(wide && k === 'map')) { v.classList.toggle('on', k === r); v.inert = k !== r; }
    for (const b of nav.children) if (b.dataset.r) b.dataset.r === r ? b.setAttribute('aria-current', 'page') : b.removeAttribute('aria-current');
    if (from !== r && !reduced()) VIEWS[r].animate([{ transform: `translate3d(${Math.sign(ORDER.indexOf(r) - ORDER.indexOf(from)) * 28}px,0,0)`, opacity: 0 }, { transform: 'none', opacity: 1 }], { duration: 240, easing: EASE });
    map.setVisible(wide || r === 'map');
    if ((wide || r === 'map') && (graphStale || !map.g)) guard(loadGraph)(!map.g);
    if (r === 'search' && from !== r) { if (!find.value) results.replaceChildren(...askBtn(''), hint()); find.focus({ preventScroll: true }); }
    if (r === 'sources') drawSources();
  }

  const sizer = new ResizeObserver(() => {
    const w = root.clientWidth >= 860;
    if (w === wide && viewMap.isConnected) return;
    wide = w;
    root.classList.toggle('wide', w);
    if (w) { side.append(viewMap); viewMap.classList.add('on'); viewMap.inert = false; map.pad = { top: 90, bottom: 40 }; }
    else { views.append(viewMap); map.pad = { top: 120, bottom: 110 }; }
    go(route);
  });
  sizer.observe(root);

  async function refresh() {
    [sources, stats] = await Promise.all([store.sources(), store.stats()]);
    srcById = new Map(sources.map(s => [s.id, s]));
    drawTabs();
  }
  /** Tras cualquier cambio: recuentos nuevos y el mapa, si se ve, se reacomoda. */
  async function changed() {
    await refresh();
    graphStale = true;
    if (wide || route === 'map') await loadGraph(false);
    if (route === 'sources') drawSources();
  }

  const ready = guard(async () => { await refresh(); await deal(); link(); })();
  return { ready, map, drawer, store, desk, get sync() { return sync; }, get brain() { return brain; }, get config() { return config; }, destroy() { dead = true; sync?.stop(); brain?.stop(); sizer.disconnect(); drawer.destroy(); map.destroy(); root.remove(); } };
}
