// Mapa de fichas en WebGL2.
//
// Las posiciones viven en texturas y la GPU las lee por índice: mover la cámara
// o cambiar de vista solo cambia unos números, da igual que haya 30 fichas o 100.000.

import { animate, reduced, Spring, tracker } from './motion.js';
import { relax } from './layout.js';

const HEAD = `#version 300 es
precision highp float; precision highp int; precision highp sampler2D;
uniform sampler2D uFrom, uTo, uState;
uniform vec2 uView, uCam; uniform float uZoom, uMix, uGrow, uDpr;
ivec2 cell(int i) { return ivec2(i & 1023, i >> 10); }
float noise(int i) { return fract(sin(float(i) * 12.9898) * 43758.5453); }
vec2 place(int i) {
  // Cada ficha sale con un pequeño retraso propio: el cambio de vista se lee como una bandada.
  float d = noise(i) * .35;
  float m = smoothstep(d, d + .65, uMix), g = 1. - pow(1. - clamp((uGrow - d) / .65, 0., 1.), 3.);
  return mix(texelFetch(uFrom, cell(i), 0).xy, texelFetch(uTo, cell(i), 0).xy, m) * g;
}
vec2 project(vec2 p) { return (p - uCam) * uZoom / uView * vec2(2., -2.); }
`;
const NODE_VS = HEAD + `
uniform float uSize; uniform vec3 uColors[6]; uniform vec3 uGround;
in vec2 aInfo; out vec3 vColor; out float vPx; flat out float vHot;
void main() {
  float s = texelFetch(uState, cell(gl_VertexID), 0).r * 255.;
  gl_Position = vec4(project(place(gl_VertexID)), s > 1.5 ? -.5 : 0., 1.);
  float px = uSize * (.55 + 1.15 * sqrt(aInfo.x)) * (s > 2.5 ? 1.2 : 1.);
  gl_PointSize = vPx = clamp(px, 2., 120.) * uDpr;
  int k = int(aInfo.y * 255. + .5);
  vColor = mix(uColors[k > 4 ? 5 : k], uGround, s > .5 && s < 1.5 ? .78 : 0.);
  vHot = s > 2.5 ? 1. : 0.;
}`;
const NODE_FS = `#version 300 es
precision highp float;
uniform float uDpr; uniform vec3 uRed, uInk; in vec3 vColor; in float vPx; flat in float vHot; out vec4 o;
void main() {
  // Cada nodo es una ficha apaisada con su línea roja, no un círculo.
  vec2 p = (gl_PointCoord - .5) * vPx, half_ = vec2(.47, .32) * vPx;
  float r = min(.07 * vPx, 5. * uDpr);
  vec2 q = abs(p) - half_ + r;
  float d = length(max(q, 0.)) + min(max(q.x, q.y), 0.) - r;
  float a = clamp(.5 - d, 0., 1.);
  if (a < .01) discard;
  vec3 c = vColor;
  float detail = smoothstep(16. * uDpr, 30. * uDpr, vPx), y = (p.y + half_.y) / vPx;
  c = mix(c, uRed, detail * smoothstep(.6, 0., abs(p.y + half_.y - .19 * vPx) - .5 * uDpr));
  if (abs(p.x) < half_.x * .8) for (int i = 0; i < 3; i++) {
    float w = i == 2 ? .1 : 1.;
    if (p.x < half_.x * .8 * w) c = mix(c, uInk, .3 * detail * smoothstep(.6, 0., abs(y - .29 - float(i) * .11) * vPx - .5 * uDpr));
  }
  if (vHot > .5) c = mix(c, vec3(1.), smoothstep(-2.5 * uDpr, -1.5 * uDpr, d));
  o = vec4(c * a, a);
}`;
const EDGE_VS = HEAD + `
in uvec2 aEdge; out float vA;
uniform float uFade;
void main() {
  int a = int(aEdge.x), b = int(aEdge.y), me = (gl_VertexID & 1) == 0 ? a : b;
  gl_Position = vec4(project(place(me)), 0., 1.);
  float px = distance(place(a), place(b)) * uZoom;
  vA = uFade * mix(1., .25, smoothstep(300., 1600., px));
}`;
const EDGE_FS = `#version 300 es
precision mediump float; uniform vec3 uLine; in float vA; out vec4 o; void main() { o = vec4(uLine * vA, vA); }`;
const HOT_VS = HEAD + `
in uvec2 aEdge; in vec2 aStep; out vec2 vUv; flat out vec2 vStep; out float vLen;
void main() {
  vec2 a = place(int(aEdge.x)), b = place(int(aEdge.y)), d = (b - a) * uZoom;
  float len = max(length(d), .001);
  vec2 n = vec2(-d.y, d.x) / len, c = vec2(gl_VertexID & 1, gl_VertexID >> 1);
  vec2 p = mix(a, b, c.x) + n * (c.y - .5) * 5. / uZoom;
  gl_Position = vec4(project(p), 0., 1.); vUv = c; vStep = aStep; vLen = len;
}`;
const HOT_FS = `#version 300 es
precision highp float; uniform float uDraw; uniform vec3 uHot; in vec2 vUv; flat in vec2 vStep; in float vLen; out vec4 o;
void main() {
  // El trazo avanza enlace a enlace: vStep = (orden, total).
  float t = uDraw * vStep.y - vStep.x;
  if (vUv.x > t) discard;
  float a = smoothstep(.5, .2, abs(vUv.y - .5));
  o = vec4(uHot * a, a);
}`;

