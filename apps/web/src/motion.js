// Un único requestAnimationFrame para toda la app. Si nada se mueve, no hay bucle.
const tasks = new Set();
let running = false, last = 0;

function frame(now) {
  const dt = Math.min(0.032, (now - last) / 1000 || 0.016);
  last = now;
  for (const t of [...tasks]) if (t(dt, now) === false) tasks.delete(t);
  running = tasks.size > 0;
  if (running) requestAnimationFrame(frame);
}

/** Llama a `fn(dt, now)` en cada fotograma hasta que devuelva false. */
export function animate(fn) {
  tasks.add(fn);
  if (!running) { running = true; last = performance.now(); requestAnimationFrame(frame); }
  return () => tasks.delete(fn);
}

const calm = matchMedia('(prefers-reduced-motion: reduce)');
export const reduced = () => calm.matches;

/**
 * Valor con inercia. Se puede cambiar de destino a mitad de movimiento sin
 * saltos porque conserva la velocidad; por eso un gesto siempre se puede interrumpir.
 */
export class Spring {
  constructor(value, onUpdate, { stiffness = 260, damping = 28 } = {}) {
    Object.assign(this, { value, target: value, velocity: 0, onUpdate, stiffness, damping, done: null });
    this.tick = this.tick.bind(this);
  }
  to(target, { velocity = this.velocity, stiffness = this.stiffness, damping = this.damping } = {}) {
    Object.assign(this, { target, velocity, stiffness, damping });
    if (reduced()) { this.set(target); return Promise.resolve(); }
    animate(this.tick);
    this.done?.();
    return new Promise(r => { this.done = r; });
  }
  set(value) {
    this.value = this.target = value;
    this.velocity = 0;
    this.onUpdate(value);
    this.done?.();
    this.done = null;
  }
  tick(dt) {
    // Pasos cortos: estable aunque se pierda algún fotograma.
    const steps = Math.ceil(dt / 0.006), h = dt / steps;
    for (let i = 0; i < steps; i++) {
      this.velocity += (this.stiffness * (this.target - this.value) - this.damping * this.velocity) * h;
      this.value += this.velocity * h;
    }
    const eps = this.eps ?? 0.0008;
    if (Math.abs(this.target - this.value) < eps && Math.abs(this.velocity) < eps * 20) { this.set(this.target); return false; }
    this.onUpdate(this.value);
  }
}

/** Velocidad del dedo en px/s a partir de los últimos 80 ms. */
export function tracker() {
  let pts = [];
  return {
    add(v) { const t = performance.now(); pts.push([t, v]); pts = pts.filter(p => t - p[0] < 80); },
    velocity() {
      if (pts.length < 2 || performance.now() - pts.at(-1)[0] > 60) return 0;
      const [a, b] = [pts[0], pts.at(-1)];
      return b[0] > a[0] ? (b[1] - a[1]) / (b[0] - a[0]) * 1000 : 0;
    },
  };
}
