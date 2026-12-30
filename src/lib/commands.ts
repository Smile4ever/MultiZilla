// /commands, as in ChatZilla and the Python version. Output goes to the MultiZilla tab
// (store.info); errors also to the status line.
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { api, isDc, isTg, netName, netOfKey, type Message, type NetId } from "./api";
import { store, HOME } from "./store.svelte";
import { t } from "./i18n.svelte";
import { parseCoords, parseDuration, parsePoll, parseWhen } from "./cmdparse";
import { saveConversation } from "./save";
import { accountOf, removeAccount, removeQuestion, tgNet } from "./accounts";
import { errText } from "./actions";

export const HELP: string[] = [
  /* i18n */ "Commands:",
  /* i18n */ "/query <name|@user> [text] — open a private conversation (alias /msg)",
  /* i18n */ "/secret [name] — start a secret chat with this person or someone named (Telegram)",
  /* i18n */ "/join <name|@channel|t.me or discord.gg link> — open or join a chat; without an argument: find a group or channel to join",
  /* i18n */ "/list [filter] — show all chats",
  /* i18n */ "/channels [search] — find a group or channel to join, on every network",
  /* i18n */ "/reply <text> — reply to the last message from someone else",
  /* i18n */ "/edit <text> — edit your last message (or: ↑ in an empty line)",
  /* i18n */ "/me <action> — italic message",
  /* i18n */ "/whois <name|@user> — info about someone · /names — member list",
  /* i18n */ "/file — send a file (also: drag it in or paste with Ctrl+V)",
  /* i18n */ "/older — load older messages · /clear — clear the window",
  /* i18n */ "/theme <name> — colours: default, dark, light or a theme of your own (also /motif) · /nick <name> — change your name",
  /* i18n */ "/pin · /unpin — pin or unpin the current chat · /archive · /unarchive · /archived",
  /* i18n */ "/delete — delete the current chat (groups and channels: leave), after asking",
  /* i18n */ "/files — shared photos, videos, files and links of this chat",
  /* i18n */ "/save — save the conversation as a text file (Ctrl+S)",
  /* i18n */ "/part — close the tab · /closeall — close all tabs except pinned ones · /logout · /quit",
  /* i18n */ "/mute [1h|8h|2d|forever] · /unmute — mute the current chat or unmute it",
  /* i18n */ "/silent <text> — send without a notification for the recipient",
  /* i18n */ "/autodelete <1d|1w|30d|off> — new messages in this chat disappear after that time (Telegram, Signal)",
  /* i18n */ "/schedule <time> <text> — send later (18:30, +30m, tomorrow 9:00, 24/12 18:00) · /scheduled — the list",
  /* i18n */ "/poll [-m] [-o] Question? | option 1 | option 2 — poll (-m: multiple answers, -o: public, *option: quiz answer)",
  /* i18n */ "/pinmsg · /unpinmsg — pin the last message / unpin the pinned message",
  /* i18n */ "/block · /unblock [name] — block or unblock someone · /blocked — blocked people",
  /* i18n */ "/bio <text> · /username <name> · /photo — change your profile",
  /* i18n */ "/search <text> — search in all your chats (Ctrl+Shift+F)",
  /* i18n */ "/call [video] — voice or video call (Discord: in Discord's own window)",
  /* i18n */ "/newgroup [name] · /newchannel [name] — new group or new channel",
  /* i18n */ "/invite <name, @user, …> — add members",
  /* i18n */ "/kick · /ban · /unban · /op · /deop <name> — remove, ban, make admin or not",
  /* i18n */ "/title <name> · /topic <description> · /link — name, description or invite link of the group",
  /* i18n */ "/add +32470… First name [Last name] — add a phone number as a contact and open the chat",
  /* i18n */ "/location <lat, lon | address> — send a location · /contact <name> — send a contact card",
  /* i18n */ "/sessions — active sessions (devices) · /privacy — who may see what of you",
  /* i18n */ "/sticker · /gif — choose an emoji, sticker or GIF (Ctrl+E) · /record — record a voice message (Ctrl+R)",
  /* i18n */ "/topics — topics of a forum group · click “💬 comments” under a channel post to comment",
  /* i18n */ "/stories — stories of your contacts · /account [name] — your Telegram accounts (and the page of one)",
  /* i18n */ "/stalk [word] · /unstalk <word> — keywords: messages with that word are highlighted and notify you",
  /* i18n */ "/notify [name] · /unnotify <name> — notify when someone comes online (without a name: the list)",
  /* i18n */ "IRC: /away [text] · /back · /ctcp <nick> <VERSION|PING|TIME> · /notice <nick|#channel> <text> · /mode [+m …] · /bans · /setname <real name> · /join #channel key; other /commands go to the server as they are (/who, /motd …)",
  /* i18n */ "Formatting: **bold**, __italic__, `code`, ~~strike~~, ||spoiler||, [text](https://link) · // at the start sends a literal /",
  /* i18n */ "Bot commands (/start, …) that MultiZilla doesn't know go to the chat in bot conversations and groups",
  /* i18n */ "Keys: Ctrl+PgUp/PgDn switch tabs · Ctrl+Shift+PgUp/PgDn move a tab · Ctrl+Shift+U next unread · Ctrl+F search in this chat · Esc cancels reply/edit",
  /* i18n */ "More keys: Alt+1…9 go to a tab · F6 between the list, the conversation and the input line · Ctrl+O the input line · PgUp/PgDn scroll from the input line · Alt+letter or F10 open the menus · ↑/↓ in the friends list · Esc empties a field",
];

