// The links of the message menu: the one in the message itself, and the one to the message.
import { isDc, isTg, netOfKey } from "./api";

/** Whether messages of this chat have a link of their own. Telegram only gives them in
 *  supergroups and channels, whose ids are -100 and ten digits or more; people, bots and basic
 *  groups have none. Discord has them everywhere, a plugin when it says so ("message_link"). */
export function hasMessageLink(key: string, pluginCan: (net: string, what: string) => boolean): boolean {
  const net = netOfKey(key);
  if (isTg(net)) return /^[^:]+:-1\d{12}(~|$)/.test(key);
  return isDc(net) || pluginCan(net, "message_link");
}

/** The link "Copy link" copies: the one under the pointer or finger, or the only one there is. */
export function linkToCopy(pressed: string | null, all: string[]): string | null {
  const one = pressed ?? (new Set(all).size === 1 ? all[0] : null);
  return one ? one.replace(/^mailto:/i, "") : null;
}
