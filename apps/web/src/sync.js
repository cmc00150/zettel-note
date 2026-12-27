// Pone este dispositivo de acuerdo con los demás a través del servidor. Solo mueve
// fichas, fuentes y borradores: qué modelos usa cada uno es cosa de `brain.js`.
// Si el servidor no responde, la app sigue igual y se reintenta más tarde.

export class Sync {
  /** `onState` recibe { state: 'busy'|'ok'|'error', error, at }. */
  constructor(store, api, onState = () => {}, onNews = () => {}) {
    Object.assign(this, { store, api, onState, onNews, info: { state: 'busy' } });
    this.soon = ms => { clearTimeout(this.timer); this.timer = setTimeout(() => this.run(), ms); };
    this.off = store.onChange(() => this.soon(1200));
    this.awake = () => { if (document.visibilityState === 'visible') this.soon(100); };
    document.addEventListener('visibilitychange', this.awake);
    addEventListener('online', this.awake);
    this.run();
  }
  stop() { this.stopped = true; clearTimeout(this.timer); this.off(); document.removeEventListener('visibilitychange', this.awake); removeEventListener('online', this.awake); }
  tell(patch) { this.info = { ...this.info, ...patch }; if (!this.stopped) this.onState(this.info); }

  async run() {
    if (this.stopped) return;
    if (this.running) { this.again = true; return; }
    this.running = true;
    this.tell({ state: 'busy' });
    try {
      const news = await this.round();
      this.tell({ state: 'ok', error: null, at: Date.now() });
      if (news && !this.stopped) this.onNews();
    } catch (e) { this.tell({ state: 'error', error: e.message }); }
    this.running = false;
    if (this.stopped) return;
    this.soon(this.again ? 50 : document.hidden ? 300000 : 30000);
    this.again = false;
  }

  async round() {
    let news = false;
    for (let lap = 0; lap < 1000 && !this.stopped; lap++) {
      const sent = this.store.pending(), at = this.store.meta.get('sync') ?? { server: '', cursor: 0 };
      const clean = list => list.map(({ dirty, ...r }) => r);
      const reply = await this.api.json('POST', 'sync', { server: at.server, since: at.cursor, sources: clean(sent.sources), notes: clean(sent.notes), drafts: clean(sent.drafts) });
      if (reply.reset) { await this.store.forget(reply.server); continue; }
      news = await this.store.settle(sent, reply) || news;
      for (const id of reply.missing) { const b = await this.store.image(id); if (b) await this.api.call('PUT', `blobs/${id}`, b, { type: 'image/jpeg' }); }
      if (!reply.more && !this.store.waiting) break;
    }
    for (const id of this.store.pictures()) {
      if (this.stopped || await this.store.image(id)) continue;
      const r = await this.api.call('GET', `blobs/${id}`).catch(() => null); // aún puede no haber llegado
      if (r) { await this.store.saveImage(await r.blob(), id); news = true; }
    }
    return news;
  }
}
