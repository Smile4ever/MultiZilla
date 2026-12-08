// Lines in MultiZilla's own tab from IRC and Matrix ("IRC: Libera: #rust ##rust Forwarding to
// another channel"): which network and server they come from, and the channels in them, so
// the interface can make those clickable.

export interface InfoPart { text: string; channel?: string }
export interface InfoLine { net: string | null; server: string | null; parts: InfoPart[] }

/** IRC channels (#rust, ##rust, &local); Matrix rooms (#room:server, !id:server). */
const CHANNEL: Record<string, RegExp> = {
  irc: /(^|[\s(])([#&][^\s,:()]+)/g,
  matrix: /(^|[\s(])([#!][^\s,:()]+:[^\s,()]+)/g,
};

/** `names`: network id -> its name as the line starts with ("irc" -> "IRC"). */
export function infoLine(text: string, names: Record<string, string>): InfoLine {
  const prefix = /^([^:]+): (?:([^:#!]+): )?/.exec(text);
  const net = prefix ? (Object.entries(names).find(([id, name]) => name === prefix[1] && CHANNEL[id])?.[0] ?? null) : null;
  if (!net) return { net: null, server: null, parts: [{ text }] };
  const server = net === "irc" ? (prefix![2] ?? null) : null;
  const parts: InfoPart[] = [];
  let at = 0;
  for (const m of text.matchAll(CHANNEL[net])) {
    const start = m.index! + m[1].length;
    if (start < prefix![0].length) continue;
    if (start > at) parts.push({ text: text.slice(at, start) });
    parts.push({ text: m[2], channel: m[2] });
    at = start + m[2].length;
  }
  if (at < text.length) parts.push({ text: text.slice(at) });
  return { net, server, parts };
}
