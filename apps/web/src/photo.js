// Sacar una cita de una foto o captura. El dedo marca y solo se lee ese trozo:
// se recorta alrededor de la marca, con un renglón de margen, y se deja lo marcado.
// Subrayar por debajo o pasar por encima vale igual.

import { h, icon } from './dom.js';
import { inOrder, join, prepare, preparing, read, under } from './ocr.js';

const MAX = 3000;

/** Foto → lienzo, ya girada según la cámara y a un tamaño manejable. */
async function toCanvas(file, max = MAX) {
  let img;
  try { img = await createImageBitmap(file, { imageOrientation: 'from-image' }); } catch { throw new Error('Este archivo no es una imagen que se pueda abrir'); }
  const k = Math.min(1, max / Math.max(img.width, img.height));
  const c = h('canvas', { width: Math.round(img.width * k), height: Math.round(img.height * k) });
  c.getContext('2d').drawImage(img, 0, 0, c.width, c.height);
  img.close();
  return c;
}
const toJpeg = (c, q) => new Promise((ok, no) => c.toBlob(b => b ? ok(b) : no(new Error('No se ha podido guardar la imagen')), 'image/jpeg', q));

/** Portada: pequeña, para que sincronice rápido. */
export async function cover(file) { return toJpeg(await toCanvas(file, 640), 0.84); }

/** Foto de un borrador, para leerla más tarde: con detalle de sobra para la letra pequeña. */
export async function snapshot(file) { return toJpeg(await toCanvas(file, 2200), 0.8); }

/** Quita sombras y amarillos: divide cada punto por el brillo de su alrededor. */
function clean(src) {
  const { width: w, height: ht } = src, out = h('canvas', { width: w, height: ht }), g = out.getContext('2d', { willReadFrequently: true });
  g.drawImage(src, 0, 0);
  const img = g.getImageData(0, 0, w, ht), d = img.data, small = h('canvas', { width: Math.max(2, w >> 5), height: Math.max(2, ht >> 5) });
  let sum = 0;
  for (let i = 0; i < d.length; i += 4) { const v = d[i] * 0.3 + d[i + 1] * 0.59 + d[i + 2] * 0.11; d[i] = v; sum += v; }
  const dark = sum / (d.length / 4) < 105; // captura en modo oscuro: se invierte
  for (let i = 0; i < d.length; i += 4) d[i + 1] = d[i + 2] = d[i] = dark ? 255 - d[i] : d[i];
  g.putImageData(img, 0, 0);
  const s = small.getContext('2d'), b = h('canvas', { width: w, height: ht }).getContext('2d', { willReadFrequently: true });
  s.imageSmoothingQuality = b.imageSmoothingQuality = 'high';
  s.drawImage(out, 0, 0, small.width, small.height);
  b.drawImage(small, 0, 0, w, ht);
  const bg = b.getImageData(0, 0, w, ht).data;
  for (let i = 0; i < d.length; i += 4) { const v = Math.min(1, d[i] / Math.max(24, bg[i])), e = Math.max(0, Math.min(255, (v - 0.35) * 420)); d[i] = d[i + 1] = d[i + 2] = e; }
  g.putImageData(img, 0, 0);
  return out;
}

/** Distancia entre renglones alrededor de una marca: el ritmo con que se repiten claro y oscuro. */
function pitch(page, box) {
  const w = Math.min(360, page.width), half = Math.round(page.height * 0.13), x = Math.max(0, Math.min(page.width - w, (box.x0 + box.x1) / 2 - w / 2)), y = Math.max(0, (box.y0 + box.y1) / 2 - half), h = Math.min(page.height - y, half * 2);
  const d = page.getContext('2d', { willReadFrequently: true }).getImageData(x, y, w, h).data, rows = new Float32Array(Math.floor(h));
  for (let j = 0; j < rows.length; j++) { let t = 0; for (let i = 0; i < w; i++) t += d[(j * w + i) * 4 + 1]; rows[j] = t / w; }
  const flat = rows.map((v, j) => { let t = 0, c = 0; for (let k = Math.max(0, j - 60); k < Math.min(rows.length, j + 61); k++) { t += rows[k]; c++; } return v - t / c; });
  const score = lag => { let t = 0; for (let j = lag; j < flat.length; j++) t += flat[j] * flat[j - lag]; return t / (flat.length - lag); };
  const zero = score(0), s = Array.from({ length: Math.min(200, rows.length >> 1) }, (_, l) => score(l) / (zero || 1));
  for (let l = 14; l < s.length - 1; l++) if (s[l] > 0.25 && s[l] >= s[l - 1] && s[l] > s[l + 1] && s[l] > 0.75 * Math.max(...s.slice(l))) return l;
  return page.height / 30;
}

