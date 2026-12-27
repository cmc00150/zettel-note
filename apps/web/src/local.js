// El fichero, guardado en este dispositivo (IndexedDB). Es la única fuente de
// verdad de la app: funciona sin servidor ni conexión. `sync.js` lo pone de
// acuerdo con los demás dispositivos cuando hay servidor.

import { fold, KIND_LIST, NO_KIND } from './kinds.js';
import { force, grouped } from './layout.js';

const STORES = ['notes', 'sources', 'graves', 'blobs', 'meta', 'drafts', 'vectors'];
const NOTE = ['address', 'title', 'body', 'quote', 'source', 'locator', 'parent', 'created', 'updated'];
/** Un borrador está por procesar, ya es ficha, o se queda como nota de lectura. Mismos números que crates/core/src/sync.rs. */
export const OPEN = 0, CARD = 1, KEPT = 2;
const DRAFT = ['source', 'locator', 'text', 'quote', 'image', 'state', 'note', 'created', 'updated'];
const SOURCE = ['kind', 'title', 'author', 'extent', 'cover', 'updated'];

export const newId = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), b => b.toString(16).padStart(2, '0')).join('');
const linksIn = body => [...body.matchAll(/\[\[([^[\]\n]+)\]\]/g)].map(m => fold(m[1]));
const STOP = new Set('para como pero porque cuando donde desde hasta entre sobre este esta esto estos estas todo toda todos todas cada otro otra otros otras mismo misma mucho mucha muchos muchas menos algo nada quien cual sino tambien solo aunque siempre nunca tiene tienen que con los las del una uno por son ser han hay mis tus sus sin mas muy dice dicen decir ficha fichas nota notas puede pueden hace antes despues mejor vale igual'.split(' '));
const split = t => fold(t).split(/[^\p{L}\p{N}]+/u).filter(Boolean);
/** Las palabras de una búsqueda que distinguen algo; «de» o «para» solo cuentan si no hay otra cosa. */
export const telling = q => { const all = split(q), good = all.filter(w => (w.length > 2 || /\d/.test(w)) && !STOP.has(w)); return good.length ? good : all; };
const pick = (o, keys) => Object.fromEntries(keys.map(k => [k, o[k] ?? null]));
const add = (map, k, v) => { const s = map.get(k); s ? s.add(v) : map.set(k, new Set([v])); };
const drop = (map, k, v) => { const s = map.get(k); if (s?.delete(v) && !s.size) map.delete(k); };

function openDb(name) {
  return new Promise((ok, no) => {
    const r = indexedDB.open(name, 2);
    r.onupgradeneeded = () => STORES.filter(s => !r.result.objectStoreNames.contains(s)).forEach(s => r.result.createObjectStore(s, { keyPath: 'id' }));
    r.onsuccess = () => { r.result.onversionchange = () => r.result.close(); ok(r.result); }; // otra pestaña trae una versión nueva
    r.onerror = () => no(r.error);
  });
}
const all = (db, store) => new Promise((ok, no) => { const r = db.transaction(store).objectStore(store).getAll(); r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); });

export class LocalStore {
  static async open(name = 'zettel-note') {
    const s = new LocalStore();
    s.name = name;
    try {
      s.db = await openDb(name);
      const [notes, sources, graves, meta, drafts] = await Promise.all(['notes', 'sources', 'graves', 'meta', 'drafts'].map(x => all(s.db, x)));
      sources.forEach(x => s.sourcesById.set(x.id, x));
      notes.forEach(n => s.index(n));
      drafts.forEach(d => s.drafts.set(d.id, d));
      graves.forEach(g => s.graves.set(g.id, g));
      meta.forEach(m => s.meta.set(m.id, m));
      for (const r of [...notes, ...sources, ...drafts]) s.stamp = Math.max(s.stamp, r.dirty || 0);
      navigator.storage?.persist?.(); // que el sistema no lo borre si falta espacio
      s.tidy().catch(() => {});
      s.channel = new BroadcastChannel(name);
      s.channel.onmessage = e => s.reload(e.data);
    } catch (e) { console.warn('Sin almacenamiento: las fichas durarán lo que esta página', e); s.db = null; }
    return s;
  }

