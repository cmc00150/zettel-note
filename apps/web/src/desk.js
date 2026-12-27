// La mesa de trabajo: borradores que se toman mientras se lee y se procesan después.
// No son fichas: no tienen título ni número, ni salen en el cajón o el mapa hasta que se convierten.

import { h, icon } from './dom.js';
import { dressLocator, EASE, plural, readLocator, showLocator, stock, where } from './format.js';
import { CARD, KEPT, OPEN, telling } from './local.js';
import { card } from './brain.js';
import { reduced } from './motion.js';
import { quoteFromPhoto, snapshot } from './photo.js';

export function makeDesk({ store, openSheet, toast, guard, compose, changed, source, brain, openNote, cited }) {
  const words = d => [d.text, d.quote].filter(Boolean).join('\n');
  const photo = d => { const img = h('img.shot', { alt: 'Foto del borrador' }); store.imageUrl(d.image).then(u => { if (u) img.src = u; else img.replaceWith(h('p.by', {}, 'La foto todavía no ha llegado a este dispositivo.')); }, () => {}); return img; };
  const inside = d => [d.quote && h('blockquote', {}, d.quote), d.text && h('p.text', {}, d.text), d.image && photo(d)];
  const line = d => (d.text || d.quote || 'Foto sin leer').replace(/\s+/g, ' ');

  // ---------------------------------------------------------------- apuntar
  /** Apuntar algo mientras se lee, o corregirlo. */
  function jot({ from: src = null, edit = null, start = null, then } = {}) {
    const s = source(edit?.source ?? src);
    let image = edit?.image ?? '', fresh = null;
    const text = h('textarea', { id: 'zn-jot', rows: 3, value: edit?.text ?? start?.text ?? '', placeholder: 'Lo que te ha llamado la atención. Sin cuidar la forma.' });
    const quote = h('textarea', { id: 'zn-jotq', rows: 2, value: edit?.quote ?? start?.quote ?? '', placeholder: 'El fragmento exacto' });
    const at = h('input', { id: 'zn-jotat', autocomplete: 'off', value: s ? showLocator(edit ? edit.locator : store.lastPlace(s.id), s) : '' }), atLabel = h('label', { htmlFor: 'zn-jotat' });
    if (s) dressLocator(atLabel, at, s);
    const quoteBox = h('div.field', { hidden: !quote.value }, h('label', { htmlFor: 'zn-jotq' }, 'Cita'), quote);
    const setQuote = t => { quote.value = [quote.value.trim(), t].filter(Boolean).join('\n'); quoteBox.hidden = false; };
    const file = h('input', { type: 'file', accept: 'image/*', hidden: true, onchange: guard(async () => { const f = file.files[0]; file.value = ''; if (f) { fresh = await snapshot(f); drawPhoto(); } }) });
    const shot = h('div.shot-box');
    const drawPhoto = () => shot.replaceChildren(...(fresh || image ? [fresh ? h('img.shot', { alt: 'Foto', src: URL.createObjectURL(fresh) }) : photo({ image }), h('button.line', { type: 'button', onclick: () => { fresh = null; image = ''; drawPhoto(); } }, 'Quitar foto')] : []));
    drawPhoto();
    const save = h('button.solid.wide', { type: 'submit' }, edit ? 'Guardar' : 'Apuntar');
    const form = h('form.sheet-body.compose', { onsubmit: e => { e.preventDefault(); guard(async () => {
      save.disabled = true;
      try {
        const place = readLocator(at.value, s);
        if (fresh) image = await store.saveImage(fresh);
        const d = await store.saveDraft({ id: edit?.id, source: s?.id ?? null, locator: place, text: text.value, quote: quote.value, image });
        await changed();
        me.close();
        toast(edit ? 'Cambios guardados' : 'Apuntado');
        then?.(d);
      } finally { save.disabled = false; }
    })(); } },
      h('div', {}, h('h2', {}, edit ? 'Editar borrador' : 'Apuntar'), h('p.by', {}, s ? s.title : 'Sin fuente')),
      h('div.field', {}, h('label', { htmlFor: 'zn-jot' }, 'Apunte'), text), quoteBox,
      s && h('div.field.at', {}, atLabel, at),
      h('div.row', {},
        h('button.line', { type: 'button', onclick: () => quoteFromPhoto({ openSheet }, brain(), setQuote) }, icon('camera'), 'Cita con foto'),
        h('button.line', { type: 'button', onclick: () => file.click() }, 'Foto para luego'),
        quoteBox.hidden && h('button.line', { type: 'button', onclick: e => { quoteBox.hidden = false; e.currentTarget.remove(); quote.focus(); } }, 'Escribir cita')), file, shot, save);
    const me = openSheet(form, { label: edit ? 'Editar borrador' : 'Apuntar', stock: stock(s?.kind) });
    text.focus({ preventScroll: true });
  }

  // ---------------------------------------------------------------- lista de una fuente
  /** Contenido de la pestaña «Borradores» de una fuente. */
  function list(src, again) {
    const s = source(src), open = store.draftsOf(src), kept = store.draftsOf(src, KEPT);
    const row = d => h('button', { onclick: () => jot({ edit: d, then: again }) }, h('small', {}, where(d, s) || 'Sin localizar'), h('b.rough', {}, line(d)), d.image && h('small', {}, d.quote ? 'Con foto' : 'Foto por leer'));
    const keptRow = d => h('div.kept', {}, h('small', {}, where(d, s) || 'Sin localizar'), inside(d), h('button.line', { onclick: guard(async () => { await store.settleDrafts([d], OPEN); await changed(); again(); }) }, 'Volver a procesar'));
    return [
      open.length > 0 && h('button.solid.wide', { onclick: () => process({ from: src, then: again }) }, `Procesar ${plural(open.length, 'borrador', 'borradores')}`),
      open.length ? h('div.stops', {}, open.map(row)) : h('p.by.none', {}, 'Nada por procesar. Apunta mientras lees y decide después qué merece una ficha.'),
      kept.length > 0 && h('section', {}, h('h4', {}, 'Notas de lectura'), kept.map(keptRow)),
    ].filter(Boolean);
  }

  /** Borradores de los que salió una ficha, para enseñarlos en ella. */
  const origins = id => store.origins(id).map(d => h('div.kept', {}, h('small', {}, where(d, source(d.source))), inside(d)));

  // ---------------------------------------------------------------- procesar
  /** De uno en uno: hacerlo ficha, dejarlo como nota, descartarlo o pasar. Sin `from`, los de todas las fuentes. */
  function process({ from, then } = {}) {
    let queue = store.draftsOf(from).map(d => d.id), total = queue.length, done = 0, joined = new Set(), run = 0, stop = null;
    const stage = h('div.desk'), count = h('p.by', { role: 'status' }), bar = h('i');
    const body = h('div.sheet-body.process', {}, h('h2', {}, 'Procesar'), count, h('div.bar', { ariaHidden: 'true' }, bar), stage);
    const me = openSheet(body, { label: 'Procesar borradores', onClose: () => { stop?.abort(); then?.(); } });

    /** La tarjeta sale hacia donde va: arriba al cajón, a un lado a su fuente, abajo a la papelera. */
    async function leave(to) {
      const el = stage.firstElementChild;
      if (el && !reduced()) await el.animate([{ transform: 'none', opacity: 1 }, { transform: to, opacity: 0 }], { duration: 220, easing: 'cubic-bezier(.5,0,.9,.5)' }).finished.catch(() => {});
    }
    const settle = (n, to) => guard(async act => {
      await act();
      const ids = [queue[0], ...joined];
      done += n ?? ids.length;
      await leave(to);
      queue = queue.filter(id => !ids.includes(id));
      await changed();
      show();
    });
    const group = () => [queue[0], ...joined].map(id => store.drafts.get(id)).filter(Boolean);

    function finish() {
      stage.replaceChildren(h('div.empty.on-paper', {}, h('p', {}, done ? `Mesa limpia: ${plural(done, 'borrador procesado', 'borradores procesados')}.` : 'No hay nada por procesar.'), h('button.solid', { onclick: () => me.close() }, 'Listo')));
    }

    function show() {
      stop?.abort(); stop = null;
      joined = new Set();
      queue = queue.filter(id => store.drafts.get(id)?.state === OPEN); // otro dispositivo puede haberlo procesado
      total = Math.max(total, done + queue.length);
      count.textContent = queue.length ? `${plural(queue.length, 'queda', 'quedan')} por decidir` : '';
      bar.style.transform = `scaleX(${total ? done / total : 1})`;
      if (!queue.length) return finish();
      const mine = ++run, d = store.drafts.get(queue[0]), s = source(d.source);
      const paper = h('article.rough-card', { style: `--stock:${stock(s?.kind)}` });
      const drawPaper = () => {
        const g = group();
        paper.replaceChildren(h('header', {}, h('span', {}, s ? s.title : 'Sin fuente'), h('span.at', {}, where(d, s)), h('button.icon', { ariaLabel: 'Editar borrador', onclick: () => jot({ edit: store.drafts.get(d.id), then: show }) }, icon('edit'))),
          ...g.map(x => h('div.piece', {}, inside(x), x.image && !x.quote && h('button.line', { onclick: guard(async () => {
            const blob = await store.image(x.image);
            if (!blob) throw new Error('La foto todavía no ha llegado a este dispositivo');
            quoteFromPhoto({ openSheet }, brain(), guard(async t => { await store.saveDraft({ ...store.drafts.get(x.id), quote: t }); await changed(); drawPaper(); }), blob);
          }) }, icon('camera'), 'Sacar la cita de la foto'))));
        convert.textContent = g.length > 1 ? `Hacer una ficha con los ${g.length}` : 'Convertir en ficha';
      };
      const convert = h('button.solid.wide', { onclick: () => {
        const g = group();
        compose({ drafts: g, then: async note => { await settle(g.length, 'translateY(-60%) scale(.8)')(() => store.settleDrafts(g, CARD, note)); toast(`Archivada como ${store.byId.get(note)?.address ?? 'nueva ficha'}`); } });
      } });
      const others = h('div.join'), talk = h('div.talk', { hidden: true });
      drawPaper();
      const discard = () => { const g = group(); return settle(g.length, 'translateY(40%) rotate(3deg)')(async () => {
        for (const x of g) await store.removeDraft(x);
        toast(g.length > 1 ? 'Descartados' : 'Descartado', { action: 'Deshacer', run: guard(async () => { for (const x of g) await store.restoreDraft(x); queue.unshift(...g.map(x => x.id)); done -= g.length; await changed(); if (body.isConnected) show(); }) });
      }); };
      stage.replaceChildren(paper, convert, h('div.row.fates', {},
        s && h('button.line', { onclick: () => { const g = group(); settle(g.length, 'translateX(-60%)')(() => store.settleDrafts(g, KEPT)); } }, 'Dejar como nota'),
        h('button.line', { onclick: discard }, 'Descartar'),
        queue.length > 1 && h('button.line', { onclick: guard(async () => { await leave('translateX(60%)'); queue.push(queue.shift()); show(); }) }, 'Después'),
        brain()?.chat && h('button.line', { onclick: e => think(e.currentTarget, talk) }, 'Hazme preguntas')), talk, others);
      if (!reduced()) paper.animate([{ transform: 'translateY(26px) scale(.97)', opacity: 0 }, {}], { duration: 300, easing: EASE });

      /** Los que podrían ir en la misma ficha: primero los que hablan de lo mismo, si hay modelo; si no, los de al lado con palabras en común. */
      const rest = queue.slice(1).map(id => store.drafts.get(id)).filter(x => x.source === d.source);
      if (!rest.length) return;
      const drawOthers = sorted => others.replaceChildren(h('h4', {}, 'Juntar con'), ...sorted.slice(0, 6).map(x => h('button.chip', { ariaPressed: String(joined.has(x.id)), style: `--stock:${stock(s?.kind)}`, onclick: () => { joined.delete(x.id) || joined.add(x.id); drawPaper(); drawOthers(sorted); } },
        h('span.check', { ariaHidden: 'true' }), h('span.whole', {}, h('span.rough', {}, line(x)), h('small', {}, where(x, s))))));
      const mineWords = new Set(telling(words(d)));
      const score = x => telling(words(x)).filter(w => w.length > 3 && mineWords.has(w)).length * 3 - (d.locator != null && x.locator != null ? Math.min(4, Math.abs(x.locator - d.locator) / 10) : 2);
      drawOthers([...rest].sort((a, b) => score(b) - score(a)));
      const b = brain();
      if (b?.model && b.up && words(d)) b.rank([words(d), ...rest.slice(0, 40).map(words)]).then(order => { if (mine === run && !joined.size) drawOthers(order.map(i => rest[i])); }, () => {});
    }

    /** El modelo pregunta; las respuestas las pone quien escribe. */
    const think = guard(async (btn, box) => {
      stop?.abort(); stop = new AbortController();
      const b = brain(), g = group(), q = g.map(words).join('\n'), signal = stop.signal;
      btn.disabled = true; box.hidden = false;
      box.replaceChildren(h('p.by', { role: 'status' }, 'Buscando con qué chocan…'));
      try {
        const notes = q ? await b.context(q, 4) : [];
        const own = { title: 'Mi apunte', text: g.map(x => x.text).join('\n'), quote: g.map(x => x.quote).join('\n'), source: source(g[0].source)?.title ?? '' };
        let text = '';
        const out = h('p.said');
        for await (const t of b.ask('questions', '', [own, ...notes.map(n => card(n, source(n.source)))], signal)) { text += t; if (!out.isConnected) box.replaceChildren(out); out.replaceChildren(...cited(text, [null, ...notes])); }
        if (!text.trim()) throw new Error('El modelo no ha contestado nada');
      } catch (e) { if (e.name !== 'AbortError') { box.hidden = true; throw e; } } finally { btn.disabled = false; }
    });
    show();
  }

  return { jot, list, origins, process };
}