function program(gl, vs, fs) {
  const p = gl.createProgram();
  for (const [type, src] of [[gl.VERTEX_SHADER, vs], [gl.FRAGMENT_SHADER, fs]]) {
    const s = gl.createShader(type);
    gl.shaderSource(s, src); gl.compileShader(s); gl.attachShader(p, s);
  }
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS) && !gl.isContextLost()) {
    throw new Error(gl.getAttachedShaders(p).map(s => gl.getShaderInfoLog(s)).join('\n') || gl.getProgramInfoLog(p));
  }
  const u = {};
  for (let i = 0; i < gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS); i++) {
    const name = gl.getActiveUniform(p, i).name.replace('[0]', '');
    u[name] = gl.getUniformLocation(p, name);
  }
  return { p, u, a: name => gl.getAttribLocation(p, name) };
}

const rgb = hex => [1, 3, 5].map(i => parseInt(hex.slice(i, i + 2), 16) / 255);
const LABELS = 14;

export class GraphMap {
  /** `onPick(índice | -1)`, `refs(ids)` devuelve títulos para las etiquetas. */
  constructor(host, { colors, ground, line, hot, red, ink, onPick, refs }) {
    Object.assign(this, { host, onPick, refs, theme: { colors: colors.flatMap(rgb), ground: rgb(ground), line: rgb(line), hot: rgb(hot), red: rgb(red), ink: rgb(ink) } });
    this.canvas = document.createElement('canvas');
    this.canvas.tabIndex = 0;
    this.canvas.setAttribute('aria-label', 'Mapa de fichas. Flechas para moverse, más y menos para acercar.');
    this.layer = Object.assign(document.createElement('div'), { className: 'labels' });
    this.layer.setAttribute('aria-hidden', 'true');
    this.labels = Array.from({ length: LABELS }, () => {
      const el = document.createElement('span');
      this.layer.append(el);
      return { el, i: -1 };
    });
    host.append(this.canvas, this.layer);
    this.titles = new Map();
    this.ok = this.setup();

    const redraw = () => this.wake();
    this.x = new Spring(0, redraw, { stiffness: 90, damping: 19 });
    this.y = new Spring(0, redraw, { stiffness: 90, damping: 19 });
    this.z = new Spring(Math.log(20), redraw, { stiffness: 90, damping: 19 }); // zoom en escala logarítmica
    this.mix = new Spring(1, redraw, { stiffness: 26, damping: 10.4 }); // de la vista anterior a la actual
    this.view = 'ideas';
    this.grow = new Spring(0, redraw, { stiffness: 14, damping: 7.6 });
    this.draw = new Spring(1, redraw, { stiffness: 20, damping: 9 });
    this.pad = { top: 0, bottom: 0 };
    this.stats = { ms: 0, fps: 0, frames: 0, since: 0 };
    this.gestures();
    this.observer = new ResizeObserver(() => { this.resize(); this.wake(); });
    this.observer.observe(host);
  }