  constructor() {
    this.byId = new Map(); this.sourcesById = new Map(); this.drafts = new Map(); this.graves = new Map(); this.meta = new Map(); this.images = new Map();
    this.titles = new Map(); // título plegado → ficha
    this.refs_ = new Map();  // título plegado → quién lo enlaza, exista o no
    this.kids = new Map(); this.words = new Map(); this.bags = new Map();
    this.stamp = 0; this.version = 0; this.listeners = new Set();
  }

  // ---------------------------------------------------------------- índices
  index(n) {
    const old = this.byId.get(n.id);
    if (old) this.unindex(old);
    this.byId.set(n.id, n);
    this.titles.set(fold(n.title), n);
    for (const t of linksIn(n.body)) add(this.refs_, t, n.id);
    if (n.parent) add(this.kids, n.parent, n.id);
    const bag = new Set(split(`${n.title} ${n.body} ${n.quote}`));
    this.bags.set(n.id, bag);
    for (const w of bag) add(this.words, w, n.id);
  }
  unindex(n) {
    this.byId.delete(n.id);
    if (this.titles.get(fold(n.title)) === n) this.titles.delete(fold(n.title));
    for (const t of linksIn(n.body)) drop(this.refs_, t, n.id);
    if (n.parent) drop(this.kids, n.parent, n.id);
    for (const w of this.bags.get(n.id) ?? []) drop(this.words, w, n.id);
    this.bags.delete(n.id);
  }

  /** Guarda y avisa. `ops`: [almacén, valor] o [almacén, id, true] para borrar. */
  async commit(ops, { quiet = false } = {}) {
    for (const [store, v, gone] of ops) {
      const map = { notes: this.byId, sources: this.sourcesById, drafts: this.drafts, graves: this.graves, meta: this.meta }[store];
      if (store === 'notes') { gone ? this.byId.has(v) && this.unindex(this.byId.get(v)) : this.index(v); }
      else if (map) gone ? map.delete(v) : map.set(v.id, v);
    }
    this.version++;
    this.sorted = null;
    if (this.db) {
      await new Promise((ok, no) => {
        const tx = this.db.transaction([...new Set(ops.map(o => o[0]))], 'readwrite');
        for (const [store, v, gone] of ops) gone ? tx.objectStore(store).delete(v) : tx.objectStore(store).put(v);
        tx.oncomplete = ok;
        tx.onerror = tx.onabort = () => no(new Error(tx.error?.name === 'QuotaExceededError' ? 'No queda espacio en el dispositivo' : 'No se ha podido guardar en el dispositivo'));
      });
      this.channel?.postMessage(ops.filter(o => !['blobs', 'meta', 'vectors'].includes(o[0])).map(([s, v, gone]) => [s, gone ? v : v.id]));
    }
    if (!quiet) for (const f of this.listeners) f();
  }
  /** Otra pestaña ha guardado algo: se relee del disco. */
  async reload(keys) {
    if (!keys.length) return;
    const tx = this.db.transaction([...new Set(keys.map(k => k[0]))]);
    await Promise.all(keys.map(([s, id]) => new Promise(ok => {
      const r = tx.objectStore(s).get(id);
      r.onsuccess = () => {
        const v = r.result, map = { sources: this.sourcesById, drafts: this.drafts, graves: this.graves }[s];
        if (s === 'notes') { v ? this.index(v) : this.byId.has(id) && this.unindex(this.byId.get(id)); } else v ? map.set(id, v) : map.delete(id);
        ok();
      };
      r.onerror = ok;
    })));
    this.version++; this.sorted = null;
    for (const f of this.listeners) f();
  }
  onChange(f) { this.listeners.add(f); return () => this.listeners.delete(f); }
  dirty(rec) { return { ...rec, dirty: ++this.stamp }; }

  // ---------------------------------------------------------------- lectura
  get(id) { const n = this.byId.get(id); if (!n) throw new Error('Esta ficha ya no existe'); return n; }
  sourceOf(n) { return this.sourcesById.get(n.source) ?? null; }
  ref(n) { return { id: n.id, address: n.address, title: n.title, kind: this.sourceOf(n)?.kind ?? null }; }
  out(n) {
    const v = new Set(linksIn(n.body).map(t => this.titles.get(t)).filter(x => x && x !== n));
    const mother = this.byId.get(n.parent);
    if (mother) v.add(mother);
    return [...v];
  }
  back(n) {
    const ids = new Set([...(this.refs_.get(fold(n.title)) ?? []), ...(this.kids.get(n.id) ?? [])]);
    ids.delete(n.id);
    return [...ids].map(id => this.byId.get(id));
  }
  near(n) { return [...new Set([...this.out(n), ...this.back(n)])]; }
  get list() { return this.sorted ??= [...this.byId.values()].sort((a, b) => b.created - a.created || (a.id < b.id ? 1 : -1)); }

