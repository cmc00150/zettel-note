// Los modelos que usa ESTE dispositivo: los de este equipo o los del servidor.
// Si además se sincroniza con ese servidor, se usa su índice común. Si no, el índice
// se guarda aquí y del otro lado solo se pide el cálculo, sin dejar allí ninguna ficha.

const plain = n => `${n.body} ${n.quote}`.replace(/\[\[|\]\]/g, '').trim();
/** Cambia cuando cambia el texto: dice si un vector sigue valiendo. */
const stamp = n => { const t = `${n.title}\n${n.body}\n${n.quote}`; let x = 0x811c9dc5; for (let i = 0; i < t.length; i++) x = Math.imul(x ^ t.charCodeAt(i), 0x01000193); return `${t.length}:${x >>> 0}`; };
const dot = (a, b) => { let s = 0; for (let i = 0; i < a.length; i++) s += a[i] * b[i]; return s; };
const cosine = (a, b) => dot(a, b) / (Math.sqrt(dot(a, a) * dot(b, b)) || 1);

export class Brain {
  /** `shared`: el servidor ya tiene las fichas. `onState` avisa de cualquier cambio; `onNews`, de que hay parecidos nuevos. */
  constructor(store, api, { shared, place }, onState = () => {}, onNews = () => {}) {
    Object.assign(this, { store, api, shared, place, onState, onNews, info: { state: 'busy' }, near: new Map() });
    this.owner = `${place}:${shared ? 'común' : 'propio'}:${api.url}`;
    this.soon = ms => { clearTimeout(this.timer); this.timer = setTimeout(() => this.run(), ms); };
    this.off = store.onChange(() => this.soon(shared ? 2500 : 1500));
    this.run();
  }
  stop() { this.stopped = true; clearTimeout(this.timer); this.off(); }
  tell(patch) { this.info = { ...this.info, ...patch }; if (!this.stopped) this.onState(this.info); }

  async run() {
    if (this.stopped) return;
    if (this.running) { this.again = true; return; }
    this.running = true;
    let next = 60000;
    try {
      const status = await this.api.json('GET', 'status');
      this.tell({ state: 'ok', error: status.models?.error ?? null, status });
      const meta = this.store.meta.get('meaning');
      if (meta && meta.owner !== this.owner) { await this.store.commit([['meta', 'meaning', true]], { quiet: true }); this.onNews(); } // eran de otro modelo
      if (this.shared) next = await this.follow(status.semantic); else await this.index(status.models?.embed);
    } catch (e) { this.tell({ state: 'error', error: e.message }); next = 20000; }
    this.running = false;
    if (this.stopped) return;
    this.soon(this.again ? 50 : document.hidden ? 300000 : next);
    this.again = false;
  }

  // ------------------------------------------------------------- índice del servidor
  async follow(s) {
    if (!s) return 30000;
    const now = `${s.model}:${s.indexed}`, meta = this.store.meta.get('meaning');
    if (s.indexed && (this.seen !== now || !meta)) {
      const m = await this.api.json('GET', 'semantic/links');
      if (this.stopped) return 0;
      this.seen = now;
      await this.keep(m.ids, m.pairs);
    }
    return s.ready && s.indexed < this.info.status.notes ? 4000 : 30000;
  }
  async keep(ids, pairs) { await this.store.commit([['meta', { id: 'meaning', ids, pairs, owner: this.owner }]], { quiet: true }); this.onNews(); }

  // ------------------------------------------------------------- índice propio
  async index(model) {
    if (!model) return;
    const { store } = this;
    this.rows ??= new Map((await store.vectors()).map(r => [r.id, r]));
    const gone = [...this.rows.keys()].filter(id => !store.byId.has(id));
    for (const id of gone) this.rows.delete(id);
    if (gone.length) await store.commit(gone.map(id => ['vectors', id, true]), { quiet: true });
    const stale = () => [...store.byId.values()].filter(n => { const r = this.rows.get(n.id); return r?.model !== model || r.key !== stamp(n); });
    let done = gone.length, todo = stale();
    this.tell({ total: store.byId.size, indexed: store.byId.size - todo.length });
    for (; todo.length && !this.stopped; todo = todo.slice(16)) {
      const batch = todo.slice(0, 16), r = await this.api.json('POST', 'models/embed', { texts: batch.map(n => ({ title: n.title, text: plain(n) })) });
      if (r.model !== model) { this.again = true; return; } // lo han cambiado a mitad
      const rows = batch.map((n, i) => ({ id: n.id, model, key: stamp(n), v: Int8Array.from(r.vectors[i]) }));
      rows.forEach(x => this.rows.set(x.id, x));
      await store.commit(rows.map(x => ['vectors', x]), { quiet: true });
      done += batch.length;
      this.tell({ indexed: store.byId.size - Math.max(0, todo.length - 16) });
    }
    if (this.stopped || (!done && store.meta.get('meaning'))) return;
    const rows = this.mine(model);
    if (rows.length < 2) return;
    // Con muchísimas fichas se recorta el vector para que la petición no pese demasiado.
    const dims = Math.min(rows[0].v.length, Math.floor(11e6 / rows.length)), body = new Uint8Array(2 + dims * rows.length);
    new DataView(body.buffer).setUint16(0, dims, true);
    rows.forEach((r, i) => body.set(new Uint8Array(r.v.buffer, r.v.byteOffset, dims), 2 + i * dims));
    const pairs = await this.api.json('POST', 'models/pairs', body, { type: 'application/octet-stream' });
    if (!this.stopped) await this.keep(rows.map(r => r.id), pairs);
  }
  mine(model) { return [...this.rows?.values() ?? []].filter(r => r.model === model && this.store.byId.has(r.id)); }

