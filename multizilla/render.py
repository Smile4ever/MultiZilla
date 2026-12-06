"""HTML for the message window and its header (a web page, see webout.py), in ChatZilla style."""
import datetime as dt
import html
import os
import re
import urllib.request

from .i18n import _, N_, ngettext, fmt_int
from .model import plain_to_html
from .mediautil import (EMOJI_RE, display_image, duration_str, emojify, media_size, play_icon,
                        size_str, spacer_png, waveform_png)

SCHEMES = {
    "Standaard": dict(
        bg="#ffffff", fg="#000000", nickcol="#eef1f5", sep="#c5cad2",
        nick_self="#a33c00", info="#4a5a7a", join="#2f7a2f", part="#8a3a3a",
        action="#7a2a8a", time="#8a8a8a", quote="#666666", hilite="#fff1a8",
        link="#0645ad", error="#c00000", wave="#3a6ad0", wave_play="#c05000",
        header_bg="#dde2ea", header_lab="#2a3340", header_val="#f7f9fb",
        tabbar="#c9ced6", tab="#e4e7ec", tab_sel="#ffffff", tab_fg="#222222",
        activity="#b00000", attention="#f3c54a", panel="#d9dde3", strip="#eef1f5",
        list_bg="#ffffff", list_fg="#000000", list_off="#9a9a9a",
        input_bg="#ffffff", input_fg="#000000", dark=False,
        palette=["#b03a2e", "#1f618d", "#117a65", "#7d3c98", "#a04000",
                 "#2e4053", "#196f3d", "#943126", "#1a5276"],
    ),
    "Donker": dict(
        bg="#121314", fg="#d4d4d4", nickcol="#1c1e22", sep="#34373d",
        nick_self="#ffa060", info="#8ea4c8", join="#7fc07f", part="#d08080",
        action="#d59be6", time="#707070", quote="#9a9a9a", hilite="#4a3d10",
        link="#8ab4ff", error="#ff6b6b", wave="#7fa8ff", wave_play="#ffa060",
        header_bg="#24272c", header_lab="#c0c6d0", header_val="#1a1c20",
        tabbar="#1a1c1f", tab="#2a2d33", tab_sel="#3d424b", tab_fg="#e0e0e0",
        activity="#ff7070", attention="#8a6a10", panel="#202226", strip="#24272c",
        list_bg="#17191c", list_fg="#d4d4d4", list_off="#666a70",
        input_bg="#1a1c1f", input_fg="#e0e0e0", dark=True,
        palette=["#ff8a80", "#82b1ff", "#69f0ae", "#ea80fc", "#ffd180",
                 "#80d8ff", "#b9f6ca", "#ff9e80", "#a7c0ff"],
    ),
    "Licht": dict(                  # neutral white with light grey borders (no beige tint)
        bg="#ffffff", fg="#202020", nickcol="#ffffff", sep="#e4e4e4",
        nick_self="#555555", info="#6e6e6e", join="#5a8a5a", part="#9a6a6a",
        action="#7a5a8a", time="#a0a0a0", quote="#7a7a7a", hilite="#fff6cc",
        link="#305090", error="#b03030", wave="#6a7a9a", wave_play="#a05020",
        header_bg="#f5f5f5", header_lab="#505050", header_val="#ffffff",
        tabbar="#ebebeb", tab="#f6f6f6", tab_sel="#ffffff", tab_fg="#303030",
        activity="#a04020", attention="#f0d070", panel="#f5f5f5", strip="#f6f6f6",
        list_bg="#ffffff", list_fg="#202020", list_off="#a0a0a0",
        input_bg="#ffffff", input_fg="#202020", dark=False,
        palette=["#7a4a3a", "#3a5a7a", "#3a6a5a", "#6a4a7a", "#7a5a2a",
                 "#4a4a5a", "#4a6a3a", "#7a3a4a", "#3a4a7a"],
    ),
}

# Names of the colour schemes: the keys are stored like this in config.json, the label is translatable
SCHEME_LABELS = {"Standaard": N_("Default"), "Donker": N_("Dark"), "Licht": N_("Light")}


def scheme_label(key):
    return _(SCHEME_LABELS.get(key, key))


TYPE_LABEL = {"network": N_("account"), "group": N_("group"), "supergroup": N_("supergroup"),
              "private": N_("private"), "channel": N_("channel"), "media": N_("media"), "shared": N_("shared")}
