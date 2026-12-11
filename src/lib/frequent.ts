// The chats you use most, for MultiZilla's own tab. Each chat has a score that goes up when
// you open it or send something in it and halves every two weeks, so what you used lately
// counts more than what you used a lot long ago. Kept in usage.json in the settings folder.
import type { Chat } from "./api";

export interface Use {
  /** the score at `at` */
  score: number;
  /** when the score was last raised (ms) */
  at: number;
  /** taken out of the list by hand: not shown until you use it again */
  hidden?: boolean;
}

export const HALF_LIFE = 14 * 86400_000;
/** below this a chat drops out of usage.json (about four months unused after one visit) */
const FORGET = 0.002;

/** The score now. */
export function decayed(u: Use, now: number): number {
  return u.score * 0.5 ** (Math.max(0, now - u.at) / HALF_LIFE);
}

/** The score after one more use (a chat taken out of the list comes back). */
export function bump(u: Use | undefined, now: number, weight = 1): Use {
  return { score: (u ? decayed(u, now) : 0) + weight, at: now };
}

/** usage.json without the chats nobody used for months (those taken out stay out). */
export function pruned(usage: Record<string, Use>, now: number): Record<string, Use> {
  return Object.fromEntries(Object.entries(usage).filter(([, u]) => u.hidden || decayed(u, now) >= FORGET));
}

/** At most `n` chats, most used first. Too few scores yet (a new installation): then the
 *  chats you sent something in lately, then those with the latest messages. */
export function frequent(chats: Chat[], usage: Record<string, Use>, n: number, now: number): Chat[] {
  chats = chats.filter((c) => !usage[c.key]?.hidden);
  const score = (c: Chat) => (usage[c.key] ? decayed(usage[c.key], now) : 0);
  const used = chats.filter((c) => score(c) >= FORGET).sort((a, b) => score(b) - score(a));
  const out = used.slice(0, n);
  const have = new Set(out.map((c) => c.key));
  const fill = (list: Chat[]) => {
    for (const c of list) {
      if (out.length >= n) return;
      if (!have.has(c.key)) { out.push(c); have.add(c.key); }
    }
  };
  fill(chats.filter((c) => (c.sent ?? 0) > 0).sort((a, b) => b.sent - a.sent));
  fill(chats.filter((c) => !c.archived && !c.muted).sort((a, b) => b.rank - a.rank));
  return out;
}
