// What an action is called, so that a message always says what could not be done
// ("Editing a message is not possible on IRC."), never just "Not possible." The keys are
// the methods and `act` operations of the networks and plugins, and the commands of the
// interface; Rust names them in its errors (src-tauri/src/actions.rs) and errText puts the
// name in.
import { t } from "./i18n.svelte";

const NAMES: Record<string, string> = {
  send: /* i18n */ "Sending a message",
  send_text: /* i18n */ "Sending a message",
  edit: /* i18n */ "Editing a message",
  edit_text: /* i18n */ "Editing a message",
  delete: /* i18n */ "Deleting a message",
  delete_messages: /* i18n */ "Deleting a message",
  react: /* i18n */ "Reacting with an emoji",
  unreact: /* i18n */ "Removing a reaction",
  pin_message: /* i18n */ "Pinning a message",
  set_pinned: /* i18n */ "Pinning a chat",
  set_muted: /* i18n */ "Muting a chat",
  mute: /* i18n */ "Muting a chat",
  load_older: /* i18n */ "Loading older messages",
  open_chat: /* i18n */ "Opening a chat",
  find: /* i18n */ "Finding people or groups",
  find_by_phone: /* i18n */ "Finding someone by phone number",
  block: /* i18n */ "Blocking someone",
  secret_chat: /* i18n */ "Starting a secret chat",
  blocked: /* i18n */ "The list of blocked people",
  topic: /* i18n */ "Changing the topic",
  title: /* i18n */ "Renaming a group",
  set_photo: /* i18n */ "Changing a photo",
  set_name: /* i18n */ "Changing your name",
  set_username: /* i18n */ "Changing your username",
  set_bio: /* i18n */ "Changing your bio",
  schedule: /* i18n */ "Scheduling a message",
  scheduled: /* i18n */ "Scheduled messages",
  send_now: /* i18n */ "Sending a scheduled message now",
  open_user: /* i18n */ "Opening a private chat",
  query: /* i18n */ "Opening a private chat",
  join: /* i18n */ "Joining a group or channel",
  join_check: /* i18n */ "Joining a group or channel",
  invite_link: /* i18n */ "An invite link",
  invite: /* i18n */ "Inviting someone",
  invites: /* i18n */ "Invitations",
  contacts: /* i18n */ "The contact list",
  contact: /* i18n */ "Sending a contact",
  add_contact: /* i18n */ "Adding a contact",
  topics: /* i18n */ "Forum topics",
  sessions: /* i18n */ "The list of sessions",
  terminate: /* i18n */ "Ending a session",
  stream: /* i18n */ "Playing a video while it downloads",
  story: /* i18n */ "Stories",
  stories: /* i18n */ "Stories",
  poll: /* i18n */ "Polls",
  vote: /* i18n */ "Voting in a poll",
  stop_poll: /* i18n */ "Stopping a poll",
  sticker: /* i18n */ "Stickers",
  sticker_set: /* i18n */ "Stickers",
  sticker_sets: /* i18n */ "Stickers",
  gif: /* i18n */ "GIFs",
  gifs: /* i18n */ "GIFs",
  shared: /* i18n */ "Shared media",
  search: /* i18n */ "Searching messages",
  reactors: /* i18n */ "Seeing who reacted",
  raw: /* i18n */ "Sending a raw line to the server",
  nick: /* i18n */ "Changing your nickname",
  privacy: /* i18n */ "Privacy settings",
  privacy_set: /* i18n */ "Privacy settings",
  new_group: /* i18n */ "Making a group or channel",
  members: /* i18n */ "The member list",
  me_full: /* i18n */ "Your profile",
  location: /* i18n */ "Sending a location",
  link: /* i18n */ "A link to a message",
  leave: /* i18n */ "Leaving a chat",
  delete_chat: /* i18n */ "Deleting a chat",
  info: /* i18n */ "Chat information",
  forward: /* i18n */ "Forwarding messages",
  draft: /* i18n */ "Keeping a draft",
  directory: /* i18n */ "Finding channels",
  comments: /* i18n */ "Comments",
  call: /* i18n */ "Calling",
  calls: /* i18n */ "Calling",
  whois: /* i18n */ "Looking someone up",
  kick: /* i18n */ "Removing someone from a group",
  ban: /* i18n */ "Banning someone",
  unban: /* i18n */ "Unbanning someone",
  op: /* i18n */ "Making someone an admin",
  deop: /* i18n */ "Taking admin rights away",
  archive: /* i18n */ "Archiving a chat",
  button: /* i18n */ "Bot buttons",
  read_mentions: /* i18n */ "Marking mentions as read",
  logout: /* i18n */ "Logging out",
  file: /* i18n */ "Sending a file",
  files: /* i18n */ "Sending a file",
  // commands of the interface (demo mode answers these itself)
  tg_add_start: /* i18n */ "Adding a Telegram account",
  tg_remove_account: /* i18n */ "Removing a Telegram account",
  dc_logout: /* i18n */ "Removing the Discord account",
  irc_remove_server: /* i18n */ "Removing an IRC server",
  dc_show: /* i18n */ "Discord's own window",
  irc_start: /* i18n */ "Connecting to IRC",
  plugin_start: /* i18n */ "Starting a plugin",
  plugin_add_account: /* i18n */ "Adding an account",
  plugin_remove_account: /* i18n */ "Removing an account",
  save_file: /* i18n */ "Saving a file",
};

