// The link to the Rust side: types of what comes back, and one function per command.
// Ids are strings everywhere (Discord ids don't fit in a JavaScript number).
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type NetId = "tg" | "dc";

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
}

export interface PollOption { id: string; text: string; votes: number; percent: number; chosen: boolean; correct: boolean }
export interface Poll { question: string; options: PollOption[]; total: number; multiple: boolean; anonymous: boolean; quiz: boolean; closed: boolean }
export interface Button { text: string; kind: "callback" | "url" | "copy" | "other"; data: string }

export interface Reaction {
  emoji: string;
  count: number;
  mine: boolean;
}

export interface Message {
  chat: string;
  id: string;
  date: number;
  sender_id: string | null;
  sender: string;
  out: boolean;
  kind: "msg" | "join" | "part" | "service" | "info" | "error";
  html: string;
  text: string;
  media: Media[];
  reply: { id: string; sender: string; snippet: string } | null;
  reactions: Reaction[];
  edited: boolean;
  pinned: boolean;
  mentioned: boolean;
  forwarded: string | null;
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

export interface StartState {
  config: Config;
  is_new: boolean;
  networks: NetId[];
  has_token: boolean;
  has_keys: boolean;
  identity: { tg: Identity | null; dc: Identity | null };
  chats: Chat[];
  settings_dir: string;
  demo: boolean;
  stream_port: number | null;
  language_arg: string | null;
}

export const api = {
  getState: () => invoke<StartState>("get_state"),
  setConfig: (values: Config) => invoke<void>("set_config", { values }),
  startNetworks: (networks?: NetId[]) => invoke<void>("start_networks", { networks: networks ?? null }),

  tgStart: () => invoke<void>("tg_start"),
  tgSetKeys: (apiId: number, apiHash: string) => invoke<void>("tg_set_keys", { apiId, apiHash }),
  tgPhone: (phone: string, adding = false) => invoke<void>("tg_phone", { phone, adding }),
  tgCode: (code: string, adding = false) => invoke<void>("tg_code", { code, adding }),
  tgPassword: (password: string, adding = false) => invoke<void>("tg_password", { password, adding }),
  tgRestartLogin: (adding = false) => invoke<void>("tg_restart_login", { adding }),
  tgLogout: () => invoke<void>("tg_logout"),
  tgAddStart: () => invoke<void>("tg_add_start"),
  tgAddCancel: () => invoke<void>("tg_add_cancel"),
  tgSwitch: (account: string) => invoke<void>("tg_switch", { account }),
  identity: (net: NetId) => invoke<Identity | null>("identity", { net }),

  dcStart: () => invoke<void>("dc_start"),
  dcLogout: () => invoke<void>("dc_logout"),
  dcShow: () => invoke<void>("dc_show"),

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
  saveFile: (src: string, dst: string) => invoke<void>("save_file", { src, dst }),
  writeText: (path: string, text: string) => invoke<void>("write_text", { path, text }),
  readText: (path: string) => invoke<string>("read_text", { path }),
  storeGet: <T = unknown>(name: string) => invoke<T | null>("store_get", { name }),
  storeSet: (name: string, value: unknown) => invoke<void>("store_set", { name, value }),
  geocode: (address: string) => invoke<[number, number] | null>("geocode", { address }),
  isRisky: (path: string) => invoke<boolean>("is_risky", { path }),
  logPath: () => invoke<string | null>("log_path"),
  setTray: (unread: number, notify: boolean, tooltip: string) => invoke<void>("set_tray", { unread, notify, tooltip }),
  quit: () => invoke<void>("quit"),
};

export function on<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  return listen<T>(event, (e) => handler(e.payload));
}

export const netName: Record<NetId, string> = { tg: "Telegram", dc: "Discord" };
