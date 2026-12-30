// The link to the Rust side: types of what comes back, and one function per command.
// Ids are strings everywhere (Discord ids don't fit in a JavaScript number).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { openPath as openerOpenPath } from "@tauri-apps/plugin-opener";

/** A file or folder in the system's program. On Android through MultiZilla itself (lib.rs,
 *  open_file): the opener plugin can't open a path there. */
export const openPath = (path: string): Promise<void> =>
  /Android/i.test(navigator.userAgent) ? invoke<void>("open_file_android", { path }) : openerOpenPath(path);

/** "tg", "dc", "irc", or the id of a plugin (see docs/plugins/README.md) */
export type NetId = "tg" | "dc" | "irc" | (string & {});

/** A plugin as Preferences › Plugins shows it. */
/** A call, as a plugin reports it ("call" events): ringing in or out, connected, ended. */
export interface CallInfo {
  net: NetId;
  chat: string;
  call: string;
  state: "incoming" | "outgoing" | "ringing" | "connecting" | "connected" | "ended";
  name: string;
  /** why it ended, or a remark (a video call answered with sound only) */
  text: string;
  vars: Record<string, string | number> | null;
  /** a video call: the bar shows pictures and a camera button */
  video: boolean;
  /** your camera goes out */
  camera: boolean;
  /** the other side's camera is on */
  remote_video: boolean;
  /** the plugin's WebSocket for the pictures (ws://127.0.0.1 only), while the call lasts */
  video_url: string | null;
  /** a group's call: `name` is the group */
  group: boolean;
  /** who else is in a group call */
  participants: string[];
  /** the cameras that are on in a group call */
  tiles: CallTile[];
}

/** A camera in a group call: whose, and its device (the pictures carry it). */
export interface CallTile {
  demux: number;
  name: string;
}

export interface PluginInfo {
  /** builtin: compiled into MultiZilla (IRC), with a Preferences page of its own */
  id: string; name: string; version: string; description: string; dir: string; builtin: boolean;
  /** one more account of another plugin ("matrix-2" of "matrix") */
  account_of?: string | null;
  /** what else it answers (plugin.json "can"): "search", "shared", "away", "photo" */
  can?: string[];
  /** a network per account ("tg", "tg-2", …: plugin.json "multi_net"), as Telegram has */
  multi_net?: boolean;
  settings: PluginSetting[];
  /** how Add an account logs in (plugin.json "login"); without it, one form with every setting */
  login?: PluginLogin | null;
  /** its groups and channels for Find channels and /join (plugin.json "rooms") */
  rooms?: PluginRooms | null;
  values: Record<string, unknown>; enabled: boolean; running: boolean; connected: boolean; text: string;
  /** "network": a chat network (the default); "feature": extra functionality (commands, a
   *  look at new messages), no chats of its own (docs/plugins/README.md, Feature plugins) */
  type: "network" | "feature";
  /** a feature plugin's commands for the input line */
  commands: { name: string; help: string }[];
  /** a feature plugin that gets every new message */
  watch_messages: boolean;
  /** where it was found: compiled in, placed by the installer (next to the program), or put
   * in the settings folder by the user; only the last kind is asked about before it runs */
  origin: "builtin" | "installed" | "user";
  /** someone said on or off for it (the question, Preferences, the wizard) */
  decided: boolean;
  /** from the settings folder, and nobody decided yet: MultiZilla asks whether to activate it */
  new: boolean;
}
/** A field of a plugin's settings (plugin.json "settings", docs/plugins/README.md). */
export interface PluginSetting {
  key: string; label?: string; type?: "text" | "password" | "number" | "checkbox"; default?: unknown; help?: string;
  /** grey text in the empty field ("@name:matrix.org") */
  placeholder?: string;
  /** Add an account: the field must be filled in, and match this regular expression */
  required?: boolean; pattern?: string;
  /** what Add an account says when it is empty or doesn't match */
  invalid?: string;
}
/** One way of logging in: a button, the fields it needs, and the settings it sets. */
export interface LoginWay {
  label: string;
  /** a line under the button */
  help?: string;
  /** the settings shown for it (keys of "settings"); fields of an earlier way are not shown again */
  fields?: string[];
  /** settings it sets as they are ({"sso": true}) */
  set?: Record<string, unknown>;
  /** settings it fills in when they are empty ({"homeserver": "matrix.org"}) */
  defaults?: Record<string, unknown>;
}
/** plugin.json "login": how Add an account shows a plugin (docs/plugins/README.md). */
export interface PluginLogin {
  /** the line next to its name in the list of kinds */
  summary?: string;
  intro?: string;
  /** small print under the form */
  note?: string;
  ways?: LoginWay[];
  /** the settings that, filled in, mean there is an account (default: any field but a checkbox) */
  account?: string[];
  /** settings emptied once it is connected (a password the plugin no longer needs) */
  forget?: string[];
  /** only one account at a time: no "one more account" */
  single?: boolean;
}
/** plugin.json "rooms": a network's groups and channels (docs/plugins/README.md). */
export interface PluginRooms {
  /** it answers `act` "directory": Find channels lists its rooms */
  directory?: boolean;
  /** other servers whose directory Find channels offers ("args.server"); "about" is a sentence */
  servers?: { name: string; about?: string; rooms?: number }[];
  /** a whole room name of this network: /join anywhere goes to it ("#room:server") */
  names?: string;
  /** a short name /join first looks up on `servers` with `act` "resolve" ("#room") */
  short?: string;
  /** "#name" may be its room when IRC isn't connected */
  hash?: boolean;
}
/** A step of a login the plugin leads ("login" events): Signal's QR code. */
export interface PluginLoginStep {
  text: string; vars?: Record<string, string | number> | null; qr?: string | null; done: boolean; error: boolean;
}
/** A theme (src-tauri/src/themes.rs, docs/themes.md): colours on top of a built-in scheme. */
export interface Theme {
  id: string; name: string; version: string; author: string; description: string;
  base: "default" | "dark" | "light";
  /** CSS variable without "--" → colour */
  colors: Record<string, string>;
  css: string;
  origin: "user" | "installed";
  dir: string;
}
export interface ThemeList { themes: Theme[]; problems: string[]; folder: string }