/** `ui.openSheet` abre la hoja; `done(texto)` recibe la cita. Con `given` se salta la elección de foto. */
export function quoteFromPhoto(ui, remote, done, given = null) {
  let page, marks, words = [], regions = [], chosen = new Set(), strokes = [], turn = 0, file;
  prepare(remote);
  const text = h('textarea', { id: 'zn-found', rows: 3, placeholder: 'Aquí aparecerá la cita' });
  const status = h('p.by.reading', { role: 'status' }), hint = h('p.by', { hidden: true }, 'Pasa el dedo por lo que quieras citar y repásalo para quitarlo. Con dos dedos acercas y mueves la página.');
  const stage = h('div.page', { hidden: true }), paper = h('div.paper');
  stage.append(paper);
  const input = capture => h('input', { type: 'file', accept: 'image/*', hidden: true, ...(capture && { capture: 'environment' }), onchange: e => { const f = e.target.files[0]; e.target.value = ''; if (f) open(f); } });
  const camera = input(true), gallery = input(false);
  const pickers = h('div.row', {}, h('button.solid', { type: 'button', onclick: () => camera.click() }, icon('camera'), 'Hacer foto'), h('button.line', { type: 'button', onclick: () => gallery.click() }, 'Elegir imagen'), camera, gallery);
  const use = h('button.solid.wide', { type: 'button', onclick: () => { done(text.value.trim()); sheet.close(); } }, 'Usar esta cita');
  const tools = h('div.row', {}, h('button.line', { type: 'button', onclick: () => { chosen.clear(); strokes = []; draw(); } }, 'Borrar marcas'),
    h('button.line', { type: 'button', onclick: () => { turn = (turn + 1) % 4; open(file); } }, 'Girar'), h('button.line', { type: 'button', onclick: () => gallery.click() }, 'Otra imagen'));
  const after = h('div.after', { hidden: true }, tools, h('div.field', {}, h('label', { htmlFor: 'zn-found' }, 'Cita'), text), use);
  const intro = h('p.by', {}, 'Haz una foto a la página o elige una captura. Después pasa el dedo por lo que quieras citar y se lee solo eso. También puedes pegar una imagen.');
  const sheet = ui.openSheet(h('div.sheet-body.compose', {}, h('h2', {}, 'Cita desde una foto'), intro, pickers, hint, stage, status, after), { label: 'Cita desde una foto' });
  sheet.sheet.addEventListener('paste', e => { const f = [...e.clipboardData.files].find(f => f.type.startsWith('image/')); if (f) { e.preventDefault(); open(f); } });

  let view = { x: 0, y: 0, k: 1 }, base = 1, run = 0, live = null, shown = '';
  const place = () => { paper.style.transform = `translate3d(${view.x}px,${view.y}px,0) scale(${view.k * base})`; };

  async function open(f) {
    const mine = ++run;
    if (f !== file) turn = 0;
    file = f; words = []; regions = []; chosen = new Set(); strokes = [];
    try {
      page = await toCanvas(f);
      if (turn) {
        const o = page, side = turn % 2; page = h('canvas', { width: side ? o.height : o.width, height: side ? o.width : o.height });
        const g = page.getContext('2d'); g.translate(page.width / 2, page.height / 2); g.rotate(turn * Math.PI / 2); g.drawImage(o, -o.width / 2, -o.height / 2);
      }
      if (mine !== run) return;
      marks = h('canvas', { width: page.width, height: page.height });
      paper.replaceChildren(page, marks);
      paper.style.width = `${page.width}px`; paper.style.height = `${page.height}px`;
      stage.hidden = after.hidden = false; pickers.hidden = intro.hidden = true;
      base = stage.clientWidth / page.width;
      stage.style.height = `${Math.min(page.height * base, innerHeight * 0.5)}px`;
      view = { x: 0, y: 0, k: 1 }; place(); draw();
      status.textContent = '';
      hint.hidden = false;
    } catch (e) { if (mine === run) { status.textContent = e.message; pickers.hidden = false; } }
  }

  /** Recorta alrededor de unas marcas, lee y se queda con las palabras marcadas. */
  async function look(group, mine) {
    const pts = group.flat(), box = { x0: Infinity, y0: Infinity, x1: 0, y1: 0 };
    for (const [x, y] of pts) { box.x0 = Math.min(box.x0, x); box.x1 = Math.max(box.x1, x); box.y0 = Math.min(box.y0, y); box.y1 = Math.max(box.y1, y); }
    const line = pitch(page, box), k = Math.max(0.4, Math.min(3, 48 / line)); // a este tamaño el motor acierta más y va rápido
    const x = Math.max(0, Math.floor(box.x0 - line * 4)), y = Math.max(0, Math.floor(box.y0 - line * 1.4)), w = Math.min(page.width, Math.ceil(box.x1 + line * 4)) - x, ht = Math.min(page.height, Math.ceil(box.y1 + line * 1.4)) - y;
    const crop = h('canvas', { width: Math.max(8, Math.round(w * k)), height: Math.max(8, Math.round(ht * k)) }), g = crop.getContext('2d');
    g.imageSmoothingQuality = 'high';
    g.drawImage(page, x, y, w, ht, 0, 0, crop.width, crop.height);
    const found = await read(await toJpeg(clean(crop), 0.92), remote);
    if (mine !== run) return 0;
    const id = regions.push({ x, y, w, h: ht });
    for (const f of found) {
      // Las que toca el borde del recorte están cortadas, salvo que ahí acabe la foto.
      if ((f.x < 3 && x > 0) || (f.x + f.w > crop.width - 3 && x + w < page.width)) continue;
      const n = { text: f.text, line: `${id}:${f.line}`, x: x + f.x / k, y: y + f.y / k, w: f.w / k, h: f.h / k }, cx = n.x + n.w / 2, cy = n.y + n.h / 2;
      if (!words.some(o => cx > o.x && cx < o.x + o.w && cy > o.y && cy < o.y + o.h)) words.push(n);
    }
    const hit = under(words, pts);
    for (const n of hit) chosen.add(n);
    return hit.size;
  }

  let timer, busy = false;
  /** Lee lo pendiente en cuanto se deja de marcar. Las marcas que se tocan van en el mismo recorte. */
  async function flush() {
    if (busy || !strokes.length) return;
    busy = true;
    const mine = run, todo = strokes.slice(), groups = [];
    const near = (a, b) => a.some(p => b.some(q => Math.abs(p[0] - q[0]) < 80 && Math.abs(p[1] - q[1]) < page.height / 14));
    for (const s of todo) { const g = groups.find(g => g.some(o => near(o, s))); g ? g.push(s) : groups.push([s]); }
    const wait = setInterval(() => { if (mine === run) status.textContent = preparing(remote) ? 'Preparando el lector. Solo pasa la primera vez…' : 'Leyendo lo marcado…'; }, 150);
    let got = 0, error = null;
    for (const g of groups) { try { got += await look(g, mine); } catch (e) { error = e; break; } if (mine === run) { strokes = strokes.filter(s => !g.includes(s)); draw(); } }
    clearInterval(wait);
    busy = false;
    if (mine !== run) return flush();
    if (error) { strokes = strokes.filter(s => !todo.includes(s)); status.textContent = error.message; }
    else status.textContent = got ? '' : 'Ahí no encuentro texto. Acerca la página con dos dedos, o prueba con más luz.';
    draw();
    if (strokes.length) flush();
  }

  function draw() {
    const g = marks.getContext('2d'), lines = inOrder([...chosen]);
    g.clearRect(0, 0, marks.width, marks.height);
    g.strokeStyle = g.fillStyle = '#ffd83d';
    g.lineWidth = 20 / (base * view.k); g.lineCap = g.lineJoin = 'round';
    for (const s of live ? [...strokes, live] : strokes) { g.beginPath(); s.forEach(([x, y], i) => i ? g.lineTo(x, y) : g.moveTo(x, y)); g.stroke(); }
    for (const l of lines) l.forEach((w, i) => { // rellena también el hueco hasta la palabra siguiente
      const n = l[i + 1], end = n && n.x - w.x - w.w < w.h * 2 ? n.x : w.x + w.w + 3;
      g.fillRect(w.x - 3, w.y - w.h * 0.12, end - w.x + 3, w.h * 1.24);
    });
    const now = join(lines);
    if (now !== shown) { shown = now; text.value = now; } // lo corregido a mano se respeta hasta la siguiente marca
    use.disabled = !text.value.trim();
  }
  text.addEventListener('input', () => { use.disabled = !text.value.trim(); });

  // Un dedo marca, dos acercan y mueven.
  const fingers = new Map();
  let pinch = null;
  const at = e => { const r = stage.getBoundingClientRect(), k = base * view.k; return [(e.clientX - r.left - view.x) / k, (e.clientY - r.top - view.y) / k]; };
  const extend = p => {
    const a = live.at(-1), n = Math.max(1, Math.ceil(Math.hypot(p[0] - a[0], p[1] - a[1]) / 4));
    for (let i = 1; i <= n; i++) live.push([a[0] + (p[0] - a[0]) * i / n, a[1] + (p[1] - a[1]) * i / n]);
    draw();
  };
  /** Si la zona ya se leyó, responde al instante; repasar algo marcado lo desmarca. */
  const settle = s => {
    const known = s.filter(([x, y]) => regions.some(r => x > r.x && x < r.x + r.w && y > r.y && y < r.y + r.h)).length > s.length * 0.9, hit = known ? under(words, s) : new Set();
    if (hit.size) { const off = [...hit].every(w => chosen.has(w)); for (const w of hit) off ? chosen.delete(w) : chosen.add(w); }
    else { strokes.push(s); status.textContent = 'Leyendo lo marcado…'; clearTimeout(timer); timer = setTimeout(flush, 350); }
    draw();
  };
  stage.addEventListener('pointerdown', e => {
    stage.setPointerCapture(e.pointerId);
    fingers.set(e.pointerId, e);
    clearTimeout(timer);
    if (fingers.size === 1) { live = [at(e)]; draw(); } else { live = null; pinch = null; draw(); } // era un pellizco, no una marca
  });
  stage.addEventListener('pointermove', e => {
    const was = fingers.get(e.pointerId);
    if (!was) return;
    if (fingers.size === 1) { if (live) extend(at(e)); fingers.set(e.pointerId, e); return; }
    fingers.set(e.pointerId, e);
    const [a, b] = [...fingers.values()], r = stage.getBoundingClientRect(), d = Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY), m = [(a.clientX + b.clientX) / 2 - r.left, (a.clientY + b.clientY) / 2 - r.top];
    if (pinch) zoom(m, d / pinch.d, m[0] - pinch.m[0], m[1] - pinch.m[1]);
    pinch = { d, m };
  });
  const lift = e => {
    fingers.delete(e.pointerId); pinch = null; fingers.clear();
    const s = live;
    live = null;
    if (s && e.type === 'pointerup') settle(s); else if (strokes.length) timer = setTimeout(flush, 350);
  };
  stage.addEventListener('pointerup', lift); stage.addEventListener('pointercancel', lift);
  stage.addEventListener('wheel', e => { e.preventDefault(); const r = stage.getBoundingClientRect(); if (e.ctrlKey) zoom([e.clientX - r.left, e.clientY - r.top], Math.exp(-e.deltaY * 0.01), 0, 0); else zoom([0, 0], 1, -e.deltaX, -e.deltaY); }, { passive: false });
  function zoom([x, y], by, dx, dy) {
    const k = Math.max(1, Math.min(6, view.k * by)), q = k / view.k;
    view = { k, x: x - (x - view.x) * q + dx, y: y - (y - view.y) * q + dy };
    view.x = Math.min(0, Math.max(stage.clientWidth - page.width * base * k, view.x));
    view.y = Math.min(0, Math.max(Math.min(0, stage.clientHeight - page.height * base * k), view.y));
    place();
  }
  if (given) open(given);
  return { open };
}
