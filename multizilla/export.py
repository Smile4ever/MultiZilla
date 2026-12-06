"""Save a conversation as a text file, in the style of a ChatZilla log:

--- Monday 6 December 2026 ---
[14:03] <Anna> text
[14:04] * Anna left the group
"""
import datetime as dt
import re

from .config import APP
from .render import long_date
from .i18n import _, ngettext


def row_of(m):
    """Msg (as the interface knows it) → (date, kind, sender, text, media, forwarded from)."""
    md = m.media.label if m.media else ""
    return m.date, m.kind, m.nick or "", m.plain or "", md, m.fwd or ""


def _day(d):
    return long_date(d)


def format_log(title, rows):
    """rows: [(date, kind, sender, text, media, forwarded from)], oldest first."""
    now = dt.datetime.now().astimezone()
    count = sum(1 for r in rows if r[1] not in ("info", "error"))
    out = [_("Conversation: {name}").format(name=title),
           ngettext("Saved with {app} on {date} at {time} · {n} message",
                    "Saved with {app} on {date} at {time} · {n} messages", count).format(
               app=APP, date=f"{now:%d-%m-%Y}", time=f"{now:%H:%M}", n=count),
           ""]
    last_day = None
    for date, kind, nick, text, media, fwd in rows:
        if kind in ("info", "error"):            # messages from MultiZilla itself don't belong in the conversation
            continue
        if date.date() != last_day:
            if last_day is not None:
                out.append("")
            out.append(f"--- {_day(date.date())} ---")
            last_day = date.date()
        stamp = f"[{date:%H:%M}]"
        parts = []
        if fwd:
            parts.append("(" + _("forwarded from {name}").format(name=fwd) + ")")
        if media:
            parts.append(f"[{media}]")
        if text:
            parts.append(text)
        body = " ".join(parts)
        if kind in ("service", "join", "part", "action"):
            line = f"{stamp} * {body}" if kind == "service" else f"{stamp} * {nick} {body}"
        else:
            line = f"{stamp} <{nick}> {body}"
        # indent continuation lines to below the text
        first, *rest = line.split("\n")
        out.append(first)
        pad = " " * (len(stamp) + 1)
        out.extend(pad + r for r in rest)
    return "\r\n".join(out) + "\r\n"


def safe_filename(title):
    name = re.sub(r'[<>:"/\\|?*\x00-\x1f]', "_", title).strip(" .") or _("conversation")
    return f"{name[:80]} {dt.date.today():%Y-%m-%d}.txt"
