"""Discord text → the HTML of the message window, without the discord library (testable).

Discord writes messages in its own markdown: **bold**, *italic*, __underline__,
~~strike~~, ||spoiler||, `code`, ```blocks```, > quotes, [text](url), and mentions
such as <@123>, <#456>, <@&789>, <:name:id> and <t:1700000000:R>.
"""
import datetime as dt
import html
import re

from .model import URL_RE
from .i18n import _

_TOKEN = re.compile(
    r"<@!?(\d+)>|<#(\d+)>|<@&(\d+)>|<a?:(\w+):(\d+)>|<t:(-?\d+)(?::([tTdDfFR]))?>|"
    r"\[([^\]\n]+)\]\(<?(https?://[^\s)>]+)>?\)")

_STYLES = [                                   # (regex on escaped text, replacement), in this order
    (re.compile(r"\*\*(.+?)\*\*", re.S), r"<b>\1</b>"),
    (re.compile(r"__(.+?)__", re.S), r"<u>\1</u>"),
    (re.compile(r"(?<![\w*])\*(?!\s)(.+?)(?<!\s)\*(?![\w*])", re.S), r"<i>\1</i>"),
    (re.compile(r"(?<![\w_])_(?!\s)(.+?)(?<!\s)_(?![\w_])", re.S), r"<i>\1</i>"),
    (re.compile(r"~~(.+?)~~", re.S), r"<s>\1</s>"),
    (re.compile(r"\|\|(.+?)\|\|", re.S),
     r'<span style="background-color:#555;color:#555" title="spoiler">\1</span>'),
]


def stamp(seconds, style="f"):
    """<t:…> as Discord shows it, in local time."""
    try:
        d = dt.datetime.fromtimestamp(int(seconds)).astimezone()
    except (OverflowError, OSError, ValueError):
        return str(seconds)
    if style == "R":
        diff = d - dt.datetime.now().astimezone()
        mins = int(abs(diff.total_seconds()) // 60)
        if mins < 60:
            n = _("{n} min").format(n=max(mins, 1))
        elif mins < 48 * 60:
            n = _("{n} h").format(n=mins // 60)
        else:
            n = _("{n} days").format(n=mins // 1440)
        return (_("in {time}") if diff.total_seconds() > 0 else _("{time} ago")).format(time=n)
    fmt = {"t": "%H:%M", "T": "%H:%M:%S", "d": "%d/%m/%Y", "D": "%d/%m/%Y"}.get(style, "%d/%m/%Y %H:%M")
    return d.strftime(fmt)


def plain(text, users=None, channels=None, roles=None):
    """Text without markup but with names instead of ids (snippets, editing, searching)."""
    users, channels, roles = users or {}, channels or {}, roles or {}

    def sub(m):
        if m.group(1):
            return "@" + users.get(int(m.group(1)), _("unknown"))
        if m.group(2):
            return "#" + channels.get(int(m.group(2)), _("channel"))
        if m.group(3):
            return "@" + roles.get(int(m.group(3)), _("role"))
        if m.group(4):
            return f":{m.group(4)}:"
        if m.group(6):
            return stamp(m.group(6), m.group(7) or "f")
        return f"{m.group(8)} ({m.group(9)})"
    return _TOKEN.sub(sub, text or "")


_HOLD = re.compile("\ue000" r"(\d+)" "\ue001")
_URL = re.compile(r"(https?://[^\s<" "\ue000" r"]+)")


def _inline(text, users, channels, roles):
    """One piece of text outside code: mentions and links become placeholders first, so
    that the styles (**…**, _…_) can span them but never break up a link."""
    held = []

    def hold(snippet):
        held.append(snippet)
        return f"\ue000{len(held) - 1}\ue001"

    def token(m):
        if m.group(1):
            return hold(f"<b>@{html.escape(users.get(int(m.group(1)), _('unknown')))}</b>")
        if m.group(2):
            return hold(f"<b>#{html.escape(channels.get(int(m.group(2)), _('channel')))}</b>")
        if m.group(3):
            return hold(f"<b>@{html.escape(roles.get(int(m.group(3)), _('role')))}</b>")
        if m.group(4):
            return hold(f":{html.escape(m.group(4))}:")
        if m.group(6):
            return hold(html.escape(stamp(m.group(6), m.group(7) or "f")))
        url = html.escape(m.group(9), quote=True)
        return hold(f'<a href="{url}">{html.escape(m.group(8))}</a>')

    def url(m):
        u = html.escape(m.group(1), quote=True)
        return hold(f'<a href="{u}">{u}</a>')

    s = _URL.sub(url, _TOKEN.sub(token, text.replace("\ue000", "").replace("\ue001", "")))
    s = html.escape(s)
    for rx, rep in _STYLES:
        s = rx.sub(rep, s)
    return _HOLD.sub(lambda m: held[int(m.group(1))], s)


def to_html(text, users=None, channels=None, roles=None):
    """Discord markdown → HTML for the message window."""
    users, channels, roles = users or {}, channels or {}, roles or {}
    out = []
    parts = re.split(r"(```(?:[\w+-]*\n)?.*?```|`[^`\n]+`)", text or "", flags=re.S)
    for i, part in enumerate(parts):
        if i % 2:                                     # code: exactly as written
            if part.startswith("```"):
                body = re.sub(r"^```(?:[\w+-]*\n)?", "", part)[:-3].strip("\n")
                out.append(f"<pre>{html.escape(body)}</pre>")
            else:
                out.append(f"<code>{html.escape(part[1:-1])}</code>")
            continue
        lines = []
        for line in part.split("\n"):
            quote = re.match(r"^>>?>? ", line)
            if quote:
                line = line[quote.end():]
            head = re.match(r"^(#{1,3}) (.+)$", line)
            body = _inline(head.group(2) if head else line, users, channels, roles)
            if head:
                body = f"<b>{body}</b>"
            if quote:
                body = f'<font color="#888">▍</font>{body}'
            lines.append(body)
        out.append("<br>".join(lines))
    return "".join(out)


def links(text):
    return URL_RE.findall(text or "")


def waveform(data, n=64):
    """Discord's waveform (bytes 0..255) → n values 0..31, as Telegram's voice messages."""
    if not data:
        return None
    vals = list(data)
    out = []
    for k in range(n):
        chunk = vals[k * len(vals) // n:(k + 1) * len(vals) // n] or [vals[min(k * len(vals) // n, len(vals) - 1)]]
        out.append(max(chunk))
    peak = max(out) or 1
    return [v * 31 // peak for v in out]
