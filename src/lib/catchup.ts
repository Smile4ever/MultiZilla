// After a (re)connection: the newest page of a chat, fetched again, merged with what is shown.
import type { Message } from "./api";

/** `shown` with the messages of `newest` it doesn't have yet (and their fresher copies of
 *  the ones it has), in date order. When `newest` doesn't reach back to what is shown and
 *  there is more before it, the gap can't be filled: `newest` replaces the list (MultiZilla's
 *  own lines stay). Null: nothing new. */
export function mergeNewest(shown: Message[], newest: Message[], more: boolean): { list: Message[]; replaced: boolean } | null {
  if (!newest.length) return null;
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
  const list = [...shown.map((m) => byId.get(m.id) ?? m), ...fresh];
  return { list: list.sort((a, b) => a.date - b.date), replaced: real.length === 0 };
}
