// After a (re)connection: the newest page of a chat, fetched again, merged with what is shown.
import type { Message } from "./api";

/** `shown` with the messages of `newest` it doesn't have yet (and their fresher copies of
 *  the ones it has), in date order. When `newest` doesn't reach back to what is shown and
 *  there is more before it, the gap can't be filled: `newest` replaces the list (MultiZilla's
 *  own lines stay). Null: nothing new. */
export function mergeNewest(shown: Message[], newest: Message[], more: boolean): { list: Message[]; replaced: boolean } | null {
  if (!newest.length) return null;
  const before = new Set(shown.map((m) => m.id));
  shown = renamed(shown, newest);
  // renamed ones are already the network's copy, with the reactions kept here
  const moved = new Set(shown.filter((m) => !before.has(m.id)).map((m) => m.id));
  const have = new Set(shown.map((m) => m.id));
  const fresh = newest.filter((m) => !have.has(m.id));
  if (!fresh.length) return null;
  const own = (m: Message) => m.kind === "info" && m.id.startsWith("i");
  const real = shown.filter((m) => !own(m));
  const touches = real.length === 0 || fresh.length < newest.length || !more;
  if (!touches) {
    const list = [...shown.filter(own), ...newest];
    return { list: list.sort((a, b) => a.date - b.date), replaced: true };
  }
  const byId = new Map(newest.map((m) => [m.id, m]));
  const list = [...shown.map((m) => (moved.has(m.id) ? m : (byId.get(m.id) ?? m))), ...fresh];
  return { list: list.sort((a, b) => a.date - b.date), replaced: real.length === 0 };
}

/** How far apart (seconds) a shown message and the network's copy of it may be. */
const SAME_WITHIN = 30;

/** `shown` with the messages that `fresh` has under another id (IRC: the server's msgid since
 *  IRCv3 chathistory, instead of MultiZilla's own number) replaced by that copy, so none shows
 *  twice: same sender, kind and text, at most 30 seconds apart, and its old id not in `fresh`.
 *  Its reactions and reply stay when the copy has none, and replies to it point to the new
 *  id. As merge_kept in plugins.rs. */
export function renamed(shown: Message[], fresh: Message[]): Message[] {
  const ids = new Set(fresh.map((m) => m.id));
  const have = new Set(shown.map((m) => m.id));
  const list = [...shown];
  const moved = new Map<string, string>();
  for (const m of fresh) {
    if (have.has(m.id)) continue;
    const i = list.findIndex(
      (o) => !ids.has(o.id) && o.kind === m.kind && o.sender_id === m.sender_id && o.text === m.text && Math.abs(o.date - m.date) <= SAME_WITHIN,
    );
    if (i < 0) continue;
    moved.set(list[i].id, m.id);
    list[i] = { ...m, reactions: m.reactions?.length ? m.reactions : list[i].reactions, reply: m.reply ?? list[i].reply };
  }
  if (!moved.size) return shown;
  return list.map((o) => (o.reply && moved.has(o.reply.id) ? { ...o, reply: { ...o.reply, id: moved.get(o.reply.id)! } } : o));
}

/** Older messages from the network before `shown`: without those `shown` has already,
 *  under their id or another one (see `renamed`). */
export function olderOnly(shown: Message[], older: Message[]): Message[] {
  const have = new Set(shown.map((m) => m.id));
  return older.filter(
    (m) =>
      !have.has(m.id) &&
      !shown.some((o) => o.kind === m.kind && o.sender_id === m.sender_id && o.text === m.text && Math.abs(o.date - m.date) <= SAME_WITHIN),
  );
}