export interface PluginList { plugins: PluginInfo[]; problems: string[]; folder: string }

export interface Chat {
  key: string;
  net: NetId;
  id: string;
  title: string;
  kind: "private" | "group" | "channel" | "bot";
  username: string | null;
  user_id: string | null;
  unread: number;
  mentions: number;
  muted: boolean;
  pinned: boolean;
  pin_order: number;
  archived: boolean;
  rank: number;
  /** when you last sent something here (unix time; 0: not known) */
  sent: number;
  last_text: string;
  photo: string | null;
  contact: boolean;
  friend: boolean;
  online: boolean;
  server: string | null;
  folders: number[];
  can_send: boolean;
  draft: string;
  forum: boolean;
  stories: boolean;
  guild: string | null;
}

export interface Media {
  kind: string;
  name: string;
  size: number;
  width: number;
  height: number;
  duration: number;
  preview: string | null;
  path: string | null;
  file: string | null;
  mime: string | null;
  waveform: number[] | null;
  /** Telegram: file id of the sharp thumbnail of a video, GIF or file, downloaded by itself */
  thumb?: string | null;
  /** songs: artist and title from the file's tags */
  artist?: string;
  track?: string;
}

export interface PollOption { id: string; text: string; votes: number; percent: number; chosen: boolean; correct: boolean }
export interface Poll { question: string; options: PollOption[]; total: number; multiple: boolean; anonymous: boolean; quiz: boolean; closed: boolean }
export interface Button { text: string; kind: "callback" | "url" | "copy" | "other"; data: string }

export interface Reaction {
  emoji: string;
  count: number;
  mine: boolean;
  /** who reacted, as far as known (Telegram: the last few) */
  who?: string[];
}

/** The newest release on GitHub against this version (check_update). */
export interface UpdateInfo {
  current: string;
  /** null: GitHub has no release yet */
  latest: string | null;
  newer: boolean;
  url: string | null;
  name: string | null;
}

