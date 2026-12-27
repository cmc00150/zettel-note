// Dónde va cada ficha en el mapa. Es un grafo de fuerzas:
//  - parte ya desplegado: cada ficha nace al lado de la que continúa, en ramas;
//  - cada enlace es un muelle, y cuanto más estirado, más tira;
//  - todas se apartan de las que tienen al lado, y esa repulsión tiene un alcance;
//  - todas tiran un poco hacia el centro, y eso las mantiene juntas en un disco;
//  - dos tarjetas no se pisan: se separan según su tamaño real.
// Mismos números que crates/core/src/layout.rs. Se ejecuta en layout.worker.js.

/** Distancia a la que descansa un enlace: pegadas, sin taparse. */
const LINK = 1.8;
/** Alcance final de la repulsión. */
const REACH = 3;
/** Alcance al empezar: lo justo para que las ramas se hagan sitio. */
const WIDE = 20;
/** Hueco entre tarjetas: deja sitio para que la elegida crezca sin tapar a nadie. */
const GAP = 0.2;

/** Lado de una tarjeta según su peso (0-255). El mismo que dibuja map.js. */
export const side = weight => 1.2 * (0.55 + 1.15 * Math.sqrt(weight / 255));

export function spiral(n, gap) {
  const p = new Float32Array(n * 2);
  for (let i = 0; i < n; i++) { const r = gap * Math.sqrt(i + 0.5), a = i * 2.399963; p[i * 2] = r * Math.cos(a); p[i * 2 + 1] = r * Math.sin(a); }
  return p;
}

/** Repulsión Barnes-Hut: un grupo lejano empuja como si fuera una sola ficha. O(n log n). */
function repel(p, f, reach) {
  const n = p.length / 2;
  let x0 = Infinity, y0 = Infinity, size = 1e-3;
  for (let i = 0; i < n; i++) { x0 = Math.min(x0, p[i * 2]); y0 = Math.min(y0, p[i * 2 + 1]); }
  for (let i = 0; i < n; i++) size = Math.max(size, p[i * 2] - x0, p[i * 2 + 1] - y0);
  // Árbol en arrays planos: hijos (o ficha), masa y centro.
  let cap = n * 3 + 64, used = 1;
  let kid = new Int32Array(cap * 4), leaf = new Int32Array(cap).fill(-1), mass = new Float32Array(cap), cx = new Float32Array(cap), cy = new Float32Array(cap);
  const next = new Int32Array(n).fill(-1); // fichas que caen en la misma hoja
  const grow = () => {
    cap *= 2;
    const big = (a, k = 1) => { const b = new a.constructor(cap * k); b.set(a); return b; };
    kid = big(kid, 4); mass = big(mass); cx = big(cx); cy = big(cy);
    const l = new Int32Array(cap).fill(-1); l.set(leaf); leaf = l;
  };
  for (let i = 0; i < n; i++) {
    let c = 0, x = x0, y = y0, s = size, depth = 0;
    const px = p[i * 2], py = p[i * 2 + 1];
    for (;;) {
      const empty = mass[c] === 0, split = leaf[c] < 0;
      cx[c] = (cx[c] * mass[c] + px) / (mass[c] + 1); cy[c] = (cy[c] * mass[c] + py) / (mass[c] + 1); mass[c]++;
      if (empty) { leaf[c] = i; break; }
      if (!split && depth > 22) { next[i] = leaf[c]; leaf[c] = i; break; }
      if (used + 2 >= cap) grow();
      const h = s / 2, quad = (a, b) => (a >= x + h) | ((b >= y + h) << 1);
      if (!split) { // la hoja se parte: su ficha baja un nivel
        const o = leaf[c], q = c * 4 + quad(p[o * 2], p[o * 2 + 1]);
        leaf[c] = -1; kid[q] = used; leaf[used] = o; mass[used] = 1; cx[used] = p[o * 2]; cy[used] = p[o * 2 + 1]; used++;
      }
      const q = quad(px, py), k = c * 4 + q;
      if (!kid[k]) kid[k] = used++;
      c = kid[k]; x += (q & 1) * h; y += (q >> 1) * h; s = h; depth++;
    }
  }
  const r2 = reach * reach, stack = new Int32Array(512), sizes = new Float32Array(512);
  for (let i = 0; i < n; i++) {
    const px = p[i * 2], py = p[i * 2 + 1];
    let fx = 0, fy = 0, top = 1;
    stack[0] = 0; sizes[0] = size;
    while (top) {
      const c = stack[--top], s = sizes[top], dx = px - cx[c], dy = py - cy[c], d = dx * dx + dy * dy;
      if (leaf[c] >= 0) {
        for (let o = leaf[c]; o >= 0; o = next[o]) if (o !== i) { const ax = px - p[o * 2], ay = py - p[o * 2 + 1], q = ax * ax + ay * ay, k = 1 / (q + 0.05) / (1 + q / r2); fx += ax * k; fy += ay * k; }
      } else if (s * s < 0.81 * d) { const k = mass[c] / (d + 0.05) / (1 + d / r2); fx += dx * k; fy += dy * k; }
      else for (let q = 0; q < 4; q++) if (kid[c * 4 + q]) { stack[top] = kid[c * 4 + q]; sizes[top++] = s / 2; }
    }
    f[i * 2] = fx * 0.9; f[i * 2 + 1] = fy * 0.9;
  }
}