MEDIA_ICON = {"photo": "▣", "voice": "♫", "audio": "♫", "file": "▤", "poll": "☰",
              "location": "⌖", "sticker": "☺", "video": "▶", "videonote": "▶", "gif": "▶",
              "contact": "☎", "webpage": "↗", "dice": "⚄", "other": "•"}
WEEKDAYS = [N_("Monday"), N_("Tuesday"), N_("Wednesday"), N_("Thursday"), N_("Friday"), N_("Saturday"),
            N_("Sunday")]
MONTHS = [N_("January"), N_("February"), N_("March"), N_("April"), N_("May"), N_("June"), N_("July"),
          N_("August"), N_("September"), N_("October"), N_("November"), N_("December")]


def long_date(d):
    """Full date in the chosen language: "Monday 6 December 2026", "maandag 6 december 2026"."""
    return _("{weekday} {day} {month} {year}").format(
        weekday=_(WEEKDAYS[d.weekday()]), day=d.day, month=_(MONTHS[d.month - 1]), year=d.year)


def month_year(d):
    return _("{month} {year}").format(month=_(MONTHS[d.month - 1]), year=d.year)


def date_label(d):
    today = dt.date.today()
    if d == today:
        return _("today, {date}").format(date=long_date(d))
    if d == today - dt.timedelta(days=1):
        return _("yesterday, {date}").format(date=long_date(d))
    return long_date(d)


TIME_FORMATS = {                     # View › Timestamp
    "datum": (N_("Date and &time  [06/12 14:03]"), "%d/%m %H:%M"),
    "uur": (N_("&Time only  [14:03]"), "%H:%M"),
    "seconden": (N_("Time with &seconds  [14:03:27]"), "%H:%M:%S"),
}
time_format = "datum"


def time_stamp(d):
    """Timestamp on every line, following time_format. "datum": 02/12 14:03 (with the year if
    it is not this year); "uur" and "seconden" without a date (the day lines show it)."""
    if time_format in ("uur", "seconden"):
        return d.strftime(TIME_FORMATS[time_format][1])
    if d.year != dt.date.today().year:
        return d.strftime("%d/%m/%y %H:%M")
    return d.strftime("%d/%m %H:%M")


stalk_re = None      # keywords (frame_watch.py): such messages are highlighted
media_max_w = 0      # widest an inline image may be (message column width in pixels; 0 = no limit)
media_max_h = 0      # highest an inline image may be (part of the window height; 0 = no limit)
img_scale = 1.0      # device pixels per CSS pixel: images are made this much larger (sharp on high DPI)
COLLAPSE_GAP = 300   # collapse: same sender within 5 minutes


def same_sender(prev, m):
    """Is m from the same sender as the message above it (and shortly after)?"""
    if prev is None or prev.kind != "msg" or m.kind != "msg" or prev.deleted or m.deleted:
        return False
    if prev.out != m.out or prev.nick != m.nick or (prev.sender_id or 0) != (m.sender_id or 0):
        return False
    return 0 <= (m.date - prev.date).total_seconds() <= COLLAPSE_GAP


def file_url(path):
    return "file:" + urllib.request.pathname2url(os.path.abspath(path))


def nick_color(s, msg):
    if msg.out:
        return s["nick_self"]
    key = str(msg.sender_id or msg.nick)
    return s["palette"][sum(map(ord, key)) % len(s["palette"])]


def esc(t):
    return html.escape(t or "")


def emo(html_text, px):
    return emojify(html_text, px, file_url) if px else html_text


def only_emoji(plain):
    """True if the message consists of 1 to 3 emoji and nothing else (as in Telegram: show them large)."""
    t = "".join((plain or "").split())
    found = EMOJI_RE.findall(t)
    return 0 < len(found) <= 3 and EMOJI_RE.sub("", t).strip("\ufe0f\u200d") == ""