const out = (text: string) => store.info(text);
const err = (text: string) => store.error(text);

function lastOther(chat: string): Message | undefined {
  return [...(store.messages[chat] ?? [])].reverse().find((m) => m.kind === "msg" && !m.out);
}

function lastOwn(chat: string): Message | undefined {
  return [...(store.messages[chat] ?? [])].reverse().find((m) => m.kind === "msg" && m.out);
}

function netOf(chat: string): NetId {
  return netOfKey(chat);
}

function listOf(arg: string): string[] {
  return arg.split(/[,\s]+/).map((s) => s.trim()).filter(Boolean);
}

/** Runs a /command typed in `chat`; false if it isn't one (then it is sent as text). */
export async function command(chat: string, line: string): Promise<boolean> {
  const space = line.indexOf(" ");
  const cmd = (space < 0 ? line.slice(1) : line.slice(1, space)).toLowerCase();
  const arg = space < 0 ? "" : line.slice(space + 1).trim();
  const inChat = chat !== HOME;
  const c = store.chats[chat.split("~")[0]];
  const needChat = () => {
    if (!inChat) err(t("Open a chat first."));
    return inChat;
  };
  const net = inChat ? netOf(chat) : "tg";
  // the Telegram account for account-wide commands: that of the chat, otherwise the first
  const tg = isTg(net) ? net : "tg";

  switch (cmd) {
    case "help":
      for (const l of HELP) out(t(l));
      for (const p of store.featurePlugins.filter((x) => x.enabled)) {
        for (const c of p.commands) out(`/${c.name}${c.help ? ` — ${c.help}` : ""} (${p.name})`);
      }
      return true;
    case "me":
      // IRC has real actions ("* nick waves"); elsewhere it is italics
      if (arg && needChat()) await store.send(chat, net === "irc" ? `/me ${arg}` : `__${arg}__`);
      return true;
    case "clear":
      store.messages[chat] = [];
      store.more[chat] = inChat;
      return true;
    case "secret": {
      // Telegram: a secret chat with the person of this chat, or with someone named
      if (!isTg(net) && !arg) return err(t("Secret chats are Telegram's: use /secret in a Telegram chat, or /secret <name>.")), true;
      const from = arg ? await store.run<string>("find", null, { query: arg, start: true }, tg) : chat;
      if (!from) return true;
      const key = await store.run<string>("secret_chat", from, {});
      if (key) await store.addTab(key);
      return true;
    }
    case "query":
    case "msg": {
      const [target, ...rest] = arg.split(" ");
      if (!target) return false;
      const key = net === "irc"
        ? await store.run<string>("query", chat, { nick: target }, "irc")
        : (await store.run<string>("find", null, { query: target, start: true }, net)) ?? null;
      if (key) {
        await store.addTab(key);
        if (rest.length) await store.send(key, rest.join(" "));
      }
      return true;
    }
    case "join":
    case "open": {
      if (!arg) {
        if (cmd === "join") store.openRooms(inChat ? { net, server: store.chats[chat]?.server ?? undefined } : null);
        else store.panel = "open";
        return true;
      }
      // in a chat of IRC or another plugin: a room on that network. Elsewhere a name that a
      // connected plugin calls its own (plugin.json "rooms.names": Matrix's "#room:server"),
      // and "#channel" IRC or else a plugin that takes # names ("rooms.hash"): never
      // Telegram, which has no # names
      const hash = /^[#&]/.test(arg);
      const matches = (re: string | undefined) => { try { return Boolean(re && new RegExp(re).test(arg)); } catch { return false; } };
      const ready = store.plugins.filter((p) => store.ready[p.id] && p.id !== "irc" && !isDc(p.id) && !isTg(p.id) && p.type !== "feature");
      // (Telegram and Discord are built-in plugins too, but join by name or invite link below)
      const pluginNet = !isDc(net) && !isTg(net) && store.plugins.some((p) => p.id === net) ? net
        : ready.find((p) => matches(store.roomsOf(p.id)?.names))?.id
          ?? (hash && store.ready.irc ? "irc" : hash ? ready.find((p) => store.roomsOf(p.id)?.hash)?.id : undefined)
          ?? null;
      if (hash && !pluginNet) {
        const kinds = ["IRC", ...new Set(store.plugins.filter((p) => !p.account_of && p.rooms?.hash).map((p) => p.name))];
        err(t("{room} is the name of a channel on {networks}: connect one of them first.", { room: arg, networks: kinds.join(" / ") }));
        return true;
      }
      if (pluginNet) {
        const inNet = pluginNet === net ? chat : null;
        const joinRoom = async (target: string) => {
          const key = await store.run<string>("join", inNet, { channel: target, target }, pluginNet);
          if (key) setTimeout(() => store.addTab(key), 1500);
        };
        // a short name ("rooms.short": Matrix's "#addons" without a server): the same name
        // can be a different room on every server. One found: join it; more: ask which one
        const spec = store.roomsOf(pluginNet);
        if (spec?.short && matches(spec.short)) {
          const known = spec.servers ?? [];
          const found = await store.run<{ alias: string; server: string }[]>("resolve", inNet, { name: arg, servers: known.map((m) => m.name) }, pluginNet);
          if (!found) return true;
          if (!found.length) {
            err(t("No room {room} found. Give the whole name, for example #addons:mozilla.org", { room: arg }));
            return true;
          }
          if (found.length === 1) {
            await joinRoom(found[0].alias);
            return true;
          }
          store.choose(t("Which room?"), t("There is a room {room} on more than one server. Which one do you mean?", { room: arg }),
            found.map((f) => {
              const about = known.find((m) => m.name === f.server)?.about;
              return { text: f.alias, sub: about ? t(about) : undefined, run: () => void joinRoom(f.alias) };
            }));
          return true;
        }
        await joinRoom(arg);
        return true;
      }
      // only a group or channel you are in opens straight away; anything else asks first
      // (the backend refuses people and titles that merely contain the text)
      // a Discord invite: with the Discord account of the open chat, otherwise the first
      const which = /discord\.(gg|com\/invite)/.test(arg) ? (isDc(net) ? net : "dc") : tg;
      const info = await store.run<{ title: string; members?: number; description?: string; member: boolean; key?: string }>(
        "join_check", null, { target: arg }, which);
      if (!info) return true;
      if (info.member && info.key) {
        await store.addTab(info.key);
        return true;
      }
      const facts = [info.title, info.members ? t("{n} members", { n: info.members }) : "", info.description ?? ""].filter(Boolean).join(" · ");
      store.confirm(t("Join {chat}?", { chat: facts }), t("Join"), async () => {
        const key = await store.run<string>("join", null, { target: arg }, which);
        await store.openKey(key);
      });
      return true;
    }
    case "part":
    case "close":
    case "leave":
      // IRC: leave the channel itself (/part), after asking whether to join it next time;
      // elsewhere the tab closes
      if (net === "irc" && cmd !== "close" && c?.kind === "group") {
        store.leaveIrc(c);
        return true;
      }
      if (net === "irc" && cmd !== "close") await store.run("leave", chat, {}, "irc");
      store.closeTab(chat);
      return true;
    case "quote":
    case "raw":
      if (arg) await store.run("raw", inChat && net === "irc" ? chat : null, { line: arg }, "irc");
      return true;
    case "closeall":
    case "partall":
      store.closeTabs("all");
      return true;
    case "motif":
    case "scheme":
    case "theme": {
      const m: Record<string, string> = { default: "Standaard", standaard: "Standaard", dark: "Donker", donker: "Donker", light: "Licht", licht: "Licht" };
      const own = store.themes.find((x) => x.id === arg.toLowerCase() || x.name.toLowerCase() === arg.toLowerCase());
      const v = m[arg.toLowerCase()] ?? (own ? `theme:${own.id}` : undefined);
      if (v) store.setConfig({ scheme: v });
      else err(t("Themes: {list}", { list: ["default", "dark", "light", ...store.themes.map((x) => x.id)].join(", ") }));
      return true;
    }
    case "nick":
      if (!arg) return false;
      if (net === "irc") {
        await store.run("nick", chat, { nick: arg }, "irc");
        return true;
      }
      store.confirm(t("Change your {net} name to “{name}”? Everyone sees the new name.", { net: netName[net] ?? store.basePlugin(net)?.name ?? net, name: arg }), t("Change"), async () => {
        const [first, ...last] = arg.split(" ");
        // Telegram has a first and a last name; Discord and plugins (Matrix) one
        const done = isTg(net) ? await store.done("set_name", null, { first, last: last.join(" ") }, net) : await store.done("set_name", chat, { name: arg }, net);
        if (done) out(t("Your name is now {name}", { name: arg }));
      });
      return true;
    case "reply": {
      if (!arg || !needChat()) return true;
      store.replyTo = lastOther(chat) ?? null;
      await store.send(chat, arg);
      return true;
    }
    case "edit": {
      const m = lastOwn(chat);
      if (arg && m) await store.edit(m, arg);
      return true;
    }
    case "whois": {
      // IRC: on the server of this chat
      const r = await store.run<Record<string, unknown>>("whois", arg && !isDc(net) && net !== "irc" ? null : chat, arg ? { query: arg } : {}, net);
      if (r) {
        store.whois = r;
        store.panel = "whois";
      }
      return true;
    }
    case "names": {
      if (!needChat()) return true;
      await store.loadMembers(chat);
      const list = store.members[chat] ?? [];
      out(list.length ? t("Members of {name}: {list}", { name: store.title(chat), list: list.map((m) => (m.role === "owner" || m.role === "admin" ? "@" : "") + m.name).join(", ") })
        : t("No member list available for {name}.", { name: store.title(chat) }));
      return true;
    }
    case "channels":
    case "rooms": {
      const c0 = chat ? store.chats[chat] : undefined;
      const n = c0 ? netOfKey(c0.key) : null;
      store.openRooms({ net: n ?? undefined, server: c0?.server ?? undefined, query: arg });
      return true;
    }
    case "list": {
      const q = arg.toLowerCase();
      const chats = store.sortedChats().filter((x) => x.title.toLowerCase().includes(q));
      // every chat name clickable: the translated line is split around {list}
      const shown = chats.slice(0, 150);
      const [before, after = ""] = t("{n} chats: {list}", { n: chats.length, list: "\u0000" }).split("\u0000");
      const links: NonNullable<Message["links"]> = [{ text: before }];
      shown.forEach((x, i) => {
        if (i) links.push({ text: ", " });
        links.push({ text: x.title, key: x.key });
        if (x.unread) links.push({ text: ` (${x.unread})` });
      });
      links.push({ text: after });
      store.info(links.map((p) => p.text).join(""), "info", links);
      return true;
    }
    case "delete":
      if (!needChat() || !c) return true;
      if (net === "irc" && c.kind === "group") {
        store.leaveIrc(c);
        return true;
      }
      store.confirm(c.kind === "private" || c.kind === "bot" ? t("Delete the whole conversation with {name}? This can't be undone.", { name: c.title })
        : t("Leave {name}?", { name: c.title }), c.kind === "private" || c.kind === "bot" ? t("Delete") : t("Leave"), async () => {
        if (await store.done("delete_chat", chat)) store.closeTab(chat);
      }, true);
      return true;
    case "pin":
    case "unpin":
      if (needChat()) await store.setPinned(chat, cmd === "pin");
      return true;
    case "archive":
    case "unarchive":
      if (needChat()) await store.archive(chat, cmd === "archive");
      return true;
    case "archived":
      store.showArchived = !store.showArchived;
      return true;
    case "files":
    case "media":
    case "shared":
      if (needChat()) store.panel = "shared";
      return true;
    case "file":
    case "upload":
    case "send": {
      if (!needChat()) return true;
      const picked = await openDialog({ multiple: true });
      const paths = Array.isArray(picked) ? picked : picked ? [picked] : [];
      await store.sendFiles(chat, paths.map(String), arg);
      return true;
    }
    case "older":
      await store.loadOlder(chat);
      return true;
    case "quit":
    case "exit":
      await api.quit();
      return true;
    case "save":
    case "log":
      if (needChat()) await saveConversation(chat);
      return true;
    case "logout": {
      // in a chat: its account, with the same question as in Preferences; elsewhere the list
      const row = inChat ? accountOf(chat) : undefined;
      if (!row?.removable) {
        store.openPrefs("accounts");
        return true;
      }
      const q = removeQuestion(row);
      store.confirm(`${q.title} ${q.text}`, t("Remove"), () => void removeAccount(row), true);
      return true;
    }
    case "mute": {
      if (!needChat()) return true;
      try {
        const secs = arg ? parseDuration(arg) : 8 * 3600;
        await store.setMuted(chat, secs ?? 366 * 86400);
        out(t("Muted: {chat}", { chat: store.title(chat) }));
      } catch (e) {
        err(String((e as Error).message ?? e));
      }
      return true;
    }
    case "unmute":
      if (needChat()) await store.setMuted(chat, 0);
      return true;
    // away with a text, and back, where the plugin says it can (plugin.json "can": "away");
    // otherwise on (IRC: to its server, below)
    case "away":
    case "back":
      if (!store.pluginCan(net, "away")) break;
      if (await store.done("away", chat, { away: cmd === "away", text: arg }, net)) out(cmd === "away" ? t("You are away.") : t("You are back."));
      return true;
    case "autodelete": {
      if (!arg || !needChat()) return false;
      const off = ["off", "uit", "0"].includes(arg.trim().toLowerCase());
      let secs = 0;
      try {
        secs = off ? 0 : (parseDuration(arg) ?? 0);
      } catch (e) {
        err(String((e as Error).message ?? e));
        return true;
      }
      if (await store.done("autodelete", chat, { seconds: secs }))
        out(secs ? t("New messages in this chat now disappear after {time}.", { time: arg.trim() }) : t("Messages in this chat no longer disappear."));
      return true;
    }
    case "silent":
    case "stil":
      if (arg && needChat()) await store.send(chat, `/silent ${arg}`);
      return true;
    case "schedule":
    case "later": {
      if (!needChat()) return true;
      try {
        const [when, text] = parseWhen(arg);
        if (!text) throw new Error(t("Give a text after the time."));
        const r = await store.run("schedule", chat, { text, date: Math.floor(when.getTime() / 1000) });
        if (r !== null) out(t("Scheduled for {when}: {text}", { when: when.toLocaleString(), text }));
      } catch (e) {
        err(String((e as Error).message ?? e));
      }
      return true;
    }
    case "call":
    case "bel":
      if (!needChat()) return true;
      if (isDc(netOfKey(chat))) {
        if (await store.done("call", chat)) out(t("Discord's window shows this conversation: start the call with its phone or camera button."));
      } else if (store.pluginCan(netOfKey(chat), "call")) {
        // a plugin that calls itself (plugin.json "can": "call"): the call bar follows it
        const video = /^(video|camera)$/i.test(arg.trim());
        if (video && !store.pluginCan(netOfKey(chat), "video_call")) err(t("Video calls aren't possible on this network in MultiZilla yet: calling with sound."));
        await store.done("call", chat, video ? { video: true } : {}, netOfKey(chat));
      } else {
        err(t("Calls on {net} aren't possible in MultiZilla yet.", { net: netName[netOfKey(chat)] ?? store.basePlugin(netOfKey(chat))?.name ?? netOfKey(chat) }));
      }
      return true;
    case "scheduled":
      if (needChat()) store.panel = "scheduled";
      return true;
    case "block":
    case "unblock": {
      const on = cmd === "block";
      const target = arg ? await store.run<string>("find", null, { query: arg }, net) : chat;
      if (!target) return true;
      store.confirm(on ? t("Block {name}? They can no longer send you messages.", { name: store.title(target) }) : t("Unblock {name}?", { name: store.title(target) }),
        on ? t("Block") : t("Unblock"), async () => {
          if (await store.done("block", target, { on })) out(on ? t("{name} is blocked.", { name: store.title(target) }) : t("{name} is unblocked.", { name: store.title(target) }));
        }, on);
      return true;
    }
    case "blocked":
      store.openPrefs(net);
      return true;
    case "bio":
      if (await store.done("set_bio", null, { bio: arg }, net)) out(t("Your bio is changed."));
      return true;
    case "username":
      if (!arg) return false;
      if (await store.done("set_username", null, { username: arg }, tg)) out(t("Your username is now @{name}.", { name: arg.replace(/^@/, "") }));
      return true;
    case "photo":
    case "avatar": {
      const picked = await openDialog({ filters: [{ name: t("Pictures"), extensions: ["jpg", "jpeg", "png", "webp"] }] });
      // the chat's network when its plugin can (plugin.json "can": "photo"), otherwise Telegram
      const where = store.pluginCan(net, "photo") ? net : tg;
      if (picked && (await store.done("set_photo", null, { path: String(picked) }, where))) out(t("Your profile photo is changed."));
      return true;
    }
    case "search":
    case "find":
    case "zoek":
      store.searchIn = null;
      store.panel = "search";
      queueMicrotask(() => window.dispatchEvent(new CustomEvent("mz-search", { detail: arg })));
      return true;
    case "poll": {
      if (!needChat()) return true;
      try {
        const p = parsePoll(arg);
        const r = await store.run("poll", chat, { ...p });
        if (r) store.messages[chat]?.push(r as Message);
      } catch (e) {
        err(String((e as Error).message ?? e));
      }
      return true;
    }
    case "pinmsg": {
      const m = [...(store.messages[chat] ?? [])].reverse().find((x) => x.kind === "msg");
      if (m) await store.pinMessage(m, true);
      return true;
    }
    case "unpinmsg": {
      // the one the header shows
      const m = store.facts[chat.split("~")[0]]?.pinned ?? [...(store.messages[chat] ?? [])].reverse().find((x) => x.pinned);
      if (m) await store.pinMessage(m as Message, false);
      return true;
    }
    case "newgroup":
    case "newchannel":
      store.panel = "newgroup";
      queueMicrotask(() => window.dispatchEvent(new CustomEvent("mz-newgroup", { detail: { title: arg, channel: cmd === "newchannel" } })));
      return true;
    case "invite":
      if (!needChat()) return true;
      if (!arg) {
        store.managing = chat;
        store.panel = "manage";
        return true;
      }
      if (await store.done("invite", chat, { names: listOf(arg) })) out(t("Invited: {list}", { list: arg }));
      return true;
    case "kick":
    case "ban":
    case "unban":
    case "op":
    case "deop":
      if (!arg || !needChat()) return false;
      store.confirm(t("/{cmd} {name} in {chat}?", { cmd, name: arg, chat: store.title(chat) }), t("Yes"), async () => {
        if (await store.done(cmd, chat, { query: arg })) out(t("Done: /{cmd} {name}", { cmd, name: arg }));
      }, cmd === "kick" || cmd === "ban");
      return true;
    case "title":
      if (!arg || !needChat()) return false;
      if (await store.done("title", chat, { text: arg })) out(t("New name: {name}", { name: arg }));
      return true;
    case "topic":
      if (!needChat()) return true;
      if (await store.done("topic", chat, { text: arg })) out(t("The description is changed."));
      return true;
    case "link": {
      if (!needChat()) return true;
      const link = store.facts[chat]?.link ?? (await store.run<string>("invite_link", chat));
      if (link) {
        await navigator.clipboard.writeText(link);
        out(t("Invite link (copied): {link}", { link }));
      }
      return true;
    }
    case "add": {
      const m = /^(\+?[\d\s()-]{6,})\s+(\S+)(?:\s+(.+))?$/.exec(arg);
      if (!m) {
        err(t("Usage: /add +32470… First name [Last name]"));
        return true;
      }
      const key = await store.run<string>("add_contact", null, { phone: m[1].replace(/[\s()-]/g, ""), first: m[2], last: m[3] ?? "" }, tg);
      await store.openKey(key);
      return true;
    }
    case "location": {
      if (!arg || !needChat()) return false;
      const coords = parseCoords(arg);
      const sendAt = async (lat: number, lon: number) => {
        if (isDc(net)) {
          await store.send(chat, `📍 https://www.openstreetmap.org/?mlat=${lat}&mlon=${lon}#map=16/${lat}/${lon}`);
          return;
        }
        const r = await store.run("location", chat, { lat, lon });
        if (r) store.messages[chat]?.push(r as Message);
      };
      if (coords) await sendAt(...coords);
      else store.confirm(t("Look up “{address}” on OpenStreetMap? The address is sent to their server.", { address: arg }), t("Look up"), async () => {
        const found = await api.geocode(arg).catch((e) => { err(String(e)); return null; });
        if (found) await sendAt(found[0], found[1]);
        else err(t("Address not found: {text}", { text: arg }));
      });
      return true;
    }
    case "contact": {
      if (!arg || !needChat()) return false;
      const q = arg.toLowerCase();
      const g = store.contacts.find((x) => x.name.toLowerCase().includes(q) && x.phones.length);
      if (g && isTg(net)) {
        const [first, ...last] = g.name.split(" ");
        const r = await store.run("contact", chat, { phone: g.phones[0], first, last: last.join(" ") });
        if (r) store.messages[chat]?.push(r as Message);
        return true;
      }
      const found = await store.run<{ user: string; name: string; first: string; last: string; phone: string | null }[]>("contacts", null, {}, tg);
      const hit = found?.find((x) => x.name.toLowerCase().includes(q));
      if (!hit) {
        err(t("Nobody found for “{text}”.", { text: arg }));
        return true;
      }
      if (isDc(net)) await store.send(chat, `👤 ${hit.name}${hit.phone ? ` ${hit.phone}` : ""}`);
      else {
        const r = await store.run("contact", chat, { phone: hit.phone ?? "", first: hit.first, last: hit.last, user: hit.user });
        if (r) store.messages[chat]?.push(r as Message);
      }
      return true;
    }
    case "sessions":
    case "privacy":
      // the chat's network when its plugin has that page (plugin.json "can"), otherwise Telegram
      store.openPrefs(store.pluginCan(net, cmd) ? `plugin:${net}` : isDc(net) && cmd === "sessions" ? net : tg);
      queueMicrotask(() => document.getElementById(cmd)?.scrollIntoView());
      return true;
    case "sticker":
    case "gif":
    case "emoji":
      if (needChat()) store.panel = "picker";
      return true;
    case "record":
      if (needChat()) window.dispatchEvent(new CustomEvent("mz-record"));
      return true;
    case "topics":
      if (needChat()) store.panel = "topics";
      return true;
    case "stories":
      store.panel = "stories";
      return true;
    case "account": {
      const accounts = (store.config.accounts as string[]) ?? [""];
      if (!arg) {
        out(t("Accounts: {list}", { list: accounts.map((a) => `${netName[tgNet(a) ?? "tg"]}: ${store.config.account_labels?.[a] || a || t("first account")}`).join(", ") }));
        return true;
      }
      const a = accounts.find((x) => x === arg || (store.config.account_labels?.[x] ?? "").toLowerCase().includes(arg.toLowerCase()));
      if (a === undefined) err(t("No account “{name}”.", { name: arg }));
      // all are connected: this opens its page (profile, privacy, sessions)
      else store.openPrefs(tgNet(a) ?? "tg");
      return true;
    }
    case "stalk": {
      const words = ((store.config.stalk_words as string[]) ?? []).slice();
      if (!arg) {
        out(words.length ? t("Keywords: {list}", { list: words.join(", ") }) : t("No keywords yet. /stalk <word> adds one."));
        return true;
      }
      if (!words.includes(arg)) words.push(arg);
      await store.setConfig({ stalk_words: words });
      out(t("Keyword added: {word}", { word: arg }));
      return true;
    }
    case "unstalk": {
      const words = ((store.config.stalk_words as string[]) ?? []).filter((w) => w.toLowerCase() !== arg.toLowerCase());
      await store.setConfig({ stalk_words: words });
      out(t("Keyword removed: {word}", { word: arg }));
      return true;
    }
    case "notify":
    case "unnotify": {
      const list = store.notifyOnline().slice();
      if (!arg && cmd === "notify") {
        out(list.length ? t("Notify when online: {list}", { list: list.map((k) => store.title(k)).join(", ") }) : t("Nobody on the list. /notify <name> adds someone."));
        return true;
      }
      const key = arg ? (Object.values(store.chats).find((x) => x.title.toLowerCase() === arg.toLowerCase() && (x.kind === "private"))?.key
        ?? (await store.run<string>("find", net === "irc" ? chat : null, { query: arg }, net))) : chat;
      if (!key) return true;
      const on = cmd === "notify" ? !list.includes(key) : false;
      const next = on ? [...list, key] : list.filter((k) => k !== key);
      await store.setConfig({ notify_online: next });
      out(on ? t("You get a notification when {name} comes online.", { name: store.title(key) }) : t("No more notifications for {name}.", { name: store.title(key) }));
      return true;
    }
  }
  // a command of a feature plugin (docs/plugins/README.md, Feature plugins)
  const feature = store.featureCommand(cmd);
  if (feature) {
    try {
      const r = await api.pluginCommand(feature.id, cmd, arg, chat);
      if (r?.say) {
        if (inChat) await store.send(chat, r.say);
        else out(`${feature.name}: ${r.say}`);
      }
      if (r?.info) store.chatInfo(chat, `${feature.name}: ${r.info}`);
    } catch (e) {
      err(`${feature.name}: /${cmd}: ${errText(e)}`);
    }
    return true;
  }
  // IRC: /away, /ctcp, /notice, /mode, /bans in the plugin, anything else to the server as
  // it is (/who, /list …), as ChatZilla did; never as text into the channel
  if (net === "irc" && inChat) {
    await store.run("command", chat, { name: cmd, arg }, "irc");
    return true;
  }
  // a bot command (/start, /settings, /cmd@bot …): it goes to the chat as usual
  if (c && c.can_send && (c.kind === "bot" || c.kind === "group")) return false;
  err(t("Unknown command or missing argument: /{command}. Try /help, or type //{line} to send it literally.", { command: cmd, line: line.slice(1) }));
  return true;
}