  async stats() { return { notes: this.byId.size }; }
  async sources() {
    const count = new Map();
    for (const n of this.byId.values()) count.set(n.source, (count.get(n.source) ?? 0) + 1);
    return [...this.sourcesById.values()].map(s => ({ ...s, notes: count.get(s.id) ?? 0 })).sort((a, b) => b.updated - a.updated);
  }
  /** `filter`: Map tipo → null (todo el tipo) o Set de fuentes. Se suman entre sí. */
  matching(filter) {
    if (!filter?.size) return this.list;
    return this.list.filter(n => { const s = this.sourceOf(n); return s && filter.has(s.kind) && (filter.get(s.kind)?.has(s.id) ?? true); });
  }
  async notes({ offset = 0, limit = 40, filter, source } = {}) {
    const v = source ? this.list.filter(n => n.source === source) : this.matching(filter);
    return v.slice(offset, offset + limit);
  }
  async note(id) {
    const n = this.get(id);
    return { note: n, links: this.out(n).map(x => this.ref(x)), backlinks: this.back(n).map(x => this.ref(x)), related: await this.suggest(`${n.title} ${n.body}`, id) };
  }
  async refs(ids) { return ids.flatMap(id => { const n = this.byId.get(id); return n ? [this.ref(n)] : []; }); }

  async search(q) {
    const terms = telling(q);
    if (!terms.length) return [];
    // Cada palabra vale por prefijo; el vocabulario es mucho más corto que las fichas.
    const hits = terms.map(t => { const s = new Set(); for (const [w, ids] of this.words) if (w.startsWith(t)) for (const id of ids) s.add(id); return s; });
    let ids = [...hits[0]].filter(id => hits.every(h => h.has(id)));
    if (!ids.length) ids = [...new Set(hits.flatMap(h => [...h]))];
    const score = n => terms.reduce((a, t) => a + (split(n.title).some(w => w.startsWith(t)) ? 4 : 0), 0);
    const out = ids.map(id => this.byId.get(id)).map(n => [score(n), n]).sort((a, b) => b[0] - a[0] || b[1].created - a[1].created).slice(0, 30).map(x => x[1]);
    const exact = [...this.byId.values()].find(n => n.address === q.trim());
    return exact ? [exact, ...out.filter(n => n !== exact)] : out;
  }

  /** Fichas que comparten palabras poco comunes, conexiones o, si hay un modelo que lo haya calculado, significado. */
  async suggest(text, id, k = 5) {
    const me = this.byId.get(id), linked = new Set([me, ...(me ? this.near(me) : []), ...linksIn(text).map(t => this.titles.get(t))]);
    const total = this.byId.size, found = new Map();
    const of = n => { let e = found.get(n); if (!e) found.set(n, e = { terms: [], common: 0, alike: 0, s: 0 }); return e; };
    for (const w of new Set(split(text))) {
      if (w.length < 4 || STOP.has(w)) continue;
      const ids = this.words.get(w), weight = ids && Math.log(1 + total / ids.size);
      if (!ids || weight < 1.6 || ids.size > 400) continue;
      for (const x of ids) { const e = of(this.byId.get(x)); e.terms.push([weight, w]); e.s += weight; }
    }
    if (me) {
      for (const m of this.near(me)) { const v = this.near(m); if (v.length < 200) for (const x of v) { const e = of(x); e.common++; e.s += 1.5; } }
      for (const [x, s] of this.alike(id)) if (this.byId.has(x)) { const e = of(this.byId.get(x)); e.alike = s; e.s += 9 * s; }
    }
    return [...found].filter(([n]) => !linked.has(n)).sort((a, b) => b[1].s - a[1].s).slice(0, k)
      .map(([n, e]) => ({ ...this.ref(n), common: e.common, alike: e.alike, terms: e.terms.sort((a, b) => b[0] - a[0]).slice(0, 3).map(x => x[1]) }));
  }
  /** Parecidas por significado, según el último cálculo. Sirve también sin conexión. */
  alike(id) {
    const m = this.meta.get('meaning');
    if (!m) return [];
    if (this.alikeOf !== m) {
      this.alikeOf = m; this.alikes = new Map();
      const put = (a, b, s) => { const v = this.alikes.get(a); v ? v.push([b, s]) : this.alikes.set(a, [[b, s]]); };
      for (let i = 0; i < m.pairs.length; i += 3) { const a = m.ids[m.pairs[i]], b = m.ids[m.pairs[i + 1]], s = m.pairs[i + 2] / 100; put(a, b, s); put(b, a, s); }
      for (const v of this.alikes.values()) v.sort((a, b) => b[1] - a[1]);
    }
    return this.alikes.get(id) ?? [];
  }
  get hasMeaning() { return (this.meta.get('meaning')?.pairs.length ?? 0) > 0; }