export interface Message {
  chat: string;
  id: string;
  date: number;
  sender_id: string | null;
  sender: string;
  out: boolean;
  kind: "msg" | "join" | "part" | "service" | "info" | "error";
  /** Only in MultiZilla's own lines (/list): the text in pieces, those with a chat key clickable. */
  links?: { text: string; key?: string; url?: string }[];
  /** Only in MultiZilla's own lines: the plugin that said it (its id), shown as a label */
  source?: string;
  html: string;
  text: string;
  media: Media[];
  reply: { id: string; sender: string; snippet: string } | null;
  reactions: Reaction[];
  edited: boolean;
  pinned: boolean;
  mentioned: boolean;
  forwarded: string | null;
  /** own messages: read by the other side; someone else's: already read by you elsewhere */
  read: boolean;
  album: string | null;
  poll: Poll | null;
  buttons: Button[][];
  comments: number | null;
  scheduled: number | null;
  thread: string | null;
  /** shown in grey: deleted by someone else (preference keep_deleted) */
  deleted?: boolean;
  /** briefly highlighted (jumped to from search or the pinned message) */
  flash?: boolean;
}

/** Facts of a chat for the header (Telegram or Discord, whatever is known). */
export interface ChatInfo {
  members?: number; online?: number; admins?: number; description?: string | null; link?: string | null;
  role?: string; pinned?: Message | null; bio?: string | null; phone?: string | null; username?: string | null;
  seen?: string; birthdate?: string | null; common?: number; servers?: string[]; user?: string; name?: string;
  photo?: string | null; bot?: boolean; contact?: boolean; blocked?: boolean; linked?: string | null; can_members?: boolean;
  /** people can be added to it (the member list's +): a Discord group DM, a Matrix room */
  can_add?: boolean;
}

export interface Member { user: string; name: string; role: string; online: boolean; username?: string | null; bot?: boolean }

export interface Found { messages: Message[]; next: string | null; total: number }

export interface Identity {
  name: string;
  username: string | null;
  phone: string | null;
  email: string | null;
  id: string;
}

export interface AuthEvent {
  step: "keys" | "phone" | "code" | "password" | "email" | "qr" | "ready" | "closed" | "error";
  info: string;
  phone: string;
  error: string;
  adding: boolean;
}

export type Config = Record<string, any>;

/** What the crash guard saw (src-tauri/src/crash.rs). */
export interface CrashReport {
  what: string;
  when: string;
  code: number | null;
  /** crashes within the last ten minutes, this one included */
  crashes: number;
  /** false: too many crashes, the guard stopped trying */
  restarted: boolean;
  /** the last lines MultiZilla wrote on stderr */
  stderr: string[];
}

export interface StartState {
  config: Config;
  is_new: boolean;
  networks: NetId[];
  has_token: boolean;
  identity: Record<string, Identity | null>;
  plugins: PluginList;
  chats: Chat[];
  settings_dir: string;
  demo: boolean;
  stream_port: number | null;
  language_arg: string | null;
  version: string;
  build_time: string;
  /** what shows the interface: "WebView2 143.0…", "Servo", … */
  engine: string;
  /** whether this build can show the interface with Servo (Windows) */
  servo_possible: boolean;
  /** Windows: irc:// links can be switched in Preferences */
  windows?: boolean;
  /** Android: notifications need the user's permission first */
  mobile?: boolean;
  /** the crash before this start (src-tauri/src/crash.rs), once */
  crash: CrashReport | null;
}