/**
 * Punto de partida: cada grupo de fichas enlazadas se abre en ramas desde su centro,
 * con más ángulo para la rama que más fichas lleva. Así ninguna nace lejos de la suya.
 */
function bloom(n, edges) {
  const from = new Int32Array(n + 1), to = new Int32Array(edges.length), p = new Float32Array(n * 2), GOLD = 2.399963;
  for (const i of edges) from[i + 1]++;
  for (let i = 0; i < n; i++) from[i + 1] += from[i];
  const fill = from.slice();
  for (let e = 0; e < edges.length; e++) to[fill[edges[e]]++] = edges[e ^ 1];
  const up = new Int32Array(n), size = new Int32Array(n), depth = new Int32Array(n), a0 = new Float64Array(n), a1 = new Float64Array(n);
  const walk = (root, mark) => { // recorrido a lo ancho, con cuántas fichas cuelgan de cada una
    const q = [root]; mark[root] = 1; up[root] = -1; depth[root] = 0;
    for (let h = 0; h < q.length; h++) for (let k = from[q[h]]; k < from[q[h] + 1]; k++) { const j = to[k]; if (!mark[j]) { mark[j] = 1; up[j] = q[h]; depth[j] = depth[q[h]] + 1; q.push(j); } }
    for (const i of q) size[i] = 1;
    for (let h = q.length - 1; h > 0; h--) size[up[q[h]]] += size[q[h]];
    return q;
  };
  const seen = new Uint8Array(n), again = new Uint8Array(n), parts = [];
  for (let i = 0; i < n; i++) if (!seen[i]) {
    const q = walk(i, seen);
    let c = i; // el centro: ninguna rama lleva más de la mitad
    for (let k = from[c]; k < from[c + 1]; k++) { const j = to[k]; if (up[j] === c && size[j] * 2 > q.length) { c = j; k = from[c] - 1; } }
    parts.push([c, q.length]);
  }
  parts.sort((a, b) => b[1] - a[1]);
  let used = 0;
  for (const [root, count] of parts) {
    const q = walk(root, again), ring = [0], turn = [0], per = [];
    for (const i of q) per[depth[i]] = (per[depth[i]] ?? 0) + 1;
    for (let d = 1, sum = 1; d < per.length; d++) { // un hilo largo se enrolla en vez de salirse del disco
      sum += per[d]; ring[d] = 1.125 * Math.sqrt(sum);
      turn[d] = turn[d - 1] + Math.sqrt(Math.max(0, 2.2 - (ring[d] - ring[d - 1]) ** 2)) / ring[d];
    }
    const r = used ? 1.125 * Math.sqrt(used) + 0.9 * Math.sqrt(count) : 0, x = r * Math.cos(used * GOLD), y = r * Math.sin(used * GOLD);
    used += count; a0[root] = 0; a1[root] = Math.PI * 2;
    for (const i of q) {
      const m = (a0[i] + a1[i]) / 2 + turn[depth[i]], d = ring[depth[i]];
      p[i * 2] = x + d * Math.cos(m); p[i * 2 + 1] = y + d * Math.sin(m);
      let s = a0[i];
      for (let k = from[i]; k < from[i + 1]; k++) { const j = to[k]; if (up[j] === i && depth[j] === depth[i] + 1 && a1[j] === 0) { a0[j] = s; a1[j] = s += (a1[i] - a0[i]) * size[j] / Math.max(1, size[i] - 1); } }
    }
  }
  return p;
}

/** Separa las tarjetas que se pisan, por el lado que menos haya que moverlas. La grande se mueve menos. */
function apart(p, w, rounds) {
  const n = w.length, CELL = 2.4, head = new Map(), next = new Int32Array(n);
  for (let r = 0; r < rounds; r++) {
    // Si no caben con todo el hueco, se va cediendo hueco, nunca tarjeta.
    const gap = GAP * Math.min(1, 1.5 * (1 - r / rounds)) + 0.02;
    let hits = 0;
    head.clear();
    const key = (x, y) => x * 65536 + y;
    for (let i = 0; i < n; i++) { const k = key(Math.floor(p[i * 2] / CELL), Math.floor(p[i * 2 + 1] / CELL)); next[i] = head.get(k) ?? -1; head.set(k, i); }
    for (let i = 0; i < n; i++) {
      const x = Math.floor(p[i * 2] / CELL), y = Math.floor(p[i * 2 + 1] / CELL);
      for (let c = 0; c < 9; c++) for (let j = head.get(key(x + c % 3 - 1, y + (c / 3 | 0) - 1)) ?? -1; j >= 0; j = next[j]) {
        if (j <= i) continue;
        const dx = p[j * 2] - p[i * 2], dy = p[j * 2 + 1] - p[i * 2 + 1], both = w[i] + w[j];
        const ox = 0.47 * both + gap - Math.abs(dx), oy = 0.32 * both + gap - Math.abs(dy);
        if (ox <= 0.01 || oy <= 0.01) continue;
        const k = ox < oy ? 0 : 1, s = k ? (dy < 0 ? -oy : oy) : (dx < 0 ? -ox : ox), share = w[j] / both;
        p[i * 2 + k] -= s * share; p[j * 2 + k] += s * (1 - share); hits++;
      }
    }
    if (!hits) break;
  }
  return p;
}