  setup() {
    const gl = this.gl = this.canvas.getContext('webgl2', { alpha: false, antialias: false, powerPreference: 'high-performance' });
    if (!gl) return false;
    this.nodes = program(gl, NODE_VS, NODE_FS);
    this.lines = program(gl, EDGE_VS, EDGE_FS);
    this.hots = program(gl, HOT_VS, HOT_FS);
    this.maxSide = gl.getParameter(gl.MAX_TEXTURE_SIZE);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    this.canvas.addEventListener('webglcontextlost', e => { e.preventDefault(); this.ok = false; });
    this.canvas.addEventListener('webglcontextrestored', () => { this.ok = this.setup(); if (this.g) { this.upload(); this.focus(this.hotSet); } });
    return true;
  }

  resize() {
    this.w = this.host.clientWidth; this.h = this.host.clientHeight;
    this.dpr = Math.min(this.cap ?? 2, devicePixelRatio || 1);
    this.canvas.width = Math.round(this.w * this.dpr); this.canvas.height = Math.round(this.h * this.dpr);
  }

  setGraph(g, { fresh = true } = {}) {
    this.g = g;
    this.titles.clear();
    for (const l of this.labels) this.hide(l);
    this.at = new Map(Array.from(g.ids, (id, i) => [id, i]));
    if (!g.views[this.view]) this.view = 'ideas';
    this.near = {}; this.deg = {};
    this.from = this.to = g.views[this.view];
    this.mix.set(1);
    this.quiet = [0, 0].fill(this.view === 'sources' ? 1 : 0);
    this.order = Uint32Array.from({ length: g.n }, (_, i) => i).sort((a, b) => g.weight[b] - g.weight[a]);
    this.live = g.n <= 600;
    // Tamaño de un nodo en unidades del mapa: el zoom lo lleva a píxeles.
    this.unit = 1.2;
    this.above = new Set(); // fichas con el título por encima
    if (this.ok) this.upload();
    this.focus(null);
    if (!this.w) this.resize();
    if (fresh) { this.fit(true); this.grow.set(0); this.grow.to(1); }
    this.wake();
  }