export const api = {
  getState: () => invoke<StartState>("get_state"),
  setConfig: (values: Config) => invoke<void>("set_config", { values }),
  startNetworks: (networks?: NetId[]) => invoke<void>("start_networks", { networks: networks ?? null }),
  pluginsList: () => invoke<PluginList>("plugins_list"),
  pluginStart: (id: string) => invoke<void>("plugin_start", { id }),
  pluginStop: (id: string) => invoke<void>("plugin_stop", { id }),
  /** the answer to "activate this new plugin?": stored, and started if yes */
  pluginDecide: (id: string, enable: boolean) => invoke<void>("plugin_decide", { id, enable }),
  /** one more account of a plugin: its id */
  pluginAddAccount: (of: string) => invoke<string>("plugin_add_account", { of }),
  /** an account away: logged out, session and chats gone */
  pluginRemoveAccount: (id: string) => invoke<void>("plugin_remove_account", { id }),
  pluginsFolder: () => invoke<string>("plugins_folder"),
  /** a feature plugin's command: {say} to send, {info} to show in the chat, or null */
  pluginCommand: (id: string, name: string, args: string, chat: string) =>
    invoke<{ say?: string; info?: string } | null>("plugin_command", { id, name, args, chat }),
  themesList: () => invoke<ThemeList>("themes_list"),
  themesFolder: () => invoke<string>("themes_folder"),
  checkUpdate: () => invoke<UpdateInfo>("check_update"),

  tgStart: () => invoke<void>("tg_start"),
  tgSetKeys: (apiId: number, apiHash: string) => invoke<void>("tg_set_keys", { apiId, apiHash }),
  tgPhone: (phone: string, adding = false) => invoke<void>("tg_phone", { phone, adding }),
  tgCode: (code: string, adding = false) => invoke<void>("tg_code", { code, adding }),
  tgPassword: (password: string, adding = false) => invoke<void>("tg_password", { password, adding }),
  tgRestartLogin: (adding = false) => invoke<void>("tg_restart_login", { adding }),
  /** log in with the QR code (phone false) or with phone number and code */
  tgLoginWith: (phone: boolean, adding = false) => invoke<void>("tg_login_with", { phone, adding }),
  /** a Telegram account out of MultiZilla: whether the logout at Telegram itself worked */
  tgRemoveAccount: (account: string) => invoke<boolean>("tg_remove_account", { account }),
  tgAddStart: () => invoke<void>("tg_add_start"),
  tgAddCancel: () => invoke<void>("tg_add_cancel"),
  identity: (net: NetId) => invoke<Identity | null>("identity", { net }),

  /** a Discord account: "dc", or "dc-2", … for one more (plugin_add_account "dc") */
  dcStart: (net: NetId = "dc") => invoke<void>("dc_start", { net }),
  dcLogout: (net: NetId = "dc") => invoke<void>("dc_logout", { net }),
  dcShow: (net: NetId = "dc") => invoke<void>("dc_show", { net }),
  /** (re)connect the IRC servers of the settings, or disconnect them */
  /** gone: chats (keys) of channels taken out of the settings, to forget */
  ircStart: (gone: string[] = []) => invoke<void>("irc_start", { gone }),
  ircStop: () => invoke<void>("irc_stop"),
  /** the irc:// link MultiZilla was started with, once (later ones come as "open-link") */
  takeLink: () => invoke<string | null>("take_link"),
  /** whether MultiZilla opens irc:// links (Windows), and switching that */
  ircLinks: () => invoke<boolean>("irc_links"),
  setIrcLinks: (on: boolean) => invoke<void>("set_irc_links", { on }),
  /** an IRC server out of the settings at once, by its id ("libera"): the others reconnect */
  ircRemoveServer: (id: string) => invoke<void>("irc_remove_server", { id }),

  openChat: (chat: string) => invoke<{ messages: Message[]; more: boolean }>("open_chat", { chat }),
  loadOlder: (chat: string, before: string) =>
    invoke<{ messages: Message[]; more: boolean }>("load_older", { chat, before }),
  closeChat: (chat: string) => invoke<void>("close_chat", { chat }),
  sendText: (chat: string, text: string, replyTo: string | null, silent = false) =>
    invoke<Message>("send_text", { chat, text, replyTo, silent }),
  editText: (chat: string, id: string, text: string) => invoke<Message>("edit_text", { chat, id, text }),
  deleteMessages: (chat: string, ids: string[], revoke: boolean) =>
    invoke<void>("delete_messages", { chat, ids, revoke }),
  react: (chat: string, id: string, emoji: string, add: boolean) =>
    invoke<void>("react", { chat, id, emoji, add }),
  markRead: (chat: string, ids: string[]) => invoke<void>("mark_read", { chat, ids }),
  typing: (chat: string) => invoke<void>("typing", { chat }),
  setPinned: (chat: string, pinned: boolean) => invoke<void>("set_pinned", { chat, pinned }),
  setMuted: (chat: string, seconds: number) => invoke<void>("set_muted", { chat, seconds }),
  pinMessage: (chat: string, id: string, pin: boolean) => invoke<void>("pin_message", { chat, id, pin }),
  download: (file: string, wait = false) => invoke<string | null>("download", { file, wait }),

  /** Everything else a network can do (see telegram_more.rs / discord_more.rs). */
  act: <T = unknown>(op: string, chat: string | null, args: Record<string, unknown> = {}, net?: NetId) =>
    invoke<T>("act", { op, chat, net: net ?? null, args }),
  saveTemp: (data: string, name: string) => invoke<string>("save_temp", { data, name }),
  /** returns where the file went (with its extension) */
  saveFile: (src: string, dst: string) => invoke<string>("save_file", { src, dst }),
  writeText: (path: string, text: string) => invoke<void>("write_text", { path, text }),
  readText: (path: string) => invoke<string>("read_text", { path }),
  storeGet: <T = unknown>(name: string) => invoke<T | null>("store_get", { name }),
  storeSet: (name: string, value: unknown) => invoke<void>("store_set", { name, value }),
  geocode: (address: string) => invoke<[number, number] | null>("geocode", { address }),
  isRisky: (path: string) => invoke<boolean>("is_risky", { path }),
  /** a line the user was told, in multizilla.log too */
  uiLog: (error: boolean, text: string) => invoke<void>("ui_log", { error, text }),
  logPath: () => invoke<string | null>("log_path"),
  /** opens the log, the settings file or the settings folder with the system's program */
  openOwn: (what: "log" | "log_dir" | "settings" | "settings_dir") => invoke<void>("open_own", { what }),
  /** Windows' own spell checker (fails elsewhere: the WebView then checks) */
  spellLanguages: () => invoke<string[]>("spell_languages"),
  spellCheck: (text: string, langs: string[]) => invoke<{ lang: string; errors: SpellError[] }>("spell_check", { text, langs }),
  spellSuggest: (word: string, lang: string) => invoke<string[]>("spell_suggest", { word, lang }),
  spellLearn: (word: string, lang: string, ignore: boolean) => invoke<void>("spell_learn", { word, lang, ignore }),
  /** a notification: the system's own, or MultiZilla's own window (`own`) */
  notify: (note: { chat: string; title: string; body: string; icon: string | null }, own: boolean) => invoke<void>("notify", { note, own }),
  /** a chat was read: its notification goes (the system's and MultiZilla's own) */
  withdrawNotify: (chat: string) => invoke<void>("notify_withdraw", { chat }),
  setTray: (unread: number, notify: boolean, tooltip: string) => invoke<void>("set_tray", { unread, notify, tooltip }),
  quit: () => invoke<void>("quit"),
  /** MultiZilla starts again (another web engine) */
  restart: () => invoke<void>("restart"),
};

