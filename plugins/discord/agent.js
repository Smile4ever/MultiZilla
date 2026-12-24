// MultiZilla Discord agent: runs inside a hidden window that has the real Discord web app loaded.
//
// It talks to Discord the way the website itself does: the REST API with fetch() (same
// origin, authenticated by the account token) and Discord's internal FluxDispatcher for
// live events. Everything is forwarded to MultiZilla as JSON through Tauri's IPC (the
// command plugin_webview_event, only allowed for this window and discord.com, see
// plugin.json); MultiZilla passes it on to the plugin program, which sends commands back
// as window.__mzcmd({...}). The plugin (src/discord.rs) turns all of this into
// MultiZilla's own chats and messages.
//
// This leans on one Discord internal (the FluxDispatcher). If a Discord update changes it,
// realtime stops and {t:"fatal"} is reported; reading and sending over REST keep working.
(function () {
  "use strict";
  if (window.__mzAgent) return;
  // Only the Discord page itself: not about:blank, captcha frames or other iframes.
  try { if (window.top !== window || !/(^|\.)discord\.com$/.test(location.hostname)) return; } catch (e) { return; }
  window.__mzAgent = true;

  var API = "/api/v9";
  var token = null, Dispatcher = null, meId = null, started = false, tries = 0, sessionId = null;
  // Discord removes window.localStorage once it has booted: keep our own reference to it.
  var LS = null;
  try { LS = window.localStorage; } catch (e) {}

  // Where the agent is (for debugging in the Discord window's developer tools).
  var diag = window.__mzdiag = { url: String(location.href), step: "loaded", tries: 0, ipc: false,
                                 webpack: false, token: false, dispatcher: false, last: "" };

  function post(o) {
    try {
      window.__TAURI_INTERNALS__.invoke("plugin_webview_event", { payload: JSON.stringify(o) })
        .catch(function (e) { diag.ipc = false; diag.last = "ipc: " + e; });
      diag.ipc = true;
    } catch (e) { diag.ipc = false; diag.last = "post: " + e; }
  }
  function log(m) { diag.last = String(m); post({ t: "log", msg: String(m) }); }

  // The client properties the web app sends with its API calls (X-Super-Properties): the
  // plugin's direct connection (Preferences › Discord) uses the same, so it looks the same.
  try {
    var setHeader = XMLHttpRequest.prototype.setRequestHeader, propsSent = null;
    XMLHttpRequest.prototype.setRequestHeader = function (k, v) {
      if (/^x-super-properties$/i.test(k) && v && v !== propsSent) { propsSent = v; post({ t: "props", value: String(v) }); }
      return setHeader.apply(this, arguments);
    };
  } catch (e) {}

  // If MultiZilla injected a saved token, make Discord boot logged in with it.
  try {
    if (window.__mztoken) {
      token = window.__mztoken;
      try { LS.setItem("token", JSON.stringify(token)); } catch (e) {}
    }
  } catch (e) {}

  // --- find Discord's internals via its webpack module cache --------------------
  // webpack's require() of every webpack runtime on the page. Fetched fresh each time:
  // the login page has its own small runtime, the app installs a new one after you log in.
  function webpackRequires() {
    var reqs = [];
    for (var name in window) {
      if (name.indexOf("webpackChunk") !== 0) continue;
      var arr = window[name];
      if (!arr || typeof arr.push !== "function") continue;
      try {
        // Several runtimes chain their push(): each one calls our function with its own
        // require(), so keep every one (the last is only a small bundle, not the app).
        arr.push([["mz_" + Math.random()], {}, function (r) { if (r && reqs.indexOf(r) < 0) reqs.push(r); }]);
        arr.pop();
      } catch (e) { diag.wpErr = String(e); }
    }
    return reqs;
  }

  // All module exports Discord has. The module cache (require.c) is the usual way in;
  // builds that don't expose it: ask require() for each module id, which returns the
  // already-loaded module (and loads the few that aren't).
  function webpackModules() {
    var reqs = webpackRequires(), out = [], seen = new Set();
    diag.req = reqs.length;
    diag.sizes = reqs.map(function (r) { return (r.c ? Object.keys(r.c).length : -1) + "/" + (r.m ? Object.keys(r.m).length : -1); }).join(" ");
    var cached = reqs.filter(function (r) { return r.c && Object.keys(r.c).length; });
    if (cached.length) {               // the normal case: read the loaded modules, run nothing
      cached.forEach(function (req) {
        var c = req.c;
        for (var k in c) { if (c[k] && c[k].exports && !seen.has(c[k])) { seen.add(c[k]); out.push(c[k].exports); } }
      });
    } else {                           // no runtime exposes its cache: ask require() per module
      reqs.forEach(function (req) {
        for (var id in (req.m || {})) { try { var ex = req(id); if (ex) out.push(ex); } catch (e) {} }
      });
    }
    diag.modules = out.length;
    return out;
  }

  function findAll(test) {
    var mods = webpackModules(), hits = [];
    for (var i = 0; i < mods.length; i++) {
      var e = mods[i];
      var cands = [e, e && e.default, e && e.Z, e && e.ZP];
      for (var k in e) { try { cands.push(e[k]); } catch (x) {} }
      for (var j = 0; j < cands.length; j++) {
        try { if (cands[j] && test(cands[j])) hits.push(cands[j]); } catch (x) {}
      }
    }
    return hits;
  }

  // Discord's own stores of users and server members (found once, then kept)
  var userStore = null, memberStore = null;
  function stores() {
    if (!userStore) userStore = findAll(function (x) {
      return typeof x === "object" && typeof x.getUser === "function" && typeof x.getUsers === "function" && typeof x.getCurrentUser === "function";
    })[0] || null;
    if (!memberStore) memberStore = findAll(function (x) {
      return typeof x === "object" && typeof x.getMember === "function" && typeof x.getMembers === "function" && typeof x.getNick === "function";
    })[0] || null;
  }

  // Everyone Discord knows whose user name, display name or nickname on a server matches:
  // exact matches first, then names that start with it, then names that contain it.
  function findUsers(query, guildId) {
    stores();
    var q = query.trim().replace(/^@/, "").toLowerCase();
    if (!q || !userStore) return [];
    var all = userStore.getUsers() || {};
    var list = Array.isArray(all) ? all : Object.keys(all).map(function (k) { return all[k]; });
    var nicks = {};
    if (memberStore && guildId) {
      try { (memberStore.getMembers(guildId) || []).forEach(function (m) { if (m && m.nick) nicks[m.userId] = m.nick; }); } catch (e) {}
    }
    var hits = [];
    list.forEach(function (u) {
      if (!u || !u.id) return;
      var names = [u.username, u.globalName || u.global_name, nicks[u.id]].filter(Boolean).map(function (n) { return String(n).toLowerCase(); });
      var rank = names.indexOf(q) >= 0 ? 0 : names.some(function (n) { return n.indexOf(q) === 0; }) ? 1 : names.some(function (n) { return n.indexOf(q) >= 0; }) ? 2 : -1;
      if (rank >= 0) hits.push({ rank: rank, id: u.id, username: u.username, name: u.globalName || u.global_name || u.username, nick: nicks[u.id] || null, bot: !!u.bot });
    });
    hits.sort(function (a, b) { return a.rank - b.rank || String(a.name).localeCompare(String(b.name)); });
    // an exact match leaves out the rest
    var exact = hits.filter(function (h) { return h.rank === 0; });
    return (exact.length ? exact : hits).slice(0, 12);
  }

  function findDispatcher() {
    var loose = [];
    var h = findAll(function (x) {
      if (typeof x !== "object" || typeof x.dispatch !== "function" || typeof x.subscribe !== "function") return false;
      if (x._subscriptions !== undefined || x._actionHandlers !== undefined || typeof x.isDispatching === "function") return true;
      if (typeof x.unsubscribe === "function") loose.push(x);
      return false;
    });
    // Discord has several dispatcher-like objects; the live one (that the gateway feeds and
    // the whole app listens to) is the one with by far the most handlers registered.
    function score(x) {
      var n = 0;
      try { n += Object.keys(x._subscriptions || {}).length; } catch (e) {}
      try {
        var ah = x._actionHandlers || {};
        n += Object.keys(ah._orderedActionHandlers || ah._dependencyGraph && ah._dependencyGraph.nodes || {}).length;
      } catch (e) {}
      return n;
    }
    var uniq = [];
    h.concat(loose).forEach(function (x) { if (uniq.indexOf(x) < 0) uniq.push(x); });
    uniq.sort(function (a, b) { return score(b) - score(a); });
    diag.dispatchers = h.length + "/" + loose.length + " unique " + uniq.length + " scores " +
      uniq.slice(0, 5).map(score).join(",");
    return uniq[0] || null;
  }

  function findToken() {
    if (token) return token;
    try {                              // where Discord itself keeps it after you log in
      var raw = LS && LS.getItem("token");
      if (raw) { var t0 = JSON.parse(raw); if (typeof t0 === "string" && t0.length > 20) return t0; }
    } catch (e) {}
    if (tries % 8 !== 0) return null;   // scanning Discord's modules is heavy: not every tick
    var h = findAll(function (x) { return typeof x.getToken === "function"; });
    for (var i = 0; i < h.length; i++) {
      try { var t = h[i].getToken(); if (typeof t === "string" && t.length > 20) return t; } catch (e) {}
    }
    return null;
  }

  // --- REST --------------------------------------------------------------------
  function api(method, path, body) {
    var opt = { method: method, headers: { "Authorization": token }, credentials: "include" };
    if (body !== undefined) { opt.headers["Content-Type"] = "application/json"; opt.body = JSON.stringify(body); }
    return fetch("https://discord.com" + API + path, opt).then(function (r) {
      if (r.status === 204) return null;
      return r.text().then(function (txt) {
        var data = null; try { data = txt ? JSON.parse(txt) : null; } catch (e) {}
        if (!r.ok) { var err = new Error("HTTP " + r.status); err.status = r.status; err.data = data; throw err; }
        return data;
      });
    });
  }

  // files: base64 from MultiZilla, sent as multipart like the Discord app does
  function upload(o) {
    var form = new FormData();
    var payload = { content: o.content || "", nonce: String(Date.now()), attachments: [] };
    if (o.replyId) payload.message_reference = { message_id: o.replyId, channel_id: o.channelId };
    (o.files || []).forEach(function (f, i) {
      var bin = atob(f.b64), bytes = new Uint8Array(bin.length);
      for (var k = 0; k < bin.length; k++) bytes[k] = bin.charCodeAt(k);
      form.append("files[" + i + "]", new Blob([bytes], { type: f.mime || "application/octet-stream" }), f.name);
      var att = { id: i, filename: f.name };
      if (o.voice) { att.duration_secs = o.voice.duration; att.waveform = o.voice.waveform; }
      payload.attachments.push(att);
    });
    if (o.voice) { payload.flags = 8192; delete payload.content; }
    form.append("payload_json", JSON.stringify(payload));
    return fetch("https://discord.com" + API + "/channels/" + o.channelId + "/messages", {
      method: "POST", headers: { "Authorization": token }, credentials: "include", body: form
    }).then(function (r) {
      return r.text().then(function (txt) {
        var data = null; try { data = txt ? JSON.parse(txt) : null; } catch (e) {}
        if (!r.ok) { var err = new Error((data && data.message) || ("HTTP " + r.status)); err.status = r.status; err.data = data; throw err; }
        return data;
      });
    });
  }

  // --- startup -----------------------------------------------------------------
  function waitReady() {
    tries++;
    diag.tries = tries; diag.url = String(location.href); diag.step = "waiting";
    diag.webpack = !!window.webpackChunkdiscord_app;
    if (!token) {
      token = findToken();
      if (token) post({ t: "token", token: token });   // MultiZilla keeps the session right away
    }
    // only once logged in (the app is fully loaded then), and not on every tick: scanning is heavy
    if (!Dispatcher && token && diag.webpack && tries % 4 === 0) Dispatcher = findDispatcher();
    diag.token = !!token; diag.dispatcher = !!Dispatcher;
    if (tries === 1 || tries % 20 === 0)
      log("waiting: webpack=" + diag.webpack + " token=" + diag.token + " dispatcher=" + diag.dispatcher + " url=" + diag.url +
        (diag.req !== undefined ? " runtimes=" + diag.req + " sizes=" + diag.sizes + " modules=" + diag.modules : "") +
        (diag.dispatchers ? " candidates=" + diag.dispatchers : "") + (diag.wpErr ? " error=" + diag.wpErr : ""));
    if (token && Dispatcher) { log("found token and dispatcher after " + tries + " tries"); diag.step = "starting"; start(); return; }
    if (tries === 20) post({ t: "state", text: /* i18n */ "waiting for Discord…", connected: false });
    if (tries > 600 && token) {        // logged in for ~5 min but Discord's internals not found
      diag.step = "fatal";
      post({ t: "fatal", msg: "no dispatcher" });
      return;
    }                                  // no token yet: the user is still logging in, keep waiting
    setTimeout(waitReady, 500);
  }

  function start() {
    if (started) return;
    started = true;
    post({ t: "token", token: token });
    subscribe();
    api("GET", "/users/@me").then(function (me) {
      meId = me.id;
      post({ t: "me", user: me });
      return loadDialogs(me);
    }).then(function () {
      diag.step = "ready"; log("chats loaded, ready");
      post({ t: "ready" });
    }).catch(function (e) {
      diag.step = "error"; log("start failed: " + (e && (e.stack || e.message)) + " status=" + (e && e.status));
      if (e && e.status === 401) post({ t: "unauthorized" });
      else post({ t: "state", text: /* i18n */ "connection error: {error}", vars: { error: String(e && e.message) }, connected: false });
    });
  }

  function loadDialogs(me) {
    post({ t: "state", text: /* i18n */ "loading chats…", connected: true });
    return api("GET", "/users/@me/channels").then(function (dms) {
      post({ t: "dialogs", kind: "dm", channels: dms || [] });
      return api("GET", "/users/@me/guilds").then(function (guilds) {
        return eachGuild(guilds || [], 0);
      });
    }).then(function () {
      return api("GET", "/users/@me/relationships").catch(function () { return []; });
    }).then(function (rel) {
      post({ t: "relationships", list: rel || [] });
    });
  }

  function eachGuild(guilds, i) {
    if (i >= guilds.length) return Promise.resolve();
    var g = guilds[i];
    post({ t: "state", text: /* i18n */ "loading servers… ({n}/{total})", vars: { n: i + 1, total: guilds.length }, connected: true });
    return api("GET", "/guilds/" + g.id + "/channels").then(function (chs) {
      post({ t: "dialogs", kind: "guild", guild: g, channels: chs || [] });
    }).catch(function () {}).then(function () {
      return new Promise(function (res) { setTimeout(res, 300); });   // gentle on Discord
    }).then(function () { return eachGuild(guilds, i + 1); });
  }

  // --- live events -------------------------------------------------------------
  function on(type, fn) { try { Dispatcher.subscribe(type, fn); } catch (e) {} }

  function subscribe() {
    on("CONNECTION_OPEN", function (a) { if (a && a.sessionId) sessionId = a.sessionId; });
    on("MESSAGE_CREATE", function (a) { if (a.message) post({ t: "message", msg: a.message }); });
    on("MESSAGE_UPDATE", function (a) { if (a.message) post({ t: "edit", msg: a.message }); });
    on("MESSAGE_DELETE", function (a) { post({ t: "delete", channelId: a.channelId, ids: [a.id] }); });
    on("MESSAGE_DELETE_BULK", function (a) { post({ t: "delete", channelId: a.channelId, ids: a.ids || [] }); });
    on("MESSAGE_REACTION_ADD", function (a) { reaction(a, true); });
    on("MESSAGE_REACTION_REMOVE", function (a) { reaction(a, false); });
    on("TYPING_START", function (a) {
      if (a.userId && a.userId !== meId) post({ t: "typing", channelId: a.channelId, userId: a.userId });
    });
    on("PRESENCE_UPDATE", function (a) {
      var u = a.user || {}; if (u.id) post({ t: "presence", userId: u.id, status: a.status });
    });
    on("MESSAGE_ACK", function (a) { post({ t: "ack", channelId: a.channelId, messageId: a.messageId }); });
    // a friend or block added or removed (here or in another Discord app)
    on("RELATIONSHIP_ADD", function (a) { relationship(a.relationship, true); });
    on("RELATIONSHIP_REMOVE", function (a) { relationship(a.relationship, false); });
    on("CHANNEL_CREATE", function (a) { if (a.channel) post({ t: "channel", channel: a.channel }); });
    // a channel or DM deleted, a server left or deleted (not one that is only unavailable)
    on("CHANNEL_DELETE", function (a) { var c = a.channel || {}; if (c.id) post({ t: "gone", channelId: c.id }); });
    on("GUILD_DELETE", function (a) {
      var g = a.guild || {}; if (g.id && !g.unavailable) post({ t: "gone", guildId: g.id });
    });
  }

  function relationship(r, add) {
    if (!r || !r.id) return;
    var u = r.user || {};
    post({ t: "relationship", add: add, id: r.id, type: r.type,
           user: { id: u.id || r.id, username: u.username || null, global_name: u.globalName || u.global_name || null } });
  }

  function reaction(a, add) {
    var e = a.emoji || {};
    post({ t: "reaction", channelId: a.channelId, messageId: a.messageId, userId: a.userId, add: add,
           emoji: { id: e.id || null, name: e.name || null }, me: a.userId === meId });
  }

  // --- commands from MultiZilla ------------------------------------------------
  function done(rid, data) { if (rid != null) post({ t: "result", rid: rid, ok: true, data: data }); }
  function fail(rid, e) {
    if (rid != null) post({ t: "result", rid: rid, ok: false, msg: (e && e.message) || String(e),
                            status: e && e.status, data: e && e.data });
  }

  window.__mzcmd = function (o) {
    try { handle(o); } catch (e) { fail(o && o.rid, e); }
  };

  function handle(o) {
    var c = o.c;
    if (c === "open") {
      var q = "?limit=" + (o.limit || 50);
      if (o.before) q += "&before=" + o.before;
      api("GET", "/channels/" + o.channelId + "/messages" + q).then(function (list) {
        post({ t: "history", rid: o.rid, channelId: o.channelId, msgs: list || [], more: (list || []).length >= (o.limit || 50) });
      }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "send") {
      var body = { content: o.content, nonce: o.nonce || String(Date.now()), tts: false };
      if (o.replyId) body.message_reference = { message_id: o.replyId, channel_id: o.channelId };
      if (o.silent) body.flags = 4096; // SUPPRESS_NOTIFICATIONS, as Discord's @silent
      api("POST", "/channels/" + o.channelId + "/messages", body).then(function (m) { done(o.rid, m); }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "edit") {
      api("PATCH", "/channels/" + o.channelId + "/messages/" + o.messageId, { content: o.content })
        .then(function (m) { done(o.rid, m); }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "delete") {
      api("DELETE", "/channels/" + o.channelId + "/messages/" + o.messageId).then(function () { done(o.rid); }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "react") {
      var emo = o.emojiId ? (o.emojiName + ":" + o.emojiId) : encodeURIComponent(o.emojiName);
      var p = "/channels/" + o.channelId + "/messages/" + o.messageId + "/reactions/" + emo + "/@me";
      api(o.add ? "PUT" : "DELETE", p).then(function () { done(o.rid); }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "ack") {
      api("POST", "/channels/" + o.channelId + "/messages/" + o.messageId + "/ack", { token: null }).then(function () { done(o.rid); }).catch(function () { done(o.rid); });
    } else if (c === "typing") {
      api("POST", "/channels/" + o.channelId + "/typing").then(function () {}).catch(function () {});
    } else if (c === "roles") {
      api("GET", "/guilds/" + o.guildId + "/roles").then(function (r) { done(o.rid, r || []); }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "pin") {          // pin or unpin a message (newer path first, then the classic one)
      var how = o.pin ? "PUT" : "DELETE";
      api(how, "/channels/" + o.channelId + "/messages/pins/" + o.messageId).catch(function (e) {
        if (e && (e.status === 404 || e.status === 405)) return api(how, "/channels/" + o.channelId + "/pins/" + o.messageId);
        throw e;
      }).then(function () { done(o.rid, o.pin); }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "pins") {
      api("GET", "/channels/" + o.channelId + "/pins").then(function (r) { done(o.rid, r || []); }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "search") {
      var qs = "?sort_by=timestamp&sort_order=desc";
      if (o.query) qs += "&content=" + encodeURIComponent(o.query);
      if (o.has) qs += "&has=" + encodeURIComponent(o.has);
      var base = o.guildId ? "/guilds/" + o.guildId + "/messages/search" : "/channels/" + o.channelId + "/messages/search";
      api("GET", base + qs).then(function (r) {
        var flat = []; (r && r.messages || []).forEach(function (grp) { if (grp && grp[0]) flat.push(grp[0]); });
        post({ t: "search", rid: o.rid, channelId: o.channelId, msgs: flat });
      }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "leave") {
      var path = o.group ? "/channels/" + o.channelId : "/users/@me/guilds/" + o.guildId;
      api("DELETE", path).then(function () { done(o.rid); }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "closedm") {
      api("DELETE", "/channels/" + o.channelId).then(function () { done(o.rid); }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "opendm") {
      api("POST", "/users/@me/channels", { recipients: [o.userId] }).then(function (ch) { done(o.rid, ch); }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "finduser") {     // people Discord knows (friends, server members, authors) by name
      done(o.rid, findUsers(String(o.query || ""), o.guildId));
    } else if (c === "user") {
      api("GET", "/users/" + o.userId + "/profile?with_mutual_guilds=true").catch(function () {
        return api("GET", "/users/" + o.userId).then(function (u) { return { user: u }; });
      }).then(function (p) { done(o.rid, p); }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "mute") {
      api("PATCH", "/users/@me/guilds/@me/settings", {}).catch(function () {});   // placeholder
      var guild = o.guildId || "@me";
      var payload = o.channelId ? { channel_overrides: {} } : {};
      if (o.channelId) payload.channel_overrides[o.channelId] = { muted: o.muted, mute_config: o.until ? { selected_time_window: -1, end_time: o.until } : null };
      else payload.muted = o.muted;
      api("PATCH", "/users/@me/guilds/" + guild + "/settings", payload).then(function () { done(o.rid, o.muted); }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "goto") {         // the Discord app to a conversation (calls happen there)
      if (location.pathname !== o.path) {
        history.pushState(history.state, "", o.path);
        window.dispatchEvent(new PopStateEvent("popstate", { state: history.state }));
      }
      done(o.rid, null);
    } else if (c === "session") {      // the gateway session's id: a bot's buttons (interactions) name it
      if (!sessionId) {
        var auth = findAll(function (x) { return typeof x === "object" && typeof x.getSessionId === "function"; })[0];
        try { sessionId = (auth && auth.getSessionId()) || null; } catch (e) {}
      }
      done(o.rid, sessionId);
    } else if (c === "rest") {         // any other Discord API call MultiZilla needs
      api(o.method, o.path, o.body).then(function (r) { done(o.rid, r); }).catch(function (e) { fail(o.rid, e); });
    } else if (c === "upload") {       // files (and voice messages) with an optional text
      upload(o).then(function (m) { done(o.rid, m); }).catch(function (e) { fail(o.rid, e); });
    } else {
      fail(o.rid, new Error("unknown command " + c));
    }
  }

  waitReady();
})();
