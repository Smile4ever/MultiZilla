"""Parsing the arguments of /commands: times, durations, polls, coordinates.

Without wx, so it can be tested on its own."""
import datetime as dt
import re
from .i18n import _

# units in English and Dutch (the commands accept both)
_UNITS = {"m": 60, "min": 60, "mins": 60, "minute": 60, "minutes": 60, "minuut": 60, "minuten": 60,
          "u": 3600, "h": 3600, "hour": 3600, "hours": 3600, "uur": 3600,
          "d": 86400, "day": 86400, "days": 86400, "dag": 86400, "dagen": 86400,
          "w": 604800, "week": 604800, "weeks": 604800, "weken": 604800}
_DUR_RE = re.compile(r"^\+?(\d+)\s*(" + "|".join(sorted(_UNITS, key=len, reverse=True)) + ")?$", re.I)
_TOMORROW = {"morgen": 1, "tomorrow": 1, "overmorgen": 2}


def parse_duration(text):
    """'30m', '+2h', '8u', '2d', '1w' → seconds; 'always' → None; otherwise ValueError.
    A number without a unit counts as minutes."""
    t = (text or "").strip().lower()
    if t in ("altijd", "forever", "always", "voorgoed", "∞"):
        return None
    m = _DUR_RE.match(t)
    if not m:
        raise ValueError(_("Unknown duration: {text}").format(text=text))
    return int(m.group(1)) * _UNITS[(m.group(2) or "m").lower()]


def parse_when(text, now=None):
    """Time for a scheduled message. Returns (datetime, rest of the text) or raises ValueError.

    Forms: '+30m', '+2h', '+1d' · '18:30' (today, or tomorrow if it has passed) ·
    'tomorrow 9:00' · '24/12 18:00' · '24/12/2027 18:00'."""
    now = now or dt.datetime.now().astimezone()
    words = (text or "").split()
    if not words:
        raise ValueError(_("Give a time, e.g. 18:30, +30m or 24/12 9:00."))
    first = words[0].lower()

    def hm(s):
        m = re.match(r"^(\d{1,2})[:.hu](\d{2})$", s) or re.match(r"^(\d{1,2})(?:u|h)$", s)
        if not m:
            return None
        h, mi = int(m.group(1)), int(m.group(2)) if m.lastindex > 1 else 0
        if h > 23 or mi > 59:
            raise ValueError(_("Invalid time: {text}").format(text=s))
        return h, mi

    if first.startswith("+"):
        return now + dt.timedelta(seconds=parse_duration(first)), " ".join(words[1:])
    if first in _TOMORROW and len(words) > 1 and hm(words[1].lower()):
        h, mi = hm(words[1].lower())
        day = now.date() + dt.timedelta(days=_TOMORROW[first])
        when = dt.datetime(day.year, day.month, day.day, h, mi).astimezone()
        return when, " ".join(words[2:])
    t = hm(first)
    if t:
        when = now.replace(hour=t[0], minute=t[1], second=0, microsecond=0)
        if when <= now:
            when += dt.timedelta(days=1)
        return when, " ".join(words[1:])
    m = re.match(r"^(\d{1,2})[/-](\d{1,2})(?:[/-](\d{2,4}))?$", first)
    if m and len(words) > 1 and hm(words[1].lower()):
        d, mo = int(m.group(1)), int(m.group(2))
        y = int(m.group(3)) if m.group(3) else now.year
        if y < 100:
            y += 2000
        h, mi = hm(words[1].lower())
        when = dt.datetime(y, mo, d, h, mi).astimezone()
        if not m.group(3) and when <= now:
            when = when.replace(year=y + 1)
        return when, " ".join(words[2:])
    raise ValueError(_("Unknown time: {text}. E.g. 18:30, +30m, tomorrow 9:00 or 24/12 18:00.").format(text=words[0]))


def parse_poll(text):
    """'-m -a Question? | option 1 | *option 2 | option 3' →
    (question, [options], multiple, quiz_correct_or_None, anonymous).

    -m = multiple answers, -o = public (not anonymous). A * before an option makes it
    a quiz with that option as the correct answer."""
    t = (text or "").strip()
    multiple, anonymous = False, True
    while True:
        m = re.match(r"^-(m|o)\s+", t)
        if not m:
            break
        if m.group(1) == "m":
            multiple = True
        else:
            anonymous = False
        t = t[m.end():]
    parts = [p.strip() for p in t.split("|")]
    if len(parts) < 3 or not parts[0]:
        raise ValueError(_("Usage: /poll Question? | option 1 | option 2 [| …]"))
    question, opts = parts[0], [p for p in parts[1:] if p]
    if not 2 <= len(opts) <= 12:
        raise ValueError(_("A poll has 2 to 12 options."))
    correct = None
    for i, o in enumerate(opts):
        if o.startswith("*"):
            if correct is not None:
                raise ValueError(_("A quiz has one correct answer (one option with *)."))
            correct, opts[i] = i, o[1:].strip()
    if correct is not None and multiple:
        raise ValueError(_("A quiz can't have multiple answers."))
    return question, opts, multiple, correct, anonymous


def parse_coords(text):
    """'51.05, 3.72' or '51.05 3.72' → (lat, lon), or None if it is not coordinates."""
    m = re.match(r"^\s*(-?\d+(?:[.,]\d+)?)\s*[,; ]\s*(-?\d+(?:[.,]\d+)?)\s*$", text or "")
    if not m:
        return None
    lat, lon = float(m.group(1).replace(",", ".")), float(m.group(2).replace(",", "."))
    if not (-90 <= lat <= 90 and -180 <= lon <= 180):
        return None
    return lat, lon


def stalk_regex(words):
    """Regex that finds one of the keywords as a separate word (case-insensitive),
    or None if there are no keywords. 'bike' finds "Bike!" but not "bikes"."""
    words = sorted({w.strip() for w in words if w and w.strip()}, key=len, reverse=True)
    if not words:
        return None
    alt = "|".join(r"\s+".join(re.escape(p) for p in w.split()) for w in words)
    return re.compile(rf"(?<!\w)(?:{alt})(?!\w)", re.I)