/** A spelling error: position and length in UTF-16 units, as JavaScript counts. */
export interface SpellError { start: number; len: number; word: string }

export function on<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  return listen<T>(event, (e) => handler(e.payload));
}

/** A Telegram network: "tg" (the first account) or "tg-2", "tg-3", … (the others, each
 * connected at the same time; see docs/plugins/telegram.md). */
export const isTg = (net: string | null | undefined): boolean => net === "tg" || /^tg-\d+$/.test(net ?? "");
/** A Discord account's network: "dc", or "dc-2", … for one more account. */
export const isDc = (net: string | null | undefined): boolean => net === "dc" || /^dc-\d+$/.test(net ?? "");

/** Names of the networks; plugins add theirs at the start (store.init). Another Telegram
 * account is "Telegram 2", "Telegram 3", … */
export const netName: Record<NetId, string> = new Proxy<Record<NetId, string>>(
  { tg: "Telegram", dc: "Discord", irc: "IRC" },
  { get: (o, k) => (typeof k === "string" && !(k in o) && isTg(k) ? `Telegram ${k.slice(3)}` : typeof k === "string" && !(k in o) && isDc(k) ? `Discord ${k.slice(3)}` : Reflect.get(o, k)) },
);

/** The Telegram network of a file: "tg-2:123" -> "tg-2", "123" -> "tg". */
export const fileNet = (file: string): NetId => (/^tg-\d+:/.test(file) ? file.slice(0, file.indexOf(":")) : "tg");

/** A file TDLib has ("123", "tg-2:123"); not a Discord address or a plugin's file ("matrix:mxc://…"). */
export const isTgFile = (file: string): boolean => /^(tg-\d+:)?\d+$/.test(file);

/** The network of a chat key ("tg:…", "dc:…", "irc:…"). */
export const netOfKey = (key: string): NetId => (key.includes(":") ? key.slice(0, key.indexOf(":")) : "tg");
