// Texto de un trozo de foto. Con servidor lo hace su Tesseract; sin él, el mismo
// motor en WebAssembly dentro del dispositivo. Los dos devuelven el mismo TSV.

const VERSION = '7.0.0', CDN = `https://cdn.jsdelivr.net/npm`;
let engine = null;

/** Nada espera para siempre: si algo no contesta, se dice. */
const limit = (promise, ms, text) => {
  let t;
  return Promise.race([promise, new Promise((_, no) => { t = setTimeout(() => no(new Error(text)), ms); })]).finally(() => clearTimeout(t));
};

/** El diccionario español va con la app. El motor se descarga la primera vez, salvo que esté en vendor/tesseract. */
async function start() {
  const base = new URL('../vendor/', import.meta.url);
  const local = (await fetch(new URL('tesseract/tesseract.min.js', base), { method: 'HEAD' }).catch(() => null))?.ok;
  const from = local ? new URL('tesseract', base).href : `${CDN}/tesseract.js@${VERSION}/dist`;
  if (!window.Tesseract) await new Promise((ok, no) => {
    const s = document.createElement('script');
    s.src = `${from}/tesseract.min.js`;
    s.onload = ok; s.onerror = () => { s.remove(); no(new Error('El lector de texto se descarga la primera vez y ahora no hay conexión')); };
    document.head.append(s);
  });
  const { data } = await (await fetch(new URL('spa.json', base))).json();
  const dictionary = URL.createObjectURL(new Blob([Uint8Array.from(atob(data), c => c.charCodeAt(0))]));
  // createWorker añade «/spa.traineddata» a la ruta: la almohadilla hace que se ignore.
  // Y si algo falla al arrancar no lo cuenta: solo se entera errorHandler.
  const worker = await new Promise((ok, no) => {
    window.Tesseract.createWorker('spa', 1, {
      workerPath: `${from}/worker.min.js`, corePath: local ? from : `${CDN}/tesseract.js-core@${VERSION}`,
      langPath: `${dictionary}#`, cacheMethod: 'none', gzip: false, errorHandler: e => no(new Error(`El lector de texto no arranca: ${e}`)),
    }).then(ok, no);
  });
  URL.revokeObjectURL(dictionary);
  await worker.setParameters({ tessedit_pageseg_mode: '6' }); // un bloque de texto, que es lo que se recorta
  return worker;
}

/** Arranca el motor antes de que haga falta, mientras se hace la foto. */
export function prepare(remote) {
  if (remote?.ocr || engine) return;
  const mine = engine = { ready: false };
  mine.worker = limit(start(), 60000, 'El lector de texto tarda demasiado en descargarse. Prueba con mejor conexión');
  mine.worker.then(() => { mine.ready = true; }, () => { if (engine === mine) engine = null; });
}
export const preparing = remote => !remote?.ocr && !engine?.ready;

export async function read(image, remote) {
  if (remote?.ocr) { try { return words(await limit(remote.read(image), 20000, 'el servidor no contesta')); } catch (e) { console.warn('OCR del servidor:', e.message); } }
  prepare();
  const mine = engine, worker = await mine.worker;
  try { return words((await limit(worker.recognize(image, {}, { tsv: true, text: false }), 30000, 'Ha tardado demasiado. Marca un trozo más corto')).data.tsv); }
  catch (e) { worker.terminate(); if (engine === mine) engine = null; throw e instanceof Error ? e : new Error('No se ha podido leer ese trozo'); }
}

/** TSV → [{ text, x, y, w, h, line }], en orden de lectura. */
export function words(tsv) {
  return tsv.split('\n').map(r => r.split('\t')).filter(c => c[0] === '5' && +c[10] > 20 && c[11]?.trim())
    .map(c => ({ text: c[11].trim(), line: c.slice(1, 5).join('.'), x: +c[6], y: +c[7], w: +c[8], h: +c[9] }));
}

/**
 * Ordena palabras leídas en trozos distintos: junta los trozos de un mismo renglón
 * y los pone de arriba abajo. Compara por las palabras más próximas entre sí,
 * porque en una foto torcida el principio y el final de un renglón no están a la misma altura.
 */
export function inOrder(list) {
  const by = {}, mid = w => w.y + w.h / 2;
  for (const w of list) (by[w.line] ??= []).push(w);
  const lines = Object.values(by);
  const gap = (a, b) => { // cuánto queda b por debajo de a, en alturas de letra; 0 si es el mismo renglón
    let best = [Infinity, 0];
    for (const p of a) for (const q of b) { const d = Math.max(0, q.x - p.x - p.w, p.x - q.x - q.w); if (d < best[0]) best = [d, (mid(q) - mid(p)) / Math.max(p.h, q.h)]; }
    return Math.abs(best[1]) < 0.55 ? 0 : best[1];
  };
  const out = [];
  for (const l of lines) { const same = out.find(o => gap(o, l) === 0); same ? same.push(...l) : out.push([...l]); }
  out.sort((a, b) => -gap(a, b));
  return out.map(l => l.sort((a, b) => a.x - b.x));
}

/** Une los renglones; recompone las palabras partidas con guion. */
export function join(lines) {
  let out = '';
  for (const l of lines) {
    const text = l.map(w => w.text).join(' ');
    out = /\p{L}[-‐¬]$/u.test(out) && /^\p{Ll}/u.test(text) ? out.slice(0, -1) + text : out + (out ? ' ' : '') + text;
  }
  return out;
}

/** Palabras que toca un trazo. Vale pasar por encima o subrayar por debajo. */
export function under(list, points) {
  const hit = new Set();
  for (const [x, y] of points) {
    let best = null, near = Infinity;
    for (const w of list) {
      if (x < w.x - 3 || x > w.x + w.w + 3) continue;
      // Un subrayado cae bajo la línea: se mide desde un poco más abajo del centro.
      const d = Math.abs(y - (w.y + w.h * 0.62)) / Math.max(w.h, 8);
      if (d < 0.95 && d < near) { near = d; best = w; }
    }
    if (best) hit.add(best);
  }
  return hit;
}