  async path(from, to) {
    const prev = new Map([[from, null]]), queue = [this.get(from)];
    for (const n of queue) {
      if (n.id === to) { const p = []; for (let i = to; i != null; i = prev.get(i)) p.unshift(this.ref(this.get(i))); return p; }
      for (const x of this.near(n)) if (!prev.has(x.id)) { prev.set(x.id, n.id); queue.push(x); }
    }
    return null;
  }

  // ---------------------------------------------------------------- escritura
  checkTitle(title, me) {
    title = (title ?? '').trim().replace(/\s+/g, ' ');
    if (!title) throw new Error('La ficha necesita un título');
    if (/\[\[|\]\]/.test(title)) throw new Error('El título no puede llevar corchetes dobles');
    const other = this.titles.get(fold(title));
    if (other && other.id !== me) throw new Error(`Ya hay una ficha titulada «${title}»`);
    return title;
  }
  // Mismas reglas que crates/core/src/address.rs
  address(parent) {
    if (!parent) { let top = 0; for (const n of this.byId.values()) top = Math.max(top, parseInt(n.address, 10) || 0); return String(top + 1); }
    const p = parent.address, letters = /\d$/.test(p), shape = letters ? /^[a-z]+$/ : /^\d+$/;
    let next = 0;
    for (const { address: a } of this.byId.values()) {
      const t = a.slice(p.length);
      if (a.startsWith(p) && shape.test(t)) next = Math.max(next, letters ? [...t].reduce((x, c) => x * 26 + c.charCodeAt(0) - 96, 0) : +t);
    }
    next++;
    if (!letters) return p + next;
    let s = '';
    while (next > 0) { next--; s = String.fromCharCode(97 + next % 26) + s; next = Math.floor(next / 26); }
    return p + s;
  }
  build(d, now) {
    return this.dirty({
      id: newId(), rev: 0, title: this.checkTitle(d.title), body: (d.body ?? '').trim(), quote: (d.quote ?? '').trim(), source: d.source ?? null, locator: d.locator ?? null,
      parent: d.parent ?? null, address: this.address(this.byId.get(d.parent)), created: now, updated: now,
    });
  }
  async create(d) { const n = this.build(d, Date.now()); await this.commit([['notes', n]]); return { id: n.id }; }
  async update(id, d) {
    const n = this.get(id), title = this.checkTitle(d.title, id), old = fold(n.title), now = Date.now(), ops = [];
    if (fold(title) !== old || title !== n.title) for (const x of this.back(n)) {
      const body = x.body.replace(/\[\[([^[\]\n]+)\]\]/g, (m, t) => fold(t) === old ? `[[${title}]]` : m);
      if (body !== x.body) ops.push(['notes', this.dirty({ ...x, body, updated: now })]);
    }
    ops.push(['notes', this.dirty({ ...n, title, body: (d.body ?? '').trim(), quote: (d.quote ?? '').trim(), source: d.source ?? null, locator: d.locator ?? null, updated: now })]);
    await this.commit(ops);
  }
  /** Lo que ya conocía el servidor deja una lápida, para que el borrado llegue a los demás. */
  grave(rec, store) { return [[store, rec.id, true], ...(rec.rev ? [['graves', { id: rec.id, rev: rec.rev, store }]] : [])]; }
  /** Al borrar una ficha, los borradores de los que salió vuelven a estar por procesar. */
  async remove(id) {
    const back = this.origins(id).map(d => ['drafts', this.dirty({ ...d, state: OPEN, note: null, updated: Date.now() })]);
    await this.commit([...this.grave(this.get(id), 'notes'), ...back]);
    return back.length;
  }

