// Timestamps as in the Python version (Preferences › Appearance › Timestamp): date and time, time, or seconds.
const pad = (n: number) => String(n).padStart(2, "0");

export function stamp(unix: number, format: string): string {
  const d = new Date(unix * 1000);
  const now = new Date();
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  if (format === "uur") return hm;
  if (format === "seconden") return `${hm}:${pad(d.getSeconds())}`;
  if (d.getFullYear() !== now.getFullYear())
    return `${pad(d.getDate())}/${pad(d.getMonth() + 1)}/${String(d.getFullYear()).slice(2)} ${hm}`;
  return `${pad(d.getDate())}/${pad(d.getMonth() + 1)} ${hm}`;
}

/** The colour of a name: your own, or one of nine by sender (as render.nick_color). */
export function nickColour(senderId: string | null, name: string, out: boolean): string {
  if (out) return "var(--nick-self)";
  const key = senderId ?? name;
  let sum = 0;
  for (const c of key) sum += c.charCodeAt(0);
  return `var(--p${sum % 9})`;
}

export function size(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}
