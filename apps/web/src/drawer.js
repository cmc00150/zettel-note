// El cajón: fichas apiladas en perspectiva que se pasan con el dedo.
// Solo existen nueve tarjetas en el DOM; se reciclan, haya 30 fichas o 100.000.

import { h } from './dom.js';
import { Spring, tracker } from './motion.js';

const POOL = 9, AHEAD = 6, PAGE = 40;

export class Drawer {
  /** `load({offset, limit})` trae fichas; `paint(el, nota)` rellena una tarjeta. */
  constructor({ load, paint, onOpen, onMove }) {
    Object.assign(this, { load, paint, onOpen, onMove, total: 0, items: [], pages: new Set(), run: 0 });
    this.cards = Array.from({ length: POOL }, () => {
      const el = h('article.card', {}), shade = h('div.shade');
      return { el, shade, i: -1, note: undefined };
    });
    this.stage = h('div.stage', { tabIndex: 0, role: 'listbox', ariaLabel: 'Cajón de fichas. Flechas para pasar, Intro para abrir.' }, this.cards.map(c => c.el));
    this.spring = new Spring(0, v => this.layout(v), { stiffness: 190, damping: 25 });
    this.gestures();
    this.observer = new ResizeObserver(() => { this.height = this.stage.clientHeight; this.layout(this.spring.value); });
    this.observer.observe(this.stage);
  }

  async reset(total, { at = 0 } = {}) {
    const run = ++this.run;
    Object.assign(this, { total, items: [], pages: new Set() });
    for (const c of this.cards) c.i = -1;
    await this.fetch(Math.floor(at / PAGE));
    if (run === this.run) this.spring.set(Math.min(at, Math.max(0, total - 1)));
  }

  async fetch(page) {
    if (page < 0 || page * PAGE >= this.total || this.pages.has(page)) return;
    const run = this.run;
    this.pages.add(page);
    try {
      const notes = await this.load({ offset: page * PAGE, limit: PAGE });
      if (run !== this.run) return;
      notes.forEach((n, k) => { this.items[page * PAGE + k] = n; });
      this.near = null; // repinta también la placa
      this.layout(this.spring.value);
    } catch (e) { if (run === this.run) { this.pages.delete(page); throw e; } }
  }

  layout(p) {
    const base = Math.floor(p) - 1, H = this.height || 500;
    for (const slot of this.cards) slot.used = false;
    for (let i = base; i < base + POOL; i++) {
      const c = this.cards[((i % POOL) + POOL) % POOL], el = c.el, d = i - p;
      if (i < 0 || i >= this.total || d > AHEAD + 0.99 || d < -1) { if (c.shown !== false) { el.style.visibility = 'hidden'; c.shown = false; } continue; }
      const note = this.items[i];
      if (c.i !== i || c.note !== note) {
        c.i = i; c.note = note;
        el.replaceChildren();
        el.classList.toggle('blank', !note);
        if (note) this.paint(el, note);
        el.append(c.shade);
        el.style.zIndex = 1e6 - i; // depende solo de la ficha: no caduca al avanzar
      }
      if (c.shown !== true) { el.style.visibility = ''; c.shown = true; }
      if (d >= 0) {
        // Detrás: cada ficha asoma la cabecera por encima de la anterior.
        const back = (1 - 0.82 ** d) / 0.18;
        el.style.transform = `translate3d(0,${(-back * Math.min(62, H * 0.098)).toFixed(2)}px,0) scale(${(1 - back * 0.034).toFixed(4)})`;
        el.style.opacity = Math.min(1, AHEAD + 0.6 - d).toFixed(3);
        c.shade.style.opacity = Math.min(0.32, back * 0.07).toFixed(3);
      } else {
        // Ya leída: se vence hacia delante girando sobre su canto inferior.
        const t = -d, fall = t * t * (3 - 2 * t);
        el.style.transform = `translate3d(0,${(fall * 46).toFixed(2)}px,0) rotateX(${(-fall * 88).toFixed(2)}deg)`;
        el.style.opacity = Math.min(1, (1 - t) * 5).toFixed(3);
        c.shade.style.opacity = (fall * 0.5).toFixed(3);
      }
    }
    const near = Math.round(p);
    this.fetch(Math.floor((near + 15) / PAGE)).catch(() => {});
    this.fetch(Math.floor((near - 8) / PAGE)).catch(() => {});
    this.fetch(Math.floor(near / PAGE)).catch(() => {});
    if (near !== this.near || this.total !== this.seen) { this.near = near; this.seen = this.total; this.onMove(Math.max(0, Math.min(this.total - 1, near)), this.total); }
  }