def poll_html(m, s, ref, px=0):
    """Poll with clickable options. Results only after your vote (or when the poll is closed),
    as in Telegram. Multiple answers: tick first, then click "vote"."""
    p = m.media.poll
    small = 'size="-1"'
    if p["quiz"]:
        tags = [_("public quiz") if p["public"] else _("anonymous quiz")]
    else:
        tags = [_("public poll") if p["public"] else _("anonymous poll")]
    if p["multiple"]:
        tags.append(_("multiple answers"))
    if p["closed"]:
        tags.append(_("closed"))
    out = [f'<b>☰ {emo(esc(p["question"]), px)}</b> '
           f'<font color="{s["time"]}" {small}>({", ".join(tags)})</font>']
    show = p["voted"] or p["closed"]
    total = p["total"] or 0
    pick = p.get("pick") or set()
    can = not p["closed"] and not p["voted"]
    opts = []
    for i, (text, votes, chosen, correct) in enumerate(p["options"]):
        on = chosen or i in pick
        mark = ("☑" if on else "☐") if p["multiple"] else ("◉" if on else "○")
        label = f'<span class="mark">{mark}</span><span class="txt">{emo(esc(text), px)}</span>'
        style = ""
        if show:
            pct = round(votes * 100 / total) if total else 0
            style = f' style="--pct:{pct}%"'
            label += (f'<span class="pct">{pct}%</span>'
                      + (f'<span class="ok">✓ {_("correct")}</span>' if correct else ""))
        cls = "opt" + (" on" if on else "") + (" res" if show else "")
        opts.append(f'<a class="{cls}" href="vote:{ref}:{i}"{style}>{label}</a>' if can
                    else f'<span class="{cls}"{style}>{label}</span>')
    out.append(f'<div class="poll">{"".join(opts)}</div>')
    foot = ngettext("{n} vote", "{n} votes", total).format(n=fmt_int(total))
    if can and p["multiple"] and pick:
        foot += f' · <a href="votesend:{ref}"><b>{_("vote")}</b></a>'
    if p["voted"] and not p["closed"] and not p["quiz"]:
        foot += f' · <a href="unvote:{ref}">{_("retract vote")}</a>'
    out.append(f'<font color="{s["time"]}" {small}>{foot}</font>')
    return out[0] + "".join(out[1:-1]) + out[-1]


def buttons_html(m, s, ref, px=0):
    """A bot's buttons below the message. URL buttons are plain links."""
    rows = []
    for r, row in enumerate(m.buttons or []):
        cells = []
        for c, (text, kind, url) in enumerate(row):
            href = esc(url) if kind == "url" and url else f"btn:{ref}:{r}:{c}"
            arrow = " ↗" if kind == "url" else ""
            cells.append(f'<a class="btn" href="{href}">{emo(esc(text), px)}{arrow}</a>')
        rows.append(f'<div class="btnrow">{"".join(cells)}</div>')
    return "".join(rows)


def render_media(m, s, chat_id, playing_key, px=0):
    md = m.media
    ref = f"{chat_id}:{m.id}"
    small = 'size="-1"'
    icon = MEDIA_ICON.get(md.kind, "•")

    if md.kind in VISUAL and md.thumb and md.w and md.h and os.path.exists(md.thumb):
        img = media_img(md, px, alt=esc(md.label))
        target = "img" if md.kind in ("photo", "sticker") else "open"
        extra = ""
        if md.kind in ("video", "gif", "videonote"):
            extra = f'<br><font color="{s["time"]}" {small}>{esc(md.label)}</font>'
        return f'<a href="{target}:{ref}">{img}</a>{extra}'

    if md.kind in ("voice", "audio"):
        playing = playing_key == ref
        colour = s["wave_play"] if playing else s["wave"]
        k = (px or 16) / 16 * img_scale              # drawn at device pixels, shown at CSS pixels
        path, w, h = waveform_png(md.waveform, colour, ref, bar_w=max(2, round(3 * k)),
                                  gap=max(1, round(2 * k)), height=round(24 * k))
        bpath, bs = play_icon(colour, playing, size=round(26 * k))
        w, h, bs = round(w / img_scale), round(h / img_scale), round(bs / img_scale)
        dur = duration_str(md.duration) if md.duration else ""
        title = "" if md.kind == "voice" else f'<b>{esc(md.label)}</b><br>'
        return (f'{title}<a href="play:{ref}"><img src="{file_url(bpath)}" width="{bs}" height="{bs}" '
                f'align="absmiddle"></a>&nbsp;'
                f'<a href="play:{ref}"><img src="{file_url(path)}" width="{w}" height="{h}" align="absmiddle"></a>'
                f'&nbsp;<font color="{s["time"]}" {small}>{dur}'
                f'{" · " + size_str(md.size) if md.kind == "audio" and md.size else ""}</font>')

    if md.kind == "location" and md.url:
        return f'<a href="{md.url}">[{icon} {esc(md.label)}]</a>'

    if md.kind == "webpage":
        body = f'<font color="{s["quote"]}" {small}>│ {esc(md.label)}</font>'
        return f'<a href="{esc(md.url)}">{body}</a>' if md.url else body

    if md.kind == "poll" and md.poll:
        return poll_html(m, s, ref, px)

    if md.kind in ("poll", "contact", "dice", "other"):
        return f'<font color="{s["quote"]}">[{icon} {emo(esc(md.label), px)}]</font>'

    if md.kind in VISUAL and md.w and md.h and md.kind != "sticker":
        # still loading, but the size is known: reserve the space (nothing jumps later)
        limit = media_max_w or None
        w, h = media_size(md.kind, md.w, md.h, scale_of(px), limit, None, 1.0, media_max_h or None)
        return (f'<span class="ph" style="width:{w}px;height:{h}px">'
                f'<span>{icon} {_("loading…")}</span></span>')

    loading = " · " + _("loading…") if md.loading else ""
    size = f" · {size_str(md.size)}" if md.size else ""
    done = f' <font color="{s["join"]}">✓</font>' if md.path and os.path.exists(md.path) else ""
    return f'<a href="open:{ref}">[{icon} {esc(md.label)}{size}{loading}]</a>{done}'


