// Le runtime des plugins dans QuickJS : le même `thermobox` que dans le client Angular
// (plugins/plugin-runtime.ts), asynchrone, ses appels passés à l'application par __post
// (JSON), ses réponses et ses événements reçus par __receive. Aucun accès au réseau, aux
// fichiers ni au système : QuickJS n'a que le langage, et l'application vérifie chaque appel.
(() => {
  'use strict';
  const post = globalThis.__post;
  delete globalThis.__post;
  const META = Object.freeze(__META__);
  let seq = 0;
  const pending = new Map();
  const send = (m) => post(JSON.stringify(m));
  const call = (method, ...args) => new Promise((resolve, reject) => {
    const id = ++seq;
    pending.set(id, { resolve, reject });
    send({ t: 'call', id, method, args });
  });

  const views = new Map();
  const viewOf = (id, instance, context) => Object.freeze({
    id, instance, context: context ?? null,
    show: (tree) => call('ui.show', instance, tree),
    render: (html) => call('ui.render', instance, String(html)),
    close: () => call('ui.closeView', instance),
  });
  const listeners = new Map();
  const emit = (name, data) => (listeners.get(name) || []).forEach((f) => { try { f(data); } catch (e) { console.error(e); } });

  async function onEvent(name, d) {
    if (name === 'view:open' || name === 'view:close' || name === 'view:action') {
      const v = views.get(d.view);
      if (!v) return;
      const view = viewOf(d.view, d.instance, d.context);
      try {
        if (name === 'view:open' && v.handlers.open) await v.handlers.open(view);
        if (name === 'view:close' && v.handlers.close) await v.handlers.close(view);
        if (name === 'view:action') {
          const f = v.handlers.actions && v.handlers.actions[d.action];
          if (f) await f(view, { action: d.action, values: d.values || {}, data: d.data || {} });
        }
      } catch (e) {
        console.error(e);
        call('ui.toast', String((e && e.message) || e), 'error');
      }
      return;
    }
    emit(name, d);
  }

  Object.defineProperty(globalThis, '__receive', {
    value: (json) => {
      const m = JSON.parse(json);
      if (m.t === 'reply') {
        const p = pending.get(m.id);
        if (!p) return;
        pending.delete(m.id);
        m.ok ? p.resolve(m.value) : p.reject(new Error(m.error));
      } else if (m.t === 'event') {
        onEvent(m.name, m.data);
      }
    },
    writable: false, configurable: false,
  });

  const text = (v) => (typeof v === 'string' ? v : v instanceof Error ? (v.stack || String(v)) : (() => { try { return JSON.stringify(v); } catch (e) { return String(v); } })());
  const log = (level) => (...a) => send({ t: 'log', level, text: a.map(text).join(' ') });
  globalThis.console = Object.freeze({ log: log('info'), info: log('info'), debug: log('debug'), warn: log('warn'), error: log('error') });

  const view = (kind) => (def, handlers) => {
    if (!def || typeof def.id !== 'string') throw new Error('thermobox.ui.' + kind + ': an id is needed');
    views.set(def.id, { def, handlers: handlers || {} });
    return call('ui.' + kind, def);
  };
  const method = (m) => (path, body, query) => call('server.request', m, path, body ?? null, query ?? null);
  const api = (m) => (path, body, query) => call('api.request', m, path, body ?? null, query ?? null);
  const angularOnly = (what) => () => Promise.reject(new Error(what + ': Angular client only'));

  const thermobox = Object.freeze({
    plugin: META,
    client: 'native',
    api: Object.freeze({
      get: (path, query) => call('api.request', 'GET', path, null, query ?? null),
      post: api('POST'),
      put: api('PUT'),
      delete: (path, query) => call('api.request', 'DELETE', path, null, query ?? null),
    }),
    server: Object.freeze({
      get: (path, query) => call('server.request', 'GET', path, null, query ?? null),
      post: method('POST'),
      put: method('PUT'),
      patch: method('PATCH'),
      delete: (path, query) => call('server.request', 'DELETE', path, null, query ?? null),
    }),
    ui: Object.freeze({
      page: view('page'),
      panel: view('panel'),
      css: angularOnly('ui.css'),
      toast: (text, kind) => call('ui.toast', String(text), kind || 'info'),
      navigate: (path) => call('ui.navigate', String(path)),
      context: () => call('ui.context'),
      mode: Object.freeze({ get: angularOnly('ui.mode'), set: angularOnly('ui.mode') }),
      tabs: Object.freeze({ enable: angularOnly('ui.tabs'), disable: angularOnly('ui.tabs'), open: angularOnly('ui.tabs') }),
    }),
    storage: Object.freeze({
      get: (key) => call('storage.get', String(key)),
      set: (key, value) => call('storage.set', String(key), value),
      remove: (key) => call('storage.set', String(key), null),
    }),
    account: Object.freeze({ get: () => call('account.get') }),
    notify: (title, body) => call('notify', String(title), body == null ? '' : String(body)),
    on: (name, f) => { listeners.set(name, [...(listeners.get(name) || []), f]); },
    off: (name, f) => { listeners.set(name, (listeners.get(name) || []).filter((x) => x !== f)); },
  });
  Object.defineProperty(globalThis, 'thermobox', { value: thermobox, writable: false, configurable: false });
})();
