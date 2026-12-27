// Cliente de la API de Zettel Note. Vale para el servidor y para los modelos de la app de escritorio.

export class Api {
  /** `send` sustituye a `fetch` cuando no se llega por una dirección (ver link.js); `url` solo identifica entonces al servidor. */
  constructor({ url, token = '', send }, name = 'el servidor') {
    Object.assign(this, { url: url.replace(/\/+$/, ''), token, name });
    this.send = send ?? ((path, opts) => fetch(`${this.url}/api/${path}`, opts));
  }

  async call(method, path, body, { type = 'application/json', signal } = {}) {
    let res;
    try {
      res = await this.send(path, {
        method, signal, body: type === 'application/json' && body ? JSON.stringify(body) : body,
        headers: { ...(this.token && { Authorization: `Bearer ${this.token}` }), ...(body && { 'Content-Type': type }) },
      });
    } catch (e) { throw e.name === 'AbortError' ? e : new Error(`No se llega a ${this.name}`.replace('a el ', 'al ')); }
    if (res.status === 401) throw new Error('El token no es correcto');
    if (!res.ok) throw new Error((await res.json().catch(() => ({}))).error ?? `${this.name} respondió ${res.status}`);
    return res;
  }
  async json(...a) { return (await this.call(...a)).json(); }

  /** Respuesta que llega por líneas JSON. */
  async *lines(...a) {
    const reader = (await this.call(...a)).body.pipeThrough(new TextDecoderStream()).getReader();
    let rest = '';
    for (;;) {
      const { value, done } = await reader.read();
      if (done) return;
      const v = (rest + value).split('\n');
      rest = v.pop();
      for (const l of v) if (l) yield JSON.parse(l);
    }
  }
}