VISUAL = ("photo", "video", "gif", "videonote", "sticker")


def group_albums(msgs):
    """[(main message, [album members] or None)]. Consecutive messages with the same
    grouped_id form one album; reactions/replies belong to the main message."""
    out, i = [], 0
    while i < len(msgs):
        m = msgs[i]
        if m.kind == "msg" and m.grouped_id:
            j = i
            while j + 1 < len(msgs) and msgs[j + 1].grouped_id == m.grouped_id and msgs[j + 1].kind == "msg":
                j += 1
            if j > i:
                members = msgs[i:j + 1]
                main = (next((x for x in members if x.reactions), None)
                        or next((x for x in members if x.html), None) or members[0])
                out.append((main, members))
                i = j + 1
                continue
        out.append((m, None))
        i += 1
    return out


def scale_of(px):
    """Factor for media sizes: 1.0 at the default text size (10 pt → 18 px emoji) and
    100 % DPI; larger text or a high-DPI screen gives larger images."""
    return (px or 18) / 18


def media_img(md, px, box=None, max_w=None, alt="", size=None):
    """<img> for a photo/video/sticker thumbnail at its display size: pre-scaled to the
    exact pixels (sharp), with play button and duration for videos. size: fixed (w, h)."""
    if size:
        w, h = size
    else:
        k = scale_of(px)
        limit = min(x for x in (max_w, media_max_w) if x) if (max_w or media_max_w) else None
        upscale = 1.0 if md.kind in ("photo", "sticker") else 2.0     # video thumbnails are small
        w, h = media_size(md.kind, md.w, md.h, k, limit, box, upscale, media_max_h or None)
    vid = md.kind in ("video", "gif", "videonote")
    label = (duration_str(md.duration) if md.duration else ("GIF" if md.kind == "gif" else None)) if vid else None
    dw, dh = round(w * img_scale), round(h * img_scale)
    if img_scale > 1 and (dw > md.w or dh > md.h) and md.kind in ("photo", "sticker"):
        dw, dh = md.w, md.h                     # not larger than the original: the browser scales
    src = display_image(md.thumb, dw, dh, play=vid, label=label if w >= 120 else None,
                        round_=md.kind == "videonote")
    cls = "media round" if md.kind == "videonote" else ("media sticker" if md.kind == "sticker" else "media")
    return f'<img class="{cls}" src="{file_url(src)}" width="{w}" height="{h}" alt="{alt}">'


def tile(x, s, chat_id, box=200, px=0, max_w=None, size=None):
    """One thumbnail in a gallery/grid (clickable). box: size at scale 1 (see scale_of)."""
    md = x.media
    ref = f"{chat_id}:{x.id}"
    target = "img" if md.kind in ("photo", "sticker") else "open"
    if md.thumb and os.path.exists(md.thumb) and md.w and md.h:
        return f'<a href="{target}:{ref}">{media_img(md, px, (box, box), max_w, size=size)}</a>'
    return f'<a href="{target}:{ref}">[{MEDIA_ICON.get(md.kind, "•")} {_("loading…")}]</a>'


