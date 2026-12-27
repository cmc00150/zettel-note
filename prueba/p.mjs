const [t] = (await (await fetch('http://127.0.0.1:9222/json')).json()).filter(x => x.type === 'page');
console.log(t.url);
const ws = new WebSocket(t.webSocketDebuggerUrl); await new Promise(r => ws.onopen = r);
const js = `(async () => { const wait = ms => new Promise(r => setTimeout(r, ms)), q = s => document.querySelector(s), out = [];
 const { tauriLink } = await import('/src/link.js'), { Api } = await import('/src/api.js'), l = tauriLink(window.__TAURI__.core), a = new Api({ url: 'x', send: l.send });
 out.push('nombre ' + l.name);
 q('button.server').click(); await wait(800);
 q('#zn-code').value = '${process.env.CODE}'; const t0 = performance.now(); q('.server-box form:not([hidden]) button.solid').click();
 for (let i = 0; i < 200 && !q('.devices li') && !q('.toasts .bad'); i++) await wait(200);
 out.push('vincular ' + Math.round(performance.now() - t0) + ' ms ' + (q('.toasts')?.innerText ?? ''));
 out.push('dispositivos ' + [...document.querySelectorAll('.devices li')].map(x => x.innerText).join(' | '));
 q('.switch').click(); await wait(8000);
 out.push(q('#zn-sync-d').textContent + ' · ' + (await window.zettel.store.stats()).notes + ' fichas · ' + JSON.stringify((await l.state()).via));
 try {
 await a.json('POST', 'sync', { server: '', since: 0, sources: [], notes: [], drafts: [{ id: 'borrador12345', rev: 0, text: 'x', image: 'abcdefgh1234', created: 1, updated: 1, state: 0 }] });
 const img = new Uint8Array(1e6); for (let i = 0; i < img.length; i += 65536) crypto.getRandomValues(img.subarray(i, Math.min(i + 65536, img.length))); img.set([255, 216, 255]);
 const t = performance.now(); await a.call('PUT', 'blobs/abcdefgh1234', new Blob([img]), { type: 'image/jpeg' });
 const back = new Uint8Array(await (await a.call('GET', 'blobs/abcdefgh1234')).arrayBuffer());
 out.push('foto de 1 MB igual: ' + (back.length === img.length && back.every((x, i) => x === img[i])) + ', ida y vuelta ' + Math.round(performance.now() - t) + ' ms');
 } catch (e) { out.push('foto: ' + e.message); }
 return out.join('\\n'); })()`;
ws.send(JSON.stringify({ id: 1, method: 'Runtime.evaluate', params: { expression: js, awaitPromise: true, returnByValue: true } }));
const m = await new Promise(r => ws.onmessage = e => r(JSON.parse(e.data)));
const v = m.result?.result?.value; console.log('=== ' + (v ?? JSON.stringify(m)));
process.exit(/igual: true/.test(v) && /34 fichas/.test(v) ? 0 : 1);