/** "{action} is not possible in demo mode…": what demo mode can't do, as an error. */
export function notInDemo(action: string): string {
  return JSON.stringify({ text: /* i18n */ "{action} is not possible in demo mode: it only has made-up chats.", vars: { action } });
}

/** The name of an action, translated, as the start of a sentence; an unknown one as it is. */
export function actionName(action: string): string {
  return NAMES[action] ? t(NAMES[action]) : `“${action}”`;
}

/** Telegram's error codes (TDLib passes them on as they are) that a person should understand. */
const TG_ERRORS: Record<string, string> = {
  FRESH_RESET_AUTHORISATION_FORBIDDEN: /* i18n */ "Telegram only lets a session end other sessions once it has been logged in for 24 hours. MultiZilla's session is newer: try again later, or end the session from your phone.",
  // adding someone to a group
  USER_ALREADY_PARTICIPANT: /* i18n */ "That person is already in the group.",
  USER_PRIVACY_RESTRICTED: /* i18n */ "That person's privacy settings don't allow others to add them to groups. Send them an invite link instead.",
  USER_NOT_MUTUAL_CONTACT: /* i18n */ "Telegram only lets you add someone who has you in their contacts too. Send them an invite link instead.",
  USER_CHANNELS_TOO_MUCH: /* i18n */ "That person is already in too many groups and channels.",
  USERS_TOO_MUCH: /* i18n */ "The group is full.",
  USER_KICKED: /* i18n */ "That person was removed from the group: unban them first.",
  CHAT_ADMIN_REQUIRED: /* i18n */ "Only an admin of this group can do that.",
  CHAT_WRITE_FORBIDDEN: /* i18n */ "You can't write in this chat.",
  PEER_FLOOD: /* i18n */ "Telegram temporarily limits what this account can do (too many requests to people you don't know). Try again later.",
};

/** An error from Rust or a plugin, translated. Most are English text; one that names an
 *  action comes as JSON, {"text": "{action} is not possible on {net}.", "vars": {…}}, so the
 *  sentence is translated and the action gets its name (see src-tauri/src/actions.rs). */
export function errText(e: unknown): string {
  const s = String(e).replace(/^Error: /, "");
  if (s.startsWith("{")) {
    try {
      const v = JSON.parse(s) as { text?: unknown; vars?: Record<string, unknown> };
      if (typeof v.text === "string") {
        const vars: Record<string, string | number> = {};
        for (const [k, x] of Object.entries(v.vars ?? {})) vars[k] = k === "action" ? actionName(String(x)) : typeof x === "number" ? x : t(String(x));
        return t(v.text, vars);
      }
    } catch {
      // not ours: shown as it is
    }
  }
  // Telegram's codes, bare or as TDLib passes them on ("400: USER_ALREADY_PARTICIPANT")
  const code = s.match(/^(?:\d+: )?([A-Z][A-Z_]+)$/)?.[1];
  if (code && TG_ERRORS[code]) return t(TG_ERRORS[code]);
  const flood = s.match(/^(?:Too Many Requests: retry after |FLOOD_WAIT_)(\d+)$/);
  if (flood) return t("Telegram asks to wait {n} seconds before trying again.", { n: Number(flood[1]) });
  return t(s);
}