def album_html(members, s, chat_id, playing_key, px):
    if all(x.media and x.media.kind in VISUAL for x in members):
        n, k = len(members), scale_of(px)
        per_row = 2 if n == 4 else min(n, 3)
        rows = [members[i:i + per_row] for i in range(0, n, per_row)]
        return "<br>".join(album_row(row, s, chat_id, px, k, n) for row in rows)
    return "<br>".join(render_media(x, s, chat_id, playing_key, px) for x in members if x.media)


def album_row(row, s, chat_id, px, k, n):
    """A row of an album as a justified gallery: every tile equally high, together as wide
    as the message column allows (Telegram's mosaic, simplified)."""
    gap = max(2, round(4 * k))
    aspects = [x.media.w / x.media.h if x.media.w and x.media.h else 1.0 for x in row]
    avail = (media_max_w or round(620 * k)) - gap * len(row)
    h = min(avail / sum(aspects), (320 if n <= 2 else 240) * k)
    if media_max_h:
        h = min(h, media_max_h)
    sizes = [(max(1, round(h * a)), max(1, round(h))) for a in aspects]
    sp = f'<img src="{file_url(spacer_png())}" width="{gap}" height="1">'
    return sp.join(tile(x, s, chat_id, px=px, size=sz) for x, sz in zip(row, sizes))


def mix(a, b, t):
    """Colour between a and b (#rrggbb), t = 0 → a, 1 → b."""
    ca, cb = (tuple(int(c[i:i + 2], 16) for i in (1, 3, 5)) for c in (a, b))
    return "#" + "".join(f"{round(x + (y - x) * t):02x}" for x, y in zip(ca, cb))


def reactions_html(reactions, s, px, ref=None):
    """Reactions as chips below the message, as in Telegram: emoji and name (or count);
    your own reaction in the accent colour. With ref, a click toggles your reaction."""
    small = 'size="-1"'
    cells = []
    for r in reactions:
        e, n, mine = r[:3]
        names = r[3] if len(r) > 3 else []
        who = ", ".join(esc(x) for x in names)
        if names and n > len(names):
            who += f" +{n - len(names)}"
        cls = "chip mine" if mine else "chip"
        tip = esc(_("Remove my reaction") if mine else _("React with {emoji}").format(emoji=e))
        inner = f'{emo(esc(e), px)}<font {small}>{who or n}</font>'
        cells.append(f'<a class="{cls}" href="rx:{ref}:{esc(e)}" title="{tip}">{inner}</a>' if ref
                     else f'<span class="{cls}">{inner}</span>')
    return f'<div class="chips">{"".join(cells)}</div>'