/** Un paso de la simulación. Devuelve cuánto se movió la que más. */
export function relax(p, edges, deg, heat, { reach = REACH, pin = -1 } = {}) {
  const n = p.length / 2, f = new Float32Array(p.length), g = 0.1 / n ** 0.25;
  repel(p, f, reach);
  for (let i = 0; i < n; i++) { f[i * 2] -= p[i * 2] * g; f[i * 2 + 1] -= p[i * 2 + 1] * g; }
  for (let e = 0; e < edges.length; e += 2) {
    const a = edges[e], b = edges[e + 1], dx = p[b * 2] - p[a * 2], dy = p[b * 2 + 1] - p[a * 2 + 1];
    const l = Math.max(0.1, Math.hypot(dx, dy)), k = 0.9 * (1 - LINK / l) * (1 + 0.5 * Math.max(0, l / LINK - 1)), ka = k / (1 + deg[a] * 0.05), kb = k / (1 + deg[b] * 0.05);
    f[a * 2] += dx * ka; f[a * 2 + 1] += dy * ka; f[b * 2] -= dx * kb; f[b * 2 + 1] -= dy * kb;
  }
  let moved = 0;
  for (let i = 0; i < n; i++) {
    if (i === pin) continue;
    // Una ficha con muchos muelles suma muchos tirones: se reparte para que no vibre.
    const l = Math.hypot(f[i * 2], f[i * 2 + 1]), k = 0.8 / (1 + deg[i] * 0.12) * (l > heat ? heat / l : 1);
    p[i * 2] += f[i * 2] * k; p[i * 2 + 1] += f[i * 2 + 1] * k;
    moved = Math.max(moved, l * k);
  }
  return moved;
}

/** `weight`: tamaño de cada ficha (0-255). `warm`: posiciones previas, NaN en las nuevas; lo ya colocado casi no se mueve. */
export function force(n, edges, weight, warm) {
  const deg = new Float32Array(n), w = Float32Array.from(weight, side);
  edges.forEach(i => deg[i]++);
  let known = 0;
  if (warm) for (let i = 0; i < n; i++) if (!Number.isNaN(warm[i * 2])) known++;
  if (known && known * 10 >= n * 9) {
    const p = spiral(n, 1.5);
    for (let i = 0; i < n; i++) if (!Number.isNaN(warm[i * 2])) { p[i * 2] = warm[i * 2]; p[i * 2 + 1] = warm[i * 2 + 1]; }
    for (let e = 0; e < edges.length; e++) { // las nuevas nacen junto a alguien que ya estaba
      const i = edges[e], o = edges[e ^ 1];
      if (Number.isNaN(warm[i * 2]) && !Number.isNaN(warm[o * 2])) { p[i * 2] = warm[o * 2] + 1 + (i % 7) * 0.1; p[i * 2 + 1] = warm[o * 2 + 1] + (i % 5) * 0.2; }
    }
    for (let k = 0; k < 40; k++) relax(p, edges, deg, 0.5 * (1 - k / 40) + 0.02);
    return apart(p, w, 200);
  }
  const p = bloom(n, edges), rounds = 300;
  for (let k = 0; k < rounds; k++) {
    const u = k / rounds;
    relax(p, edges, deg, Math.max(0.03, 2 * (1 - u)), { reach: WIDE * (REACH / WIDE) ** Math.min(1, u * 1.6) });
    if (u > 0.7 && k % 5 === 0) apart(p, w, 1);
  }
  return apart(p, w, 200);
}

/** Cada grupo en su espiral, de mayor a menor, sin solaparse. */
export function grouped(group, weight) {
  const members = new Map();
  group.forEach((g, i) => members.has(g) ? members.get(g).push(i) : members.set(g, [i]));
  const p = new Float32Array(group.length * 2), placed = [];
  let from = 0, last = 0;
  for (const m of [...members.values()].sort((a, b) => b.length - a.length)) {
    const r = Math.sqrt(m.length) * 1.5 + 1.4;
    if (m.length !== last) { from >>= 1; last = m.length; }
    let x, y;
    for (;; from++) {
      const d = 1.1 * Math.sqrt(from + 0.5), a = from * 2.399963;
      x = d * Math.cos(a); y = d * Math.sin(a);
      if (placed.every(q => (q[0] - x) ** 2 + (q[1] - y) ** 2 > (q[2] + r) ** 2)) break;
    }
    placed.push([x, y, r]);
    spiral(m.length, 1.5).forEach((v, j) => { p[m[j >> 1] * 2 + (j & 1)] = (j & 1 ? y : x) + v; });
  }
  return apart(p, Float32Array.from(weight, side), 200);
}
