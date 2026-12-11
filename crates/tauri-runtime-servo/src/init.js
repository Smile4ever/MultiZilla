// Runs in every page before Tauri's own scripts (tauri-runtime-servo).
;(function () {
  if (window.__TAURI_SERVO__) return
  Object.defineProperty(window, '__TAURI_SERVO__', { value: true })

  // On Windows and Android Tauri posts IPC to http://ipc.localhost/<command>. Servo hands
  // requests to such addresses to the embedder without their body, so they go to
  // ipc://localhost instead, where the runtime sees the whole request.
  const fetch = window.fetch.bind(window)
  // the page's own scripts may replace console later: keep the original
  const consoleSend = console.debug.bind(console)
  const local = /^https?:\/\/ipc\.localhost\//
  window.fetch = function (input, init) {
    if (typeof input === 'string' && local.test(input)) {
      input = input.replace(local, 'ipc://localhost/')
    }
    return fetch(input, init)
  }

  // What WebView-based runtimes offer natively; Tauri uses it on Android, and elsewhere when
  // the fetch above fails. A site's Content-Security-Policy (discord.com) can block fetch to
  // the runtime's schemes; then the message goes through the console, which no CSP blocks.
  Object.defineProperty(window, 'ipc', {
    value: Object.freeze({
      postMessage(message) {
        message = String(message)
        fetch('servo-ipc://localhost/', { method: 'POST', body: message }).catch(() =>
          consoleSend('\u0000tauri-servo-ipc:' + message)
        )
      }
    })
  })

  // Servo has no Cache API yet (only a stub behind its service worker preference), while
  // web apps such as discord.com use it without checking (and check `instanceof Cache`).
  // An empty cache that keeps nothing makes them fetch from the network instead.
  const cacheWorks =
    window.caches && window.Cache && typeof Cache.prototype.match === 'function' &&
    typeof Cache.prototype.put === 'function'
  if (!cacheWorks) {
    const none = () => Promise.resolve(undefined)
    const empty = () => Promise.resolve([])
    const no = () => Promise.resolve(false)
    class Cache {}
    Object.assign(Cache.prototype, {
      match: none, matchAll: empty, add: none, addAll: none, put: none, delete: no, keys: empty
    })
    class CacheStorage {}
    Object.assign(CacheStorage.prototype, {
      open: () => Promise.resolve(new Cache()), has: no, delete: no, keys: empty, match: none
    })
    const define = (name, value) =>
      Object.defineProperty(window, name, { configurable: true, writable: true, value })
    define('Cache', Cache)
    define('CacheStorage', CacheStorage)
    define('caches', new CacheStorage())
  }
})()
