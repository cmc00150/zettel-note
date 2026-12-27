// Preguntar al fichero: se buscan las fichas que hablan de ello y un modelo responde
// solo con esas, diciendo de cuál sale cada cosa.

import { card } from './brain.js';
import { h } from './dom.js';
import { EASE, stock } from './format.js';
import { reduced } from './motion.js';

/** Convierte los [2] de una respuesta en botones que abren esa ficha. `notes[1]` es la [2]. */
export function citer(openNote) {
  return (text, notes) => text.split(/(\[\d+(?:\s*[,y]\s*\d+)*\])/).flatMap(t => {
    if (!/^\[\d/.test(t)) return t;
    return t.match(/\d+/g).map(d => notes[+d - 1]).filter(Boolean).map(n => h('button.cite', { ariaLabel: `Ficha ${n.address}, ${n.title}`, onclick: e => openNote(n.id, e.currentTarget) }, n.address));
  });
}

export function openAsk({ openSheet, brain, source, openNote, cited, question = '' }) {
  let stop = null;
  const q = h('textarea', { id: 'zn-ask', rows: 2, value: question, placeholder: '¿Qué dicen mis fichas sobre…?', onkeydown: e => { if (e.key === 'Enter' && !e.shiftKey) { e.preventDefault(); ask(); } } });
  const go = h('button.solid.wide', { type: 'submit' }, 'Preguntar'), state = h('p.by', { role: 'status' }), out = h('div.answer'), used = h('div.used');
  const body = h('form.sheet-body.compose', { onsubmit: e => { e.preventDefault(); stop ? stop.abort() : ask(); } },
    h('h2', {}, 'Pregunta a tu fichero'), h('div.field', {}, h('label', { htmlFor: 'zn-ask' }, 'Pregunta'), q), go, state, out, used);
  openSheet(body, { label: 'Pregunta a tu fichero', onClose: () => stop?.abort() });
  if (question) ask(); else q.focus({ preventScroll: true });

  async function ask() {
    const b = brain(), text = q.value.trim();
    if (!text || stop) return;
    const mine = stop = new AbortController();
    go.textContent = 'Parar';
    out.replaceChildren(); used.replaceChildren(); state.classList.remove('bad');
    let said = '';
    try {
      if (!b?.chat) throw new Error('Ahora mismo no hay ningún modelo que responda. Elige uno en los ajustes');
      state.textContent = 'Buscando las fichas que hablan de esto…';
      const notes = await b.context(text);
      if (mine.signal.aborted) return;
      if (!notes.length) { state.textContent = 'Ninguna ficha habla de esto, así que no hay con qué responder.'; return; }
      state.textContent = `Leyendo ${notes.length === 1 ? 'una ficha' : `${notes.length} fichas`}. La primera vez tarda más: hay que cargar el modelo.`;
      const chips = cites => used.replaceChildren(h('h4', {}, 'Fichas consultadas'), ...notes.map((n, i) => [cites.has(i), n]).sort((a, c) => c[0] - a[0]).map(([hit, n]) =>
        h(`button.chip${hit || !cites.size ? '' : '.faint'}`, { type: 'button', style: `--stock:${stock(source(n.source)?.kind)}`, onclick: e => openNote(n.id, e.currentTarget) }, h('b', {}, n.address), h('span', {}, n.title, hit && h('small', {}, 'Citada en la respuesta')))));
      chips(new Set());
      if (!reduced()) [...used.querySelectorAll('.chip')].forEach((c, i) => c.animate([{ transform: 'translateY(12px)', opacity: 0 }, {}], { duration: 260, delay: i * 35, easing: EASE, fill: 'backwards' }));
      let due = 0;
      const paint = () => { due = 0; out.replaceChildren(...said.trim().split(/\n{2,}/).map(p => h('p', {}, cited(p, notes)))); };
      for await (const t of b.ask('answer', text, notes.map(n => card(n, source(n.source))), mine.signal)) { said += t; due ||= requestAnimationFrame(paint); }
      cancelAnimationFrame(due); paint();
      if (!said.trim()) throw new Error('El modelo no ha contestado nada. Prueba a preguntarlo de otra forma');
      const hits = new Set([...said.matchAll(/\[([\d\s,y]+)\]/g)].flatMap(m => m[1].match(/\d+/g).map(x => x - 1)).filter(i => notes[i]));
      chips(hits);
      state.textContent = `${hits.size ? '' : 'La respuesta no cita ninguna ficha: desconfía. '}Escrito por ${b.chat} ${b.place === 'server' ? 'en el servidor' : 'en este equipo'}. Comprueba las fichas antes de fiarte.`;
    } catch (e) {
      if (e.name === 'AbortError') state.textContent = said ? 'Parada a medias.' : '';
      else { state.textContent = e.message; state.classList.add('bad'); }
    } finally { if (stop === mine) stop = null; go.textContent = 'Preguntar'; }
  }
}
