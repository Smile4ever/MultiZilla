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
}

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
  /** shown in grey: deleted by someone else (preference keep_deleted) */
  deleted?: boolean;
}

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
};

export function on<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  return listen<T>(event, (e) => handler(e.payload));
}

export const netName: Record<NetId, string> = { tg: "Telegram", dc: "Discord" };