def render_view(view, s, show_time, playing_key=None, px=0, collapse=False):
    """collapse: show the name only once for consecutive messages from the same sender."""
    small = 'size="-1"'
    rows = []
    shown = view.msgs[-view.render_limit:] if view.render_limit else view.msgs
    hidden = len(view.msgs) - len(shown)
    if view.chat and view.loaded:
        if hidden > 0:
            rows.append(f'<tr><td colspan="4" align="center"><font {small}>'
                        f'<a href="older:{view.id}">⤒ {ngettext("show {n} older message", "show {n} older messages", hidden).format(n=hidden)}</a>'
                        f'</font></td></tr>')
        elif view.loading_older:
            rows.append(f'<tr><td colspan="4" align="center"><font color="{s["info"]}" {small}>'
                        f'{_("loading older messages…")}</font></td></tr>')
        elif view.has_older:
            rows.append(f'<tr><td colspan="4" align="center"><font {small}>'
                        f'<a href="older:{view.id}">⤒ {_("load older messages")}</a></font></td></tr>')

    last_day = prev = None
    for m, album in group_albums(shown):
        day = m.date.date()
        if day != last_day and m.kind not in ("info", "error"):
            rows.append(f'<tr class="day"><td colspan="4"><span>{date_label(day)}</span></td></tr>')
            last_day = day
            prev = None
        if view.new_from and any(x.id == view.new_from for x in (album or [m])):
            prev = None
            # this is where you left off: everything below was unread when you opened the chat
            rows.append(f'<tr class="day new"><td colspan="4"><a name="new"></a>'
                        f'<span>{_("new messages")}</span></td></tr>')

        ref = f"{view.id}:{m.id}"
        stamp = time_stamp(m.date) if show_time else "·"
        if m.kind in ("info", "error"):
            tcell = (f'<td class="time" valign="top" nowrap><font color="{s["time"]}" {small}>[{stamp}]</font></td>'
                     if show_time else '<td class="time" width="1"></td>')
        else:
            anchors = "".join(f'<a name="m{x.id}"></a>' for x in (album or [m]))
            tcell = (f'<td class="time" valign="top" nowrap>{anchors}<a href="m:{ref}">'
                     f'<font color="{s["time"]}" {small}>{"[" + stamp + "]" if show_time else stamp}</font></a></td>')
        stalked = stalk_re is not None and m.kind == "msg" and not m.out and stalk_re.search(m.plain or "")
        rowbg = s["hilite"] if m.mentioned or stalked or (view.flash_id and m.id == view.flash_id) else None

        if m.kind in ("info", "error"):
            col = s["error"] if m.kind == "error" else s["info"]
            nick = f'<font color="{col}">===</font>'
            body = f'<font color="{col}">{emo(m.html, px)}</font>'
        elif m.kind in ("join", "part"):
            col = s[m.kind]
            arrow = "--&gt;|" if m.kind == "join" else "|&lt;--"
            nick = f'<font color="{col}">{arrow}</font>'
            body = f'<font color="{col}"><b>{emo(esc(m.nick), px)}</b> {emo(m.html, px)}</font>'
        elif m.kind == "service":
            nick = f'<font color="{s["info"]}">-!-</font>'
            body = f'<font color="{s["info"]}"><b>{emo(esc(m.nick), px)}</b> {emo(m.html, px)}</font>'
        elif m.kind == "action":
            nick = f'<font color="{s["action"]}">*</font>'
            body = f'<font color="{s["action"]}"><i>{esc(m.nick)} {emo(m.html, px)}</i></font>'
        else:
            nick = f'<font color="{s["time"] if m.deleted else nick_color(s, m)}"><b>{emo(esc(m.nick), px)}</b></font>'
            if collapse and same_sender(prev, m):
                nick = ""                            # same sender as above: don't repeat the name
            parts = []
            if m.fwd:
                parts.append(f'<font color="{s["quote"]}" {small}>↪ ' + _("forwarded from {name}").format(name=f"<b>{esc(m.fwd)}</b>")
                             + "</font><br>")
            if m.reply and not (view.thread and m.reply[2] == view.thread[0]):
                # quote block (not in a thread if it replies to the start message): coloured bar + name + snippet; a click jumps to the original
                rname, rtext, rid = m.reply
                bar = s["palette"][sum(map(ord, rname or "")) % len(s["palette"])]
                href = f"goto:{view.id}:{rid}"
                parts.append(
                    f'<a class="quote" href="{href}" style="border-color:{bar}">'
                    f'<b style="color:{bar}">{esc(rname)}</b>'
                    f'<span style="color:{s["quote"]}">{emo(esc(rtext), px)}</span></a>')
            text = "<br>".join(x.html for x in album if x.html) if album else m.html
            if album:
                parts.append(album_html(album, s, view.id, playing_key, px))
                if text:
                    parts.append("<br>")
            elif m.media:
                parts.append(render_media(m, s, view.id, playing_key, px))
                if text:
                    parts.append("<br>")
            if text:
                big = px and not m.media and only_emoji(m.plain)
                parts.append(emo(text, px * 2 if big else px))
            meta = []
            if m.deleted:
                meta.append(_("deleted"))
            if m.pinned:
                meta.append(_("pinned"))
            if m.edited:
                meta.append(_("edited"))
            if m.views:
                meta.append(ngettext("{n} view", "{n} views", m.views).format(n=fmt_int(m.views)))
            if m.out and m.status:
                meta.append({"pending": "⏳", "sent": "✓", "read": "✓✓", "failed": "⚠ " + _("not sent")}[m.status])
            if meta:
                parts.append(f'<font class="meta" color="{s["time"]}" {small}>{" · ".join(meta)}</font>')
            if m.reactions:
                parts.append(reactions_html(m.reactions, s, px, None if m.deleted else ref))
            if m.comments is not None:
                n = m.comments
                label = "💬 " + (ngettext("{n} comment – view", "{n} comments – view", n).format(n=n) if n else _("0 comments – comment"))
                parts.append(f'<br><font {small}><a href="comments:{ref}">{emo(esc(label), px)}</a></font>')
            if m.buttons and not m.deleted:
                parts.append(buttons_html(m, s, ref, px))
            body = "".join(parts)
            if m.deleted:                            # light grey, links too (colour inside the link)
                grey = f'<font color="{s["time"]}">'
                body = grey + re.sub(r"(<a [^>]*>)", lambda mo: mo.group(1) + grey, body).replace("</a>", "</font></a>") + "</font>"

        prev = (album or [m])[-1]
        nickbg = rowbg or s["nickcol"]
        bodybg = f' bgcolor="{rowbg}"' if rowbg else ""
        cls = "msg hl" if rowbg else "msg"
        rows.append(
            f'<tr class="{cls}">{tcell}<td align="right" valign="top" nowrap bgcolor="{nickbg}">{nick}</td>'
            f'<td class="sep" bgcolor="{s["sep"]}" width="1"></td>'
            f'<td class="body" valign="top" width="100%"{bodybg}>{body}</td></tr>')

    return (f'<html><body bgcolor="{s["bg"]}" text="{s["fg"]}" link="{s["link"]}">'
            f'<table width="100%" cellspacing="0" cellpadding="3">{"".join(rows)}</table>'
            f'</body></html>')