  go(i, opt) { return this.spring.to(Math.max(0, Math.min(this.total - 1, i)), opt); }
  /** Salta lejos sin pasar por todas: se coloca cerca y entra con inercia. */
  jump(i) { if (Math.abs(i - this.spring.value) > 4) this.spring.set(i + Math.sign(this.spring.value - i) * 2); this.go(i); }
  front() { return this.cards.find(c => c.i === Math.round(this.spring.value) && c.shown); }

  gestures() {
    const s = this.stage;
    let y0 = null, p0, v, moved;
    const step = () => (this.height || 500) * 0.3;
    s.addEventListener('pointerdown', e => {
      if (e.button) return;
      y0 = e.clientY; p0 = this.spring.value; moved = 0; v = tracker();
      this.spring.set(p0);
      s.setPointerCapture(e.pointerId);
    });
    s.addEventListener('pointermove', e => {
      if (y0 == null) return;
      moved = Math.max(moved, Math.abs(e.clientY - y0));
      v.add(e.clientY);
      if (moved < 5) return;
      let p = p0 + (e.clientY - y0) / step();
      const max = Math.max(0, this.total - 1);
      if (p < 0) p *= 0.25; else if (p > max) p = max + (p - max) * 0.25; // tope elástico
      this.spring.set(p);
    });
    const end = e => {
      if (y0 == null) return;
      y0 = null;
      const vel = v.velocity() / step();
      if (moved < 5 && e.type === 'pointerup') {
        this.go(Math.round(p0), { velocity: 0 });
        const r = s.getBoundingClientRect(), hit = this.cards.filter(c => c.shown && c.note && c.i >= Math.round(p0))
          .sort((a, b) => a.i - b.i).find(c => { const b = c.el.getBoundingClientRect(); return e.clientY >= b.top && e.clientY <= Math.min(b.bottom, r.bottom) && e.clientX >= b.left && e.clientX <= b.right; });
        if (hit) hit.i === Math.round(p0) ? this.onOpen(hit.note, hit.el) : this.go(hit.i);
        return;
      }
      // Un gesto suave pasa al menos una; un latigazo, muchas.
      let to = Math.round(this.spring.value + vel * 0.22);
      if (to === Math.round(p0) && Math.abs(vel) > 0.9) to += Math.sign(vel);
      this.go(to, { velocity: vel });
    };
    s.addEventListener('pointerup', end);
    s.addEventListener('pointercancel', end);
    let wheel = 0;
    s.addEventListener('wheel', e => {
      e.preventDefault();
      wheel += e.deltaY;
      if (Math.abs(wheel) > 40) { this.go(Math.round(this.spring.target) + Math.sign(wheel)); wheel = 0; }
    }, { passive: false });
    s.addEventListener('keydown', e => {
      const d = { ArrowDown: 1, ArrowUp: -1, PageDown: 10, PageUp: -10 }[e.key], c = this.front();
      if (d) this.go(Math.round(this.spring.target) + d);
      else if (e.key === 'Enter' && c?.note) this.onOpen(c.note, c.el);
      else return;
      e.preventDefault();
    });
  }
  destroy() { this.observer.disconnect(); }
}