  // ------------------------------------------------------------- qué hay
  get up() { return this.info.state !== 'error' && !!this.info.status; }
  get model() { return this.info.status?.models?.embed ?? null; }
  get semantic() { return this.up && (this.shared ? !!this.info.status.semantic?.ready : !!this.model && !!this.rows?.size); }
  get chat() { return this.up ? this.info.status.models?.chat ?? null : null; }
  get ocr() { return this.up && this.info.status.ocr; }
  /** { indexed, total } mientras se prepara el índice. */
  get progress() {
    const s = this.info.status;
    if (!s || !this.model) return null;
    return this.shared ? { indexed: s.semantic?.indexed ?? 0, total: s.notes } : { indexed: this.info.indexed ?? 0, total: this.info.total ?? 0 };
  }

  // ------------------------------------------------------------- uso
  /** [{ id, score }] de más a menos parecido. */
  async similar(text) {
    if (this.shared) return this.api.json('POST', 'semantic/search', { text });
    const r = await this.api.json('POST', 'models/embed', { query: text }), q = Int8Array.from(r.vectors[0]);
    const all = this.mine(r.model).filter(x => x.v.length === q.length).map(x => ({ id: x.id, score: cosine(q, x.v) }));
    if (!all.length) return [];
    // Mismo criterio que crates/core/src/semantic.rs: solo las que destacan sobre el parecido medio.
    const mean = all.reduce((a, x) => a + x.score, 0) / all.length, dev = Math.sqrt(all.reduce((a, x) => a + (x.score - mean) ** 2, 0) / all.length);
    return all.filter(x => all.length < 12 || x.score > mean + 1.2 * dev).sort((a, b) => b.score - a.score).slice(0, 12);
  }

  /** Ordena textos sueltos (borradores) por parecido con el primero. Devuelve sus posiciones. */
  async rank(texts) {
    const need = [...new Set(texts)].filter(t => t && !this.near.has(`${this.model}${t}`)).slice(0, 48);
    if (need.length) { const r = await this.api.json('POST', 'models/embed', { texts: need.map(text => ({ title: '', text })) }); need.forEach((t, i) => this.near.set(`${this.model}${t}`, Int8Array.from(r.vectors[i]))); }
    const [q, ...rest] = texts.map(t => this.near.get(`${this.model}${t}`));
    return rest.map((v, i) => [i, q && v ? cosine(q, v) : -1]).sort((a, b) => b[1] - a[1]).map(x => x[0]);
  }

  /** Las fichas que mejor pueden contestar: mezcla las que hablan de lo mismo con las que usan las mismas palabras. */
  async context(question, k = 8) {
    const score = new Map(), add = (ids, w) => ids.forEach((id, i) => score.set(id, (score.get(id) ?? 0) + w / (i + 6)));
    if (this.semantic) add((await this.similar(question)).map(x => x.id), 1.4);
    add((await this.store.search(question)).slice(0, 12).map(n => n.id), 1);
    return [...score].sort((a, b) => b[1] - a[1]).map(x => this.store.byId.get(x[0])).filter(Boolean).slice(0, k);
  }
  /** Va dando trozos de texto. `cards`: [{ title, text, quote, source }]. */
  async *ask(task, question, cards, signal) {
    for await (const l of this.api.lines('POST', 'models/ask', { task, question, cards }, { signal })) {
      if (l.error) throw new Error(l.error);
      if (l.t) yield l.t;
      if (l.done) return;
    }
  }
  async read(image) { return (await this.api.json('POST', 'ocr', image, { type: image.type })).tsv; }
}

/** Lo que se manda de una ficha a un modelo. */
export const card = (n, source) => ({ title: n.title, text: n.body.replace(/\[\[|\]\]/g, ''), quote: n.quote, source: source ? [source.title, source.author].filter(Boolean).join(', ') : '' });