  upload() {
    const { gl, g } = this, rows = Math.max(1, Math.ceil(g.n / 1024));
    for (const t of Object.values(this.tex ?? {})) gl.deleteTexture(t);
    for (const b of Object.values(this.buf ?? {})) gl.deleteBuffer(b);
    this.rows = rows;
    this.tex = {};
    const texture = (unit, inner, format, type, data) => {
      const t = gl.createTexture();
      gl.activeTexture(gl.TEXTURE0 + unit); gl.bindTexture(gl.TEXTURE_2D, t);
      gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST); gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
      gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
      gl.texImage2D(gl.TEXTURE_2D, 0, inner, 1024, rows, 0, format, type, data);
      return t;
    };
    this.full = v => { const f = new Float32Array(1024 * rows * 2); f.set(v); return f; };
    this.tex.from = texture(0, gl.RG32F, gl.RG, gl.FLOAT, this.full(this.from));
    this.tex.to = texture(1, gl.RG32F, gl.RG, gl.FLOAT, this.full(this.to));
    this.state = new Uint8Array(1024 * rows);
    this.tex.state = texture(2, gl.R8, gl.RED, gl.UNSIGNED_BYTE, this.state);
    const buffer = data => { const b = gl.createBuffer(); gl.bindBuffer(gl.ARRAY_BUFFER, b); gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW); return b; };
    const info = new Uint8Array(g.n * 2);
    for (let i = 0; i < g.n; i++) { info[i * 2] = g.weight[i]; info[i * 2 + 1] = g.kind[i]; }
    // Cada arista se dibuja con dos vértices que ven los dos extremos.
    const twice = e => { const v = new Uint32Array(e.length * 2); for (let i = 0; i < e.length; i += 2) v.set([e[i], e[i + 1], e[i], e[i + 1]], i * 2); return v; };
    this.buf = { info: buffer(info), links: buffer(twice(g.edges)), alike: buffer(twice(g.alike ?? new Uint32Array())), hot: gl.createBuffer(), step: gl.createBuffer() };

    const vao = (prog, attrs) => {
      const v = gl.createVertexArray();
      gl.bindVertexArray(v);
      for (const [name, buf, type, norm, div] of attrs) {
        const l = prog.a(name);
        gl.bindBuffer(gl.ARRAY_BUFFER, buf); gl.enableVertexAttribArray(l);
        if (type === gl.UNSIGNED_INT) gl.vertexAttribIPointer(l, 2, type, 0, 0); else gl.vertexAttribPointer(l, 2, type, norm, 0, 0);
        gl.vertexAttribDivisor(l, div);
      }
      return v;
    };
    this.vao = {
      nodes: vao(this.nodes, [['aInfo', this.buf.info, gl.UNSIGNED_BYTE, true, 0]]),
      links: vao(this.lines, [['aEdge', this.buf.links, gl.UNSIGNED_INT, false, 0]]),
      alike: vao(this.lines, [['aEdge', this.buf.alike, gl.UNSIGNED_INT, false, 0]]),
      hot: vao(this.hots, [['aEdge', this.buf.hot, gl.UNSIGNED_INT, false, 1], ['aStep', this.buf.step, gl.FLOAT, false, 1]]),
    };
  }

  /** Sube posiciones a una textura (0 origen, 1 destino). */
  send(unit, data) {
    if (!this.ok) return;
    const { gl } = this;
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 1024, this.rows, gl.RG, gl.FLOAT, data);
  }

  /** En la vista por significado las líneas son parecidos, no enlaces. */
  get edges() { return this.view === 'meaning' ? this.g.alike : this.g.edges; }
  get adj() {
    const key = this.view === 'meaning' ? 'alike' : 'links';
    if (!this.near[key]) {
      const e = this.edges, v = Array.from({ length: this.g.n }, () => []);
      for (let i = 0; i < e.length; i += 2) { const [a, b] = [e[i], e[i + 1]]; if (!v[a].includes(b)) { v[a].push(b); v[b].push(a); } }
      this.near[key] = v;
    }
    return this.near[key];
  }

  /**
   * Resalta fichas. `{ centre }` ilumina una y sus vecinas; `{ path }`, un recorrido
   * que se dibuja paso a paso; `{ set }`, un conjunto suelto; null lo apaga todo.
   */
  focus(f) {
    this.hotSet = f;
    const { gl, g } = this, hot = [], step = [];
    this.lit = null;
    if (f && g) {
      if (f.centre != null) { this.lit = [f.centre, ...this.adj[f.centre]]; for (const b of this.adj[f.centre]) { hot.push(f.centre, b); step.push(0, 1); } }
      else if (f.path) { this.lit = f.path; f.path.slice(1).forEach((b, k) => { hot.push(f.path[k], b); step.push(k, f.path.length - 1); }); }
      else this.lit = f.set;
    }
    this.hotCount = hot.length / 2;
    if (!this.ok || !g) return;
    this.state.fill(f ? 1 : 0);
    for (const i of this.lit ?? []) this.state[i] = 2;
    if (f?.centre != null) this.state[f.centre] = 3;
    if (f?.path) this.state[f.path[0]] = this.state[f.path.at(-1)] = 3;
    gl.activeTexture(gl.TEXTURE2);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 1024, this.rows, gl.RED, gl.UNSIGNED_BYTE, this.state);
    if (hot.length) {
      gl.bindBuffer(gl.ARRAY_BUFFER, this.buf.hot); gl.bufferData(gl.ARRAY_BUFFER, new Uint32Array(hot), gl.DYNAMIC_DRAW);
      gl.bindBuffer(gl.ARRAY_BUFFER, this.buf.step); gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(step), gl.DYNAMIC_DRAW);
      this.draw.set(0); this.draw.to(1, f.path ? { stiffness: 7, damping: 5.4 } : { stiffness: 40, damping: 13 });
    }
    this.labelsAt = 0;
    this.wake();
  }

  /** Posición actual, la misma cuenta que hace la GPU. */
  pos(i) {
    const { from: a, to: b } = this, q = i * 2;
    let m = 1;
    if (this.mix.value !== 1) { const s = Math.abs(Math.sin(i * 12.9898) * 43758.5453), d = (s - Math.floor(s)) * 0.35, t = Math.min(1, Math.max(0, (this.mix.value - d) / 0.65)); m = t * t * (3 - 2 * t); }
    return [a[q] + (b[q] - a[q]) * m, a[q + 1] + (b[q + 1] - a[q + 1]) * m];
  }
  screen(i) { const p = this.pos(i), k = this.zoom; return [(p[0] - this.x.value) * k + this.w / 2, (p[1] - this.y.value) * k + this.h / 2]; }
  world(x, y) { const k = this.zoom; return [(x - this.w / 2) / k + this.x.value, (y - this.h / 2) / k + this.y.value]; }
  get zoom() { return Math.exp(this.z.value); }

  setView(name) {
    if (!this.g?.views[name] || name === this.view) return;
    this.focus(null);
    // Se sale de donde está cada ficha ahora mismo, aunque el cambio anterior no hubiera acabado.
    const now = new Float32Array(this.g.n * 2);
    for (let i = 0; i < this.g.n; i++) { const p = this.pos(i); now[i * 2] = p[0]; now[i * 2 + 1] = p[1]; }
    this.view = name; this.from = now; this.to = this.g.views[name]; this.heat = 0;
    this.quiet = [this.quiet[1], name === 'sources' ? 1 : 0];
    if (this.ok) { this.send(0, this.full(this.from)); this.send(1, this.full(this.to)); }
    this.mix.set(0); this.mix.to(1);
    this.fit();
  }

  /** Encuadra todas las fichas, o solo `list`. */
  fit(now = false, list = null) {
    if (!this.g?.n || !this.w) return;
    const p = this.to;
    let x0 = 1e9, y0 = 1e9, x1 = -1e9, y1 = -1e9;
    const see = i => { const x = p[i * 2], y = p[i * 2 + 1]; if (x < x0) x0 = x; if (x > x1) x1 = x; if (y < y0) y0 = y; if (y > y1) y1 = y; };
    if (list) list.forEach(see); else for (let i = 0; i < this.g.n; i++) see(i);
    const { top, bottom } = this.pad, h = Math.max(120, this.h - top - bottom);
    const k = Math.min((this.w - (list ? 110 : 60)) / (x1 - x0 + 1.5), (h - 48) / (y1 - y0 + 1.5), list ? 74 : 60);
    const to = [(x0 + x1) / 2, (y0 + y1) / 2 + (bottom - top) / 2 / k, Math.log(k)];
    this.minZoom = list ? this.minZoom : Math.log(k) - 0.7;
    [this.x, this.y, this.z].forEach((s, i) => now ? s.set(to[i]) : s.to(to[i], { velocity: 0 }));
  }

  wake() {
    this.dirty = true;
    if (!this.on && this.visible !== false) { this.on = true; this.stats.frames = 0; this.stats.since = performance.now(); animate((dt, now) => this.on = this.frame(now)); }
  }
  setVisible(v) { this.visible = v; if (v) { this.resize(); this.wake(); } }

  frame(now) {
    if (this.visible === false) return false;
    if (this.simulate()) this.dirty = true;
    if (!this.dirty) return false;
    this.dirty = false;
    const t = performance.now();
    this.render();
    this.placeLabels(now);
    const s = this.stats;
    s.ms += (performance.now() - t - s.ms) * 0.1;
    s.frames++;
    if (now - s.since > 500) { s.fps = Math.round(s.frames * 1000 / (now - s.since)); s.frames = 0; s.since = now; this.adapt(s.fps); }
    return true;
  }

  /** Si el móvil no llega, se sacrifica nitidez y, al final, enlaces de fondo. Nunca fluidez. */
  adapt(fps) {
    this.slow = fps < 50 ? (this.slow ?? 0) + 1 : 0;
    if (this.slow < 2) return;
    this.slow = 0;
    const dpr = this.dpr;
    if (dpr > 1) { this.cap = Math.max(1, dpr - 0.5); this.resize(); this.dirty = true; }
    else if (this.g.n > 2000) this.share = Math.max(0.25, (this.share ?? 1) - 0.25);
  }

  /** Con pocas fichas el mapa es blando: al arrastrar una, las demás la siguen. */
  simulate() {
    if (!this.heat || !this.live) return false;
    this.deg ??= {};
    const deg = this.deg[this.view] ??= Float32Array.from(this.adj, a => a.length);
    relax(this.to, this.edges, deg, this.heat, { pin: this.held?.i });
    this.heat = this.held ? 0.5 : this.heat * 0.96 < 0.004 ? 0 : this.heat * 0.96;
    if (this.ok) this.send(1, this.full(this.to));
    return true;
  }

  render() {
    const { gl, g, theme: c } = this;
    if (!this.ok || !g) return;
    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    gl.clearColor(...c.ground, 1);
    gl.clear(gl.COLOR_BUFFER_BIT);
    const use = ({ p, u }, vao) => {
      gl.useProgram(p); gl.bindVertexArray(vao);
      gl.uniform1i(u.uFrom, 0); gl.uniform1i(u.uTo, 1); gl.uniform1i(u.uState, 2);
      gl.uniform2f(u.uView, this.w, this.h); gl.uniform2f(u.uCam, this.x.value, this.y.value);
      gl.uniform1f(u.uZoom, this.zoom); gl.uniform1f(u.uMix, this.mix.value); gl.uniform1f(u.uGrow, this.grow.value); gl.uniform1f(u.uDpr, this.dpr);
      return u;
    };
    // En la vista por fuentes los enlaces se atenúan: ahí mandan los grupos.
    const many = g.n > 2000, close = Math.min(1, Math.max(0, (this.z.value - 1) / 1.4)), base = (many ? 0.16 + 0.7 * close : 0.95) * (1 - 0.65 * (this.quiet[0] + (this.quiet[1] - this.quiet[0]) * this.mix.value)) * (this.lit ? 0.35 : 1);
    const m = this.edges.length / 2;
    if (m) {
      const u = use(this.lines, this.view === 'meaning' ? this.vao.alike : this.vao.links);
      gl.uniform3fv(u.uLine, c.line); gl.uniform1f(u.uFade, base);
      gl.drawArrays(gl.LINES, 0, Math.floor(m * (this.share ?? 1)) * 2);
    }
    if (this.hotCount) {
      const u = use(this.hots, this.vao.hot);
      gl.uniform3fv(u.uHot, c.hot); gl.uniform1f(u.uDraw, this.draw.value + 0.001);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, this.hotCount);
    }
    const u = use(this.nodes, this.vao.nodes);
    gl.uniform3fv(u.uColors, c.colors); gl.uniform3fv(u.uGround, c.ground); gl.uniform3fv(u.uRed, c.red); gl.uniform3fv(u.uInk, c.ink);
    gl.uniform1f(u.uSize, this.zoom * this.unit);
    gl.drawArrays(gl.POINTS, 0, g.n);
    if (this.lit && many) { // lo resaltado, otra vez por encima de los demás
      for (const i of this.lit.slice(0, 400)) gl.drawArrays(gl.POINTS, i, 1);
    }
  }

  hide(l) { if (l.i >= 0) { l.i = -1; l.el.classList.remove('on'); } }

  placeLabels(now) {
    // Elegir etiquetas cuesta más que moverlas: se eligen unas ocho veces por segundo.
    if (now - (this.labelsAt || 0) > 120 && this.grow.value > 0.7) { this.labelsAt = now; this.chooseLabels(); 
      // Un último repaso cuando la cámara se detiene, y a dormir.
      clearTimeout(this.after);
      if (this.last) this.last = false; else this.after = setTimeout(() => { this.last = true; this.labelsAt = 0; this.wake(); }, 170);
    }
    for (const l of this.labels) {
      if (l.i < 0) continue;
      const [x, y] = this.screen(l.i), edge = this.side(l.i) * 0.32 + 5, up = this.above.has(l.i);
      l.el.style.transform = `translate3d(${x.toFixed(1)}px,${(up ? y - edge : y + edge).toFixed(1)}px,0) translate(-50%,${up ? -100 : 0}%)`;
    }
  }

  /** Lado de una tarjeta en pantalla; el mismo cálculo que hace el sombreador. */
  side(i) { return this.zoom * this.unit * (0.55 + 1.15 * Math.sqrt(this.g.weight[i] / 255)) * (this.state?.[i] === 3 ? 1.2 : 1); }

  chooseLabels() {
    const { g } = this;
    if (!g) return;
    // Un título no se escribe encima de otra tarjeta ni de otro título: va debajo de la suya, encima si no cabe, o no va.
    const chosen = [], want = [], boxes = new Map(), CELL = 60, lit = this.lit && new Set(this.lit);
    const cells = (b, f) => { for (let x = Math.floor(b[0] / CELL); x <= Math.floor(b[2] / CELL); x++) for (let y = Math.floor(b[1] / CELL); y <= Math.floor(b[3] / CELL); y++) if (f(x * 4096 + y)) return true; return false; };
    const block = b => { cells(b, k => { const v = boxes.get(k); v ? v.push(b) : boxes.set(k, [b]); }); };
    const hits = b => cells(b, k => boxes.get(k)?.some(o => o[0] < b[2] && o[2] > b[0] && o[1] < b[3] && o[3] > b[1]));
    for (let i = 0; i < g.n; i++) {
      if (lit && !lit.has(i)) continue; // las apagadas quedan de fondo
      const s = this.side(i), [x, y] = this.screen(i);
      if (s > 6 && x > -s && y > -s && x < this.w + s && y < this.h + s) block([x - s * 0.47, y - s * 0.32, x + s * 0.47, y + s * 0.32]);
    }
    const consider = i => {
      const [x, y] = this.screen(i);
      const wide = (this.titles.get(i)?.length ?? 20) * 7, half = Math.min(66, wide / 2), tall = wide > 126 ? 32 : 16, edge = this.side(i) * 0.32 + 5;
      if (x < half + 4 || x > this.w - half - 4 || y < this.pad.top - 30 || y > this.h - this.pad.bottom + 10) return;
      const at = top => [x - half, top, x + half, top + tall];
      const spot = [at(y + edge), at(y - edge - tall)].findIndex(b => !hits(b));
      if (spot < 0) return;
      block(at(spot ? y - edge - tall : y + edge));
      this.above[spot ? 'add' : 'delete'](i);
      chosen.push(i);
    };
    const pool = this.lit ?? this.order;
    const depth = this.lit ? pool.length : Math.min(g.n, 4000);
    for (let k = 0; k < depth && chosen.length < LABELS; k++) consider(pool[k]);
    for (const l of this.labels) if (l.i >= 0 && !chosen.includes(l.i)) this.hide(l);
    for (const i of chosen) {
      if (this.labels.some(l => l.i === i)) continue;
      const title = this.titles.get(i);
      if (title === undefined) { want.push(i); this.titles.set(i, null); continue; }
      const free = title && this.labels.find(l => l.i < 0);
      if (free) { free.i = i; free.el.textContent = title; free.el.classList.add('on'); }
    }
    if (want.length) {
      this.refs(want.map(i => g.ids[i])).then(r => { if (this.g === g) { for (const x of r) this.titles.set(this.at.get(x.id), x.title); this.labelsAt = 0; this.wake(); } }, () => {});
    }
  }

  pick(x, y) {
    let best = -1, near = 26 ** 2;
    for (let i = 0; i < this.g.n; i++) {
      const [a, b] = this.screen(i), d = (a - x) ** 2 + (b - y) ** 2;
      if (d < near) { near = d; best = i; }
    }
    return best;
  }

  gestures() {
    const c = this.canvas, touches = new Map();
    let vx, vy, moved, pinch;
    const local = e => { const r = c.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
    const zoomAt = (x, y, dz) => {
      const w = this.world(x, y), z = Math.min(Math.log(170), Math.max(this.minZoom ?? 0, this.z.value + dz)), k = Math.exp(z);
      this.z.set(z);
      this.x.set(w[0] - (x - this.w / 2) / k); this.y.set(w[1] - (y - this.h / 2) / k);
    };
    c.addEventListener('pointerdown', e => {
      if (!this.g) return;
      c.setPointerCapture(e.pointerId);
      const p = local(e);
      touches.set(e.pointerId, p);
      if (touches.size === 1) {
        [this.x, this.y, this.z].forEach(s => s.set(s.value));
        vx = tracker(); vy = tracker(); moved = 0;
        const i = this.live && this.view !== 'sources' && this.mix.value === 1 ? this.pick(...p) : -1;
        this.held = i >= 0 ? { i } : null;
      } else { pinch = null; this.held = null; moved = 99; }
    });
    c.addEventListener('pointermove', e => {
      const from = touches.get(e.pointerId);
      if (!from) return;
      const p = local(e), dx = p[0] - from[0], dy = p[1] - from[1];
      touches.set(e.pointerId, p);
      if (touches.size === 1) {
        moved += Math.hypot(dx, dy);
        vx.add(p[0]); vy.add(p[1]);
        if (moved < 6) return;
        if (this.held) {
          const w = this.world(...p);
          const { i } = this.held;
          this.to[i * 2] = w[0]; this.to[i * 2 + 1] = w[1];
          this.heat = 0.5; this.wake();
        } else { this.x.set(this.x.value - dx / this.zoom); this.y.set(this.y.value - dy / this.zoom); }
      } else {
        const [a, b] = [...touches.values()], d = Math.hypot(a[0] - b[0], a[1] - b[1]), m = [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2];
        if (pinch) {
          this.x.set(this.x.value - (m[0] - pinch.m[0]) / this.zoom); this.y.set(this.y.value - (m[1] - pinch.m[1]) / this.zoom);
          zoomAt(...m, Math.log(d / pinch.d));
        }
        pinch = { d, m };
      }
    });
    const end = e => {
      if (!touches.delete(e.pointerId)) return;
      pinch = null;
      if (touches.size) return;
      const held = this.held;
      this.held = null;
      if (moved < 6 && e.type === 'pointerup') { this.onPick(this.pick(...local(e))); return; }
      if (held || reduced()) return;
      const k = this.zoom, f = 0.28; // lanzar: sigue y se frena solo
      if (moved < 99) { this.x.to(this.x.value - vx.velocity() * f / k, { velocity: -vx.velocity() / k }); this.y.to(this.y.value - vy.velocity() * f / k, { velocity: -vy.velocity() / k }); }
    };
    c.addEventListener('pointerup', end);
    c.addEventListener('pointercancel', end);
    c.addEventListener('wheel', e => { e.preventDefault(); if (this.g) zoomAt(...local(e), -e.deltaY * (e.ctrlKey ? 0.01 : 0.0016)); }, { passive: false });
    c.addEventListener('keydown', e => {
      const s = 80 / this.zoom, m = { ArrowLeft: [-s, 0], ArrowRight: [s, 0], ArrowUp: [0, -s], ArrowDown: [0, s] }[e.key];
      if (m) { this.x.to(this.x.target + m[0]); this.y.to(this.y.target + m[1]); }
      else if (e.key === '+' || e.key === '-') this.z.to(this.z.target + (e.key === '+' ? 0.4 : -0.4));
      else return;
      e.preventDefault();
    });
  }

  destroy() { this.visible = false; this.observer.disconnect(); clearTimeout(this.after); this.gl?.getExtension('WEBGL_lose_context')?.loseContext(); this.host.replaceChildren(); }
}