def _header_value(lab, v, px):
    """One header value as (kind, html): kind = fact, action, pin, about or link (a fact with a link)."""
    if v.startswith("shared:"):
        return "action", f'<a class="act" href="{esc(v)}">▤ {esc(_("Shared media"))}</a>'
    if v.startswith("topics:"):
        return "action", f'<a class="act" href="{esc(v)}">☰ {_("topics")} ▾</a>'
    if v.startswith("common:"):
        n = v.rsplit(":", 1)[1]
        text = ngettext("{n} group in common", "{n} groups in common", int(n)).format(n=n)
        return "action", f'<a class="act" href="{esc(v)}">{text} ▾</a>'
    if v.startswith("contact:"):                # Google Contacts details: fold open/closed
        chat_id, state, text = v[8:].split(":", 2)
        return "action", (f'<a class="act" href="contact:{esc(chat_id)}">☎ {emo(esc(text), px)} '
                          f'{"▾" if state == "1" else "▸"}</a>')
    if v.startswith("href:"):                   # plain link: href:URL<tab>text
        url, _sep, text = v[5:].partition("\t")
        if lab == "Google Contacts":
            return "action", f'<a class="act" href="{esc(url)}">↗ {esc(lab)}</a>'
        return "link", f'<a href="{esc(url)}">{emo(esc(text or url), px)}</a>'
    if v.startswith("map:"):                    # address from Google Contacts → map
        chat_id, _sep, addr = v[4:].partition(":")
        return "link", f'<a href="map:{esc(chat_id)}">⌖ {emo(plain_to_html(addr), px)}</a>'
    if v.startswith("pin:"):                    # pinned message: a click jumps to it
        chat_id, mid, text = v.split(":", 3)[1:]
        return "pin", (f'<a class="pin" href="goto:{esc(chat_id)}:{esc(mid)}" title="{esc(text)}">'
                       f'<b>📌 {esc(lab)}</b><span>{emo(esc(text), px)}</span></a>')
    if lab == _("Pinned"):                      # pinned, without a message to jump to
        return "pin", (f'<span class="pin" title="{esc(v)}"><b>📌 {esc(lab)}</b>'
                       f'<span>{emo(esc(v), px)}</span></span>')
    if lab in (_("Description"), _("Bio"), _("Note")):
        return "about", (f'<div class="about" title="{esc(_("Click to show all"))}"><b>{esc(lab)}</b>'
                         f'{emo(plain_to_html(v), px)}</div>')
    return "fact", emo(plain_to_html(v), px)


