// irc:// and ircs:// links (draft-butcher-irc-url and what browsers and web pages use):
//   irc://irc.libera.chat/#rust · irc://irc.libera.chat/rust · ircs://irc.libera.chat:6697/%23rust
//   irc://irc.libera.chat/#secret?key=hunter2 · irc://irc.libera.chat/#secret,needkey
//   irc://irc.libera.chat/nick,isnick
// MultiZilla opens them from the command line (src-tauri/src/links.rs).

export interface IrcLink {
  host: string;
  /** the port in the link, or the usual one: 6697 with TLS, 6667 without */
  port: number;
  tls: boolean;
  /** a channel ("#rust") or a nick; empty: only the server */
  target: string;
  isNick: boolean;
  key: string;
}

export function parseIrcLink(url: string): IrcLink | null {
  const m = /^(ircs?):\/\/([^/?#:]+|\[[^\]]+\])(?::(\d+))?(?:\/([^?]*))?(?:\?(.*))?$/i.exec(url.trim());
  if (!m) return null;
  const scheme = m[1].toLowerCase();
  const host = m[2].toLowerCase();
  const given = m[3] ? Number(m[3]) : 0;
  // ircs is TLS; irc:// on a TLS port too (most networks only take TLS on 6697 these days)
  const tls = scheme === "ircs" || given === 6697 || given === 6679 || (!given && scheme === "irc");
  const port = given || (tls ? 6697 : 6667);
  let path = "";
  try {
    path = decodeURIComponent(m[4] ?? "");
  } catch {
    path = m[4] ?? "";
  }
  const [name, ...flags] = path.split(",");
  const isNick = flags.some((f) => f.toLowerCase() === "isnick");
  const params = new URLSearchParams(m[5] ?? "");
  const key = params.get("key") ?? "";
  let target = name.trim();
  if (target && !isNick && !/^[#&!+]/.test(target)) target = `#${target}`;
  return { host, port, tls, target, isNick, key };
}

/** Whether a server's host field ("a.example.org, b.example.org") has this host. */
export function hostMatches(field: string, host: string): boolean {
  return field.split(/[,\s]+/).some((h) => h.trim().toLowerCase() === host.toLowerCase());
}