  // ---------------------------------------------------------------- borradores
  /** Los de una fuente (null = sin fuente, undefined = todos), por orden de lectura. */
  draftsOf(source, state = OPEN) {
    return [...this.drafts.values()].filter(d => d.state === state && (source === undefined || d.source === source))
      .sort((a, b) => (a.source === b.source ? (a.locator ?? 1e9) - (b.locator ?? 1e9) || a.created - b.created : a.created - b.created));
  }
  /** Borradores de los que salió una ficha. */
  origins(note) { return [...this.drafts.values()].filter(d => d.state === CARD && d.note === note).sort((a, b) => a.created - b.created); }
  /** La última página o minuto que se apuntó de una fuente: lo más probable es seguir por ahí. */
  lastPlace(source) {
    let best = null;
    for (const m of [this.byId, this.drafts]) for (const r of m.values()) if (r.source === source && r.locator != null && r.created > (best?.created ?? 0)) best = r;
    return best?.locator ?? null;
  }
  async saveDraft(d) {
    const old = this.drafts.get(d.id), now = Date.now(), text = (d.text ?? '').trim(), quote = (d.quote ?? '').trim();
    if (!text && !quote && !d.image) throw new Error('Escribe algo, saca una cita o guarda una foto');
    const rec = this.dirty({ state: OPEN, note: null, ...old, id: old?.id ?? newId(), rev: old?.rev ?? 0, source: d.source ?? null, locator: d.locator ?? null, text, quote, image: d.image ?? '', created: old?.created ?? now, updated: now });
    await this.commit([['drafts', rec]]);
    return rec;
  }
  async settleDrafts(list, state, note = null) { await this.commit(list.map(d => ['drafts', this.dirty({ ...this.drafts.get(d.id) ?? d, state, note, updated: Date.now() })])); }
  async removeDraft(d) { await this.commit(this.grave(d, 'drafts')); }
  /** Deshace un descarte, se haya sincronizado ya o no. */
  async restoreDraft(d) { await this.commit([['drafts', this.dirty({ ...d, updated: Date.now() })], ...(this.graves.has(d.id) ? [['graves', d.id, true]] : [])]); }

  async saveSource(s) {
    const title = s.title?.trim();
    if (!title) throw new Error('La fuente necesita un título');
    const old = this.sourcesById.get(s.id);
    const rec = this.dirty({ id: old?.id ?? newId(), rev: old?.rev ?? 0, kind: s.kind, title, author: s.author?.trim() ?? '', extent: s.extent ?? 0, cover: s.cover ?? '', updated: Date.now() });
    await this.commit([['sources', rec], ...(old?.cover && old.cover !== rec.cover ? [['blobs', old.cover, true]] : [])]);
    return { id: rec.id };
  }
  async removeSource(id) {
    const s = this.sourcesById.get(id), now = Date.now();
    await this.commit([
      ...this.list.filter(n => n.source === id).map(n => ['notes', this.dirty({ ...n, source: null, locator: null, updated: now })]),
      ...[...this.drafts.values()].filter(d => d.source === id).map(d => ['drafts', this.dirty({ ...d, source: null, locator: null, state: d.state === KEPT ? OPEN : d.state, updated: now })]),
      ...(s.cover ? [['blobs', s.cover, true]] : []), ...this.grave(s, 'sources')]);
  }

