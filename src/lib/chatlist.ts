// The chat list's order beyond sorting: groups you haven't opened for a while go into a
// folded "Rarely read" block, and channels of one Discord server stand together under that
// server, foldable as in Discord.
import type { Chat } from "./api";
import type { Use } from "./frequent";

export const DAY = 86400_000;

/** A person (private chat or bot), not a group: those are never "rarely read". */
export const isPerson = (c: Chat) => c.kind === "private" || c.kind === "bot";

export interface RareRule {
  /** after how many days without opening it a group counts as rarely read; 0: never */
  days: number;
  /** when MultiZilla started keeping track (ms): nothing is rare sooner than `days` after */
  since: number;
  now: number;
  usage: Record<string, Use>;
  /** chats open in a tab */
  open: Set<string>;
}

/** When you last used this chat (ms): opened or wrote in it, as far as known. */
export function lastUsed(c: Chat, usage: Record<string, Use>): number {
  const u = usage[c.key];
  return Math.max(u && !u.hidden ? u.at : 0, (c.sent ?? 0) * 1000);
}

/** A group you haven't opened for `days` days: not pinned, not open in a tab, and nothing
 *  that calls you (a mention or one of your keywords pulls it out). */
export function isRare(c: Chat, r: RareRule): boolean {
  if (!r.days || isPerson(c) || c.pinned || c.archived || c.mentions > 0 || r.open.has(c.key)) return false;
  return r.now - Math.max(lastUsed(c, r.usage), r.since) > r.days * DAY;
}

export type Row =
  | { kind: "chat"; chat: Chat }
  | { kind: "server"; id: string; net: string; guild: string; name: string; photo: string | null; chats: Chat[]; unread: number; mentions: number };

/** A Discord server as one account sees it: its id for the first account ("dc"), with the
 *  account before it for another ("dc-2/<id>"), so the same server on two accounts are two. */
export const serverId = (c: Chat): string => (c.net === "dc" || !c.net ? c.guild! : `${c.net}/${c.guild}`);

/** The sorted list with the channels of each Discord server together under that server, at
 *  the place of its first channel. A server with one channel in the list stays a plain row. */
export function byServer(sorted: Chat[]): Row[] {
  const per = new Map<string, Chat[]>();
  for (const c of sorted) if (c.guild) per.set(serverId(c), [...(per.get(serverId(c)) ?? []), c]);
  const out: Row[] = [];
  const placed = new Set<string>();
  for (const c of sorted) {
    const list = c.guild ? per.get(serverId(c))! : null;
    if (!list || list.length < 2) {
      out.push({ kind: "chat", chat: c });
      continue;
    }
    const id = serverId(c);
    if (placed.has(id)) continue;
    placed.add(id);
    out.push({
      kind: "server",
      id,
      net: c.net,
      guild: c.guild!,
      name: c.server || c.guild!,
      photo: c.photo,
      chats: list,
      unread: list.filter((x) => !x.muted).reduce((n, x) => n + x.unread, 0),
      mentions: list.reduce((n, x) => n + x.mentions, 0),
    });
  }
  return out;
}

/** "Server › #channel" → "#channel" under its server's heading. */
export function channelName(c: Chat): string {
  const i = c.title.indexOf(" › ");
  return c.guild && i > 0 ? c.title.slice(i + 3) : c.title;
}
