// Colores, cifras y posiciones: lo que comparten todas las pantallas.

import { KINDS } from './kinds.js';

// Colores de cartulina de fichero, uno por tipo de fuente. El último, sin fuente.
export const STOCK = { book: '#f4d667', article: '#93c9ea', podcast: '#f297a3', video: '#a3d18c', document: '#f3b57d', none: '#f3f4ee' };
export const stock = k => STOCK[k] ?? STOCK.none;
export const nf = new Intl.NumberFormat('es-ES', { useGrouping: 'always' });
export const plural = (n, one, many) => `${nf.format(n)} ${n === 1 ? one : many}`;
export const clock = s => (s >= 3600 ? `${Math.floor(s / 3600)}:${String(Math.floor(s % 3600 / 60)).padStart(2, '0')}` : Math.floor(s / 60)) + `:${String(s % 60).padStart(2, '0')}`;
export const where = (n, src) => n.locator == null ? '' : src && KINDS[src.kind].timed ? `min ${clock(n.locator)}` : `p. ${n.locator}`;
export const EASE = 'cubic-bezier(.2,.9,.25,1)';

/** Campo «Página» o «Minuto», según la fuente. */
export function dressLocator(label, input, src) {
  const t = KINDS[src.kind].timed;
  label.textContent = t ? 'Minuto' : 'Página'; input.placeholder = t ? '12:30' : '124'; input.inputMode = t ? 'text' : 'numeric';
}
export const showLocator = (v, src) => v == null ? '' : src && KINDS[src.kind].timed ? clock(v) : String(v);
export function readLocator(text, src) {
  const t = text.trim();
  if (!t || !src) return null;
  const timed = KINDS[src.kind].timed;
  if (!(timed ? /^\d+(:[0-5]?\d){0,2}$/ : /^\d+$/).test(t)) throw new Error(timed ? 'Escribe el minuto así: 12:30' : 'La página tiene que ser un número');
  const p = t.split(':').map(Number);
  // «12» en un vídeo es el minuto 12, no el segundo 12.
  return timed ? (p.length === 1 ? p[0] * 60 : p.reduce((a, b) => a * 60 + b)) : p[0];
}