  // ---------------------------------------------------------------- imágenes
  /** Imágenes en uso: portadas y fotos de borradores. */
  pictures() { return [...[...this.sourcesById.values()].map(s => s.cover), ...[...this.drafts.values()].map(d => d.image)].filter(Boolean); }
  /** Al abrir se borran las que ya no usa nadie. */
  async tidy() {
    const keys = await new Promise((ok, no) => { const r = this.db.transaction('blobs').objectStore('blobs').getAllKeys(); r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); });
    const used = new Set(this.pictures()), gone = keys.filter(k => !used.has(k));
    if (gone.length) await this.commit(gone.map(k => ['blobs', k, true]), { quiet: true });
  }
  /** Vectores del índice propio de este dispositivo. */
  vectors() { return this.db ? all(this.db, 'vectors') : Promise.resolve([]); }
  async saveImage(blob, id = newId()) { this.images.set(id, blob); await this.commit([['blobs', { id, blob }]]); return id; }
  async image(id) {
    if (this.images.has(id)) return this.images.get(id);
    if (!this.db) return null;
    const r = await new Promise(ok => { const q = this.db.transaction('blobs').objectStore('blobs').get(id); q.onsuccess = () => ok(q.result?.blob ?? null); q.onerror = () => ok(null); });
    if (r) this.images.set(id, r);
    return r;
  }
  async imageUrl(id) {
    this.urls ??= new Map();
    if (!this.urls.has(id)) { const b = await this.image(id); if (!b) return null; this.urls.set(id, URL.createObjectURL(b)); }
    return this.urls.get(id);
  }

  // ---------------------------------------------------------------- mapa
  async place(job, ...args) {
    try {
      this.worker ??= new Worker(new URL('./layout.worker.js', import.meta.url), { type: 'module' });
      return await new Promise((ok, no) => {
        const id = newId(), hear = e => { if (e.data.id === id) { this.worker.removeEventListener('message', hear); ok(e.data.p); } };
        this.worker.addEventListener('message', hear);
        this.worker.addEventListener('error', no, { once: true });
        this.worker.postMessage({ id, job, args });
      });
    } catch { return job === 'force' ? force(...args) : grouped(...args); } // sin workers: aquí mismo
  }
  /** Mapa para pintar: posiciones por enlaces, por fuentes y, si las hay, por significado. */
  async graph() {
    const notes = [...this.byId.values()], n = notes.length, at = new Map(notes.map((x, i) => [x.id, i]));
    const edges = Uint32Array.from(notes.flatMap((x, i) => this.out(x).flatMap(y => [i, at.get(y.id)])));
    const m = this.meta.get('meaning'), pairs = [];
    if (m) for (let i = 0; i < m.pairs.length; i += 3) { const a = at.get(m.ids[m.pairs[i]]), b = at.get(m.ids[m.pairs[i + 1]]); if (a != null && b != null) pairs.push(a, b); }
    const alike = Uint32Array.from(pairs);
    const deg = new Float32Array(n);
    edges.forEach(i => deg[i]++);
    const top = Math.max(1, ...deg.slice(0, 5000), ...deg.slice(5000)), weight = Uint8Array.from(deg, d => d / top * 255);
    const mark = e => { let x = 7; for (const v of e) x = Math.imul(x ^ v, 0x01000193); return `${e.length}:${x >>> 0}`; };
    const lay = async (key, e) => {
      const old = this.meta.get(key), was = new Map(old?.ids.map((id, i) => [id, i]));
      const warm = old && Float32Array.from({ length: n * 2 }, (_, j) => { const i = was.get(notes[j >> 1].id); return i == null ? NaN : old.p[i * 2 + (j & 1)]; });
      const same = old && old.edges === mark(e) && old.ids.length === n && !warm.some(Number.isNaN);
      const p = same ? warm : await this.place('force', n, e, weight, warm);
      if (!same) await this.commit([['meta', { id: key, ids: notes.map(x => x.id), p: p.slice(), edges: mark(e) }]], { quiet: true });
      return p;
    };
    const views = { ideas: await lay('map4:ideas', edges), sources: await this.place('grouped', notes.map(x => this.sourceOf(x)?.id ?? ''), weight) };
    if (alike.length) views.meaning = await lay('map4:meaning', alike);
    return {
      n, edges, alike, views, ids: notes.map(x => x.id), weight,
      kind: Uint8Array.from(notes, x => { const k = KIND_LIST.indexOf(this.sourceOf(x)?.kind); return k < 0 ? NO_KIND : k; }),
    };
  }

  // ---------------------------------------------------------------- sincronización
  pending(limit = 200) {
    const take = (map, keys) => [...map.values()].filter(r => r.dirty).slice(0, limit).map(r => ({ id: r.id, rev: r.rev, dirty: r.dirty, ...pick(r, keys) }));
    const graves = [...this.graves.values()].slice(0, limit), dead = s => graves.filter(g => g.store === s).map(({ id, rev }) => ({ id, rev, deleted: true }));
    return { sources: [...take(this.sourcesById, SOURCE), ...dead('sources')], notes: [...take(this.byId, NOTE), ...dead('notes')], drafts: [...take(this.drafts, DRAFT), ...dead('drafts')] };
  }
  get waiting() { let c = this.graves.size; for (const m of [this.byId, this.sourcesById, this.drafts]) for (const r of m.values()) if (r.dirty) c++; return c; }

  /** Aplica lo que devuelve el servidor tras subir `sent`. Lo editado mientras tanto no se toca. */
  async settle(sent, reply) {
    const ops = [];
    for (const [store, map, keys] of [['sources', this.sourcesById, SOURCE], ['notes', this.byId, NOTE], ['drafts', this.drafts, DRAFT]]) {
      const mine = new Map(sent[store].map(r => [r.id, r]));
      const came = new Set();
      for (const r of reply[store] ?? []) {
        came.add(r.id);
        const local = map.get(r.id), out = mine.get(r.id);
        if (local?.dirty && local.dirty !== out?.dirty) {
          // Editada en este rato. Si lo recibido es nuestro propio eco, la base avanza; si no, el servidor verá el conflicto.
          if (out && !r.deleted && keys.every(k => (r[k] ?? null) === (out[k] ?? null))) ops.push([store, { ...local, rev: r.rev }]);
          continue;
        }
        if (this.graves.has(r.id)) ops.push(['graves', r.id, true]);
        if (r.deleted) { if (local) ops.push([store, r.id, true]); }
        else ops.push([store, { id: r.id, rev: r.rev, dirty: 0, ...pick(r, keys) }]);
      }
      for (const [id, out] of mine) {
        if (came.has(id)) continue;
        if (out.deleted) ops.push(['graves', id, true]);
        else { const local = map.get(id); if (local?.dirty === out.dirty) ops.push([store, { ...local, dirty: 0 }]); }
      }
    }
    ops.push(['meta', { id: 'sync', server: reply.server, cursor: reply.cursor }]);
    await this.commit(ops, { quiet: true });
    return ops.length > 1 && (reply.notes.length || reply.sources.length || reply.drafts?.length);
  }
  /** Servidor nuevo: todo vuelve a contar como pendiente de subir. */
  async forget(server) {
    const again = (store, map) => [...map.values()].map(r => [store, { ...this.dirty(r), rev: 0 }]);
    await this.commit([...again('notes', this.byId), ...again('sources', this.sourcesById), ...again('drafts', this.drafts), ...[...this.graves.keys()].map(id => ['graves', id, true]), ['meta', { id: 'sync', server, cursor: 0 }]], { quiet: true });
  }

  // ---------------------------------------------------------------- arranque
  /** Mete fichas de un JSON como demo/notes.json. */
  async load(demo) {
    const start = Date.now() - demo.notes.length * 3600000;
    const sources = demo.sources.map((s, i) => this.dirty({ id: newId(), rev: 0, author: '', extent: 0, cover: '', ...s, updated: start - i }));
    const ids = [];
    await this.commit(sources.map(s => ['sources', s]), { quiet: true });
    const ops = demo.notes.map((d, i) => {
      const n = this.build({ ...d, source: sources[d.source]?.id, parent: ids[d.parent] }, start + i * 3600000);
      ids.push(n.id);
      this.index(n);
      return ['notes', n];
    });
    await this.commit(ops);
  }
  /** La primera versión guardaba las fichas de prueba en localStorage. */
  async migrate() {
    let old;
    try { old = JSON.parse(localStorage.getItem('zettel-note')); } catch { return false; }
    if (old?.v !== 1 || this.byId.size) return false;
    const src = new Map(old.src.map(s => [s.id, newId()])), ids = new Map(old.all.map(n => [n.id, newId()]));
    await this.commit([
      ...old.src.map(s => ['sources', this.dirty({ ...pick(s, SOURCE), id: src.get(s.id), rev: 0, cover: '', updated: Date.now() })]),
      ...old.all.map(n => ['notes', this.dirty({ ...pick(n, NOTE), id: ids.get(n.id), rev: 0, source: src.get(n.source) ?? null, parent: ids.get(n.parent) ?? null })])]);
    try { localStorage.removeItem('zettel-note'); } catch { /* da igual */ }
    return true;
  }
}