def render_header(view, s, header_lines, px=0, avatar=None):
    """The chat header (HTML fragment for the page, see webout.py): avatar, name and kind of
    chat; below that the facts (label value) and on the right the actions as buttons; then
    the pinned message, the description and further lines (Google Contacts).
    avatar: (path, CSS size) of the round profile photo, or None."""
    facts, more, acts, pins, about = [], [], [], [], []
    for n, line in enumerate(header_lines):
        row = []
        for lab, val in line:
            if str(val) == view.title or lab == _("Type"):     # already at the top
                continue
            kind, shown = _header_value(lab, str(val), px)
            if kind == "action":
                acts.append(shown)
            elif kind == "pin":
                pins.append(shown)
            elif kind == "about":
                about.append(shown)
            else:
                row.append(f'<span class="fact">{esc(lab)}<b>{shown}</b></span>')
        if n == 0:
            facts = row
        elif row:
            more.append(f'<div class="more">{"".join(row)}</div>')
    if not (facts or more or acts or pins or about):
        return ""
    av = ""
    if avatar:
        path, size = avatar
        av = f'<img class="av" src="{file_url(path)}" width="{size}" height="{size}" alt="">'
    kind = f'<span class="kind">{esc(_(TYPE_LABEL[view.type]))}</span>' if view.type in TYPE_LABEL else ""
    title = f'<div class="ttl">{emo(esc(view.title), px)}{kind}</div>'
    top = (f'<div class="top">{av}<div class="who">{title}<div class="facts">{"".join(facts)}</div></div>'
           f'{"<div class=acts>" + "".join(acts) + "</div>" if acts else ""}</div>')
    return top + "".join(pins) + "".join(about) + "".join(more)


SHARED_CATS = [("media", N_("Photos and videos")), ("files", N_("Files")), ("links", N_("Links")),
               ("music", N_("Music")), ("voice", N_("Voice"))]


def render_shared(view, s, playing_key=None, px=0):
    """'Shared' tab: everything ever sent in the chat, per category."""
    small = 'size="-1"'
    cat = view.shared_cat
    tabs = []
    for key, label in SHARED_CATS:
        n = view.shared_counts.get(key)
        lab = _(label) + (f" ({fmt_int(n)})" if n is not None else "")
        tabs.append(f"<b>{esc(lab)}</b>" if key == cat else f'<a href="sharedcat:{key}">{esc(lab)}</a>')
    sep = f' &nbsp;<font color="{s["sep"]}">|</font>&nbsp; '
    out = [f'<p><font size="+1">{sep.join(tabs)}</font></p>']
    msgs = view.shared.get(cat)
    if msgs is None or (cat in view.shared_loading and not msgs):
        out.append(f'<p><font color="{s["info"]}">{_("loading…")}</font></p>')
    elif not msgs:
        out.append(f'<p><font color="{s["info"]}">{_("Nothing found in this category.")}</font></p>')
    elif cat == "media":
        month = None
        tiles = []
        for m in msgs:
            key = (m.date.year, m.date.month)
            if key != month:
                if tiles:
                    out.append("<p>" + "&nbsp;".join(tiles) + "</p>")
                    tiles = []
                month = key
                out.append(f'<p><font color="{s["info"]}"><b>{month_year(m.date)}</b></font></p>')
            if m.media:
                tiles.append(tile(m, s, m.chat_id, 140, px))
        if tiles:
            out.append("<p>" + "&nbsp;".join(tiles) + "</p>")
    else:
        rows = []
        for m in msgs:
            if cat == "links":
                links = m.links or []
                main = "<br>".join(f'<a href="{esc(u)}">{esc(u)}</a>' for u in links) or esc(m.snippet(80))
                extra = f'<br><font color="{s["quote"]}" {small}>{emo(esc(m.snippet(120)), px)}</font>' if m.plain else ""
                what = main + extra
            elif m.media:
                what = render_media(m, s, m.chat_id, playing_key, px)
            else:
                what = esc(m.snippet(80))
            rows.append(f'<tr><td valign="top" width="100%">{what}</td>'
                        f'<td valign="top" nowrap><font color="{nick_color(s, m)}" {small}><b>{esc(m.nick)}</b></font></td>'
                        f'<td valign="top" nowrap><font color="{s["time"]}" {small}>{time_stamp(m.date)}</font></td></tr>')
        out.append(f'<table width="100%" cellspacing="0" cellpadding="4">{"".join(rows)}</table>')
    if msgs and view.shared_more.get(cat) and cat in view.shared_loading:     # scrolling loads more by itself
        out.append(f'<p align="center"><font color="{s["info"]}">{_("loading…")}</font></p>')
    return (f'<html><body bgcolor="{s["bg"]}" text="{s["fg"]}" link="{s["link"]}">'
            f'{"".join(out)}</body></html>')
