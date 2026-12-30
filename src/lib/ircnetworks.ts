// IRC networks to choose from in Preferences › IRC, from the directory at
// https://irc.dbase.in.rs/irc/networks (December 2026, ordered by average users). The site
// keeps live statistics and more networks: Preferences links to it.

export const IRC_DIRECTORY = "https://irc.dbase.in.rs/irc/networks";

/** A server's id, the part of its chat keys after "irc:" ("Libera Chat" -> "libera-chat"):
 * its name, or its host without one, as slug() in irc.rs makes it. */
export function ircId(name: string, host: string): string {
  const s = (name.trim() || host.trim()).toLowerCase();
  return s.replace(/[^a-z0-9]/g, "-").replace(/^-+|-+$/g, "");
}

/** A server as the settings have it (`irc_servers`). */
export type IrcServerConfig = Record<string, unknown> & { name?: string; host?: string; channels?: string[] };

const idOf = (s: IrcServerConfig) => ircId(String(s.name ?? ""), String(s.host ?? ""));

/** A channel name to compare: case doesn't count, and IRC takes {}|^ for the small []\\~.
 * An entry in the settings may have the channel's key behind it ("#chan key"). */
const fold = (channel: string) => channel.trim().split(/\s+/)[0].toLowerCase()
  .replace(/[[\]\\~]/g, (c) => ({ "[": "{", "]": "}", "\\": "|", "~": "^" })[c]!);

/** The servers with `channel` of server `id` joined at every start, or not any more. The same
 * list when nothing changes. */
export function keepChannel(servers: IrcServerConfig[], id: string, channel: string, keep: boolean): IrcServerConfig[] {
  const srv = servers.find((s) => idOf(s) === id);
  const now = srv?.channels ?? [];
  if (!srv || now.some((c) => fold(c) === fold(channel)) === keep) return servers;
  const channels = keep ? [...now, channel] : now.filter((c) => fold(c) !== fold(channel));
  return servers.map((s) => (s === srv ? { ...s, channels } : s));
}

/** Which of `chats` are channels that `before` had and `after` hasn't, on a server that stays. */
export function removedChannels<T extends { key: string; title: string }>(before: IrcServerConfig[], after: IrcServerConfig[], chats: T[]): T[] {
  return chats.filter((c) => {
    const id = /^irc:([^/]+)\//.exec(c.key)?.[1];
    const has = (list: IrcServerConfig[]) => list.some((s) => idOf(s) === id && (s.channels ?? []).some((x) => fold(x) === fold(c.title)));
    return has(before) && after.some((s) => idOf(s) === id) && !has(after);
  });
}

export interface IrcNetwork { name: string; host: string; port: number; tls: boolean; users: number }

const n = (name: string, host: string, port: number, tls: boolean, users: number): IrcNetwork => ({ name, host, port, tls, users });

export const IRC_NETWORKS: IrcNetwork[] = [
  n("Libera", "irc.libera.chat", 6697, true, 31335),
  n("HybridIRC", "irc.hybridirc.com", 6697, true, 18297),
  n("Undernet", "irc.undernet.org", 6667, false, 17183),
  n("IRCNet", "hostsailor.ircnet.nl", 6667, false, 15610),
  n("UnderChat", "irc.underchat.org", 6667, false, 10763),
  n("FreeUniBG", "irc.UniBG.net", 6697, true, 10486),
  n("Rizon", "irc.rizon.net", 6697, true, 9524),
  n("EFnet", "irc.efnet.org", 6667, false, 8712),
  n("Hackint", "irc.hackint.org", 6697, true, 8220),
  n("EfesNet", "irc.efes.net", 6697, true, 8199),
  n("Chatzona", "irc.chatzona.org", 6667, false, 7457),
  n("P2P-NET", "irc.p2p-network.net", 6697, true, 7240),
  n("DALnet", "sakura.jp.as.dal.net", 6697, true, 6445),
  n("QuakeNet", "irc.quakenet.org", 6667, false, 5480),
  n("freenode", "irc.freenode.net", 6697, true, 4909),
  n("pinoyIRC", "irc.pinoyirc.com", 6697, true, 1735),
  n("Orixon", "irc.orixon.org", 6697, true, 790),
  n("System Halt", "pickle.systemhalt.wtf", 6697, true, 744),
  n("IRCNow", "irc.ircnow.org", 6697, true, 666),
  n("UnifiedChat", "irc.UnifiedChat.net", 6697, true, 657),
  n("EYErc", "irc.eyerc.net", 6697, true, 489),
  n("IRC4Fun", "irc.irc4fun.net", 6697, true, 450),
  n("Allnightcafe", "irc.allnightcafe.com", 6667, false, 409),
  n("SorceryNet", "irc.sorcery.net", 6697, true, 388),
  n("BrasIRC", "irc.brasirc.com.br", 6697, true, 322),
  n("ZEnet", "irc.zenet.org", 6697, true, 276),
  n("Newnet", "sao-paulo.newnet.net", 6697, true, 197),
  n("MansionNET", "irc.inthemansion.com", 6697, true, 136),
  n("RetroNode", "irc.retronode.org", 6697, true, 123),
  n("DBase", "irc.dbase.in.rs", 6697, true, 80),
  n("nehon", "irc.nehon.fr", 6697, true, 76),
  n("zeolia", "irc.zeolia.chat", 6697, true, 73),
  n("JustaChat", "irc.justachat.com", 6667, false, 51),
  n("ChatNPlay", "irc.chatnplay.org", 6697, true, 38),
  n("Slackjeff", "irc.slackjeff.com.br", 6697, true, 31),
  n("MidiAndMore.Net", "irc.midiandmore.net", 6697, true, 31),
  n("CosmicIRC", "irc.cosmicirc.com", 6697, true, 31),
  n("FXNet", "core.fxnet.org", 6697, true, 26),
  n("Morse Asia", "irc.morse.asia", 6667, false, 26),
  n("AdultIRC", "adultirc.ca", 6667, false, 21),
  n("WonderNet", "irc.wondernet.nu", 7000, true, 19),
  n("Mavra.Net", "irc.mavra.net", 6667, false, 2),
];
