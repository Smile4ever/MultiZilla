"""Google Contacts: import from an export (Google CSV or vCard), link to Telegram chats
and convert addresses to coordinates (OpenStreetMap's Nominatim) for the friends map.

Contacts and the address cache are kept in %APPDATA%\\MultiZilla (not in Dropbox)."""
import csv
import io
import json
import os
import re
import threading
import time
import unicodedata
import urllib.parse
import urllib.request

from . import i18n
from .config import APP, APPDIR, VERSION
from .i18n import _

CONTACTS_FILE = os.path.join(APPDIR, "contacts.json")
GEOCACHE_FILE = os.path.join(APPDIR, "geocache.json")
USER_AGENT = f"{APP}/{VERSION} (+https://itsafeature.org)"
NOMINATIM = "https://nominatim.openstreetmap.org/search"


def new_contact():
    return {"name": "", "phones": [], "emails": [], "addresses": [], "birthday": "", "org": "", "note": ""}


def fold(text):
    t = unicodedata.normalize("NFKD", text or "")
    return " ".join("".join(ch for ch in t if not unicodedata.combining(ch)).lower().split())


def pretty_birthday(value):
    """19900412, 1990-04-12 → 12/04/1990; --0412, --04-12 (without a year) → 12/04."""
    v = (value or "").strip()
    m = re.fullmatch(r"(\d{4})-?(\d{2})-?(\d{2})(?:T.*)?", v)
    if m:
        return f"{m.group(3)}/{m.group(2)}/{m.group(1)}"
    m = re.fullmatch(r"--(\d{2})-?(\d{2})", v)
    if m:
        return f"{m.group(2)}/{m.group(1)}"
    return v


def digits(phone):
    return re.sub(r"\D", "", phone or "")


# ------------------------------------------------------------------ CSV
def _split_multi(value):
    """The old Google export puts several values in one field, separated by ' ::: '."""
    return [v.strip() for v in (value or "").split(":::") if v.strip()]


def parse_csv(text):
    """Google CSV (new format with 'First Name', old one with 'Given Name'; partly Outlook CSV too)."""
    rows = csv.DictReader(io.StringIO(text))
    out = []
    for row in rows:
        row = {(k or "").strip(): (v or "").strip() for k, v in row.items()}
        c = new_contact()
        first = row.get("First Name") or row.get("Given Name") or ""
        middle = row.get("Middle Name") or row.get("Additional Name") or ""
        last = row.get("Last Name") or row.get("Family Name") or ""
        c["name"] = row.get("Name") or " ".join(x for x in (first, middle, last) if x)
        c["org"] = row.get("Organization Name") or row.get("Organization 1 - Name") or row.get("Company") or ""
        c["birthday"] = row.get("Birthday", "")
        c["note"] = row.get("Notes", "")
        addr = {}
        for key, val in row.items():
            if not val:
                continue
            m = re.match(r"(Phone|E-mail|Address) (\d+) - (.+)", key)
            if not m:
                continue
            kind, n, field = m.groups()
            if kind == "Phone" and field == "Value":
                c["phones"] += _split_multi(val)
            elif kind == "E-mail" and field == "Value":
                c["emails"] += _split_multi(val)
            elif kind == "Address":
                addr.setdefault(n, {})[field] = val
        for n in sorted(addr, key=int):
            a = addr[n]
            text_ = a.get("Formatted") or ", ".join(x for x in (
                a.get("Street", ""), a.get("Extended Address", ""),
                f'{a.get("Postal Code", "")} {a.get("City", "")}'.strip(),
                a.get("Region", ""), a.get("Country", "")) if x)
            for one in _split_multi(text_):
                c["addresses"].append({"label": a.get("Label", "").strip("* "), "text": one})
        if c["name"] or c["phones"] or c["emails"]:
            out.append(c)
    return out


# ---------------------------------------------------------------- vCard
def _unfold(text):
    return re.sub(r"\r?\n[ \t]", "", text)


def _unescape(v):
    return re.sub(r"\\([\\,;nN])", lambda m: "\n" if m.group(1) in "nN" else m.group(1), v)


def _split_unescaped(v, sep):
    return [_unescape(p) for p in re.split(rf"(?<!\\){sep}", v)]


def parse_vcard(text):
    out, c, labels = [], None, {}
    for line in _unfold(text).splitlines():
        if ":" not in line:
            continue
        head, value = line.split(":", 1)
        parts = head.split(";")
        prop = parts[0]
        group = ""
        if "." in prop:                         # item1.ADR / item1.X-ABLabel
            group, prop = prop.split(".", 1)
        prop = prop.upper()
        params = {p.split("=", 1)[0].upper(): p.split("=", 1)[1] if "=" in p else "" for p in parts[1:]}
        if prop == "BEGIN" and value.strip().upper() == "VCARD":
            c, labels = new_contact(), {}
        elif prop == "END" and c is not None:
            for a in c["addresses"]:
                g = a.pop("group", "")
                if not a["label"] and g in labels:
                    a["label"] = labels[g]
            if c["name"] or c["phones"] or c["emails"]:
                out.append(c)
            c = None
        elif c is None:
            continue
        elif prop == "FN":
            c["name"] = _unescape(value).strip()
        elif prop == "N" and not c["name"]:
            n = _split_unescaped(value, ";") + [""] * 5
            c["name"] = " ".join(x for x in (n[3], n[1], n[2], n[0], n[4]) if x).strip()
        elif prop == "TEL":
            c["phones"].append(value.strip())
        elif prop == "EMAIL":
            c["emails"].append(value.strip())
        elif prop == "ADR":
            f = _split_unescaped(value, ";") + [""] * 7
            # PO box; extended; street; city; region; postal code; country
            street = ", ".join(x for x in (f[2], f[1]) if x.strip())
            text_ = ", ".join(x.strip() for x in (street, f"{f[5]} {f[3]}".strip(), f[4], f[6]) if x.strip())
            label = params.get("TYPE", "").split(",")[0].lower()
            c["addresses"].append({"label": {"home": _("Home"), "work": _("Work")}.get(label, ""),
                                   "text": text_.replace("\n", ", "), "group": group})
        elif prop == "X-ABLABEL" and group:
            labels[group] = _unescape(value).strip("_$!<>")
        elif prop == "BDAY":
            c["birthday"] = value.strip()
        elif prop == "ORG":
            c["org"] = _split_unescaped(value, ";")[0].strip()
        elif prop == "NOTE":
            c["note"] = _unescape(value).strip()
    return out


def parse_file(path):
    with open(path, "rb") as f:
        raw = f.read()
    for enc in ("utf-8-sig", "utf-16", "cp1252"):
        try:
            text = raw.decode(enc)
            break
        except UnicodeDecodeError:
            continue
    if "BEGIN:VCARD" in text.upper():
        return parse_vcard(text)
    return parse_csv(text)


# --------------------------------------------------------------- storage
def load():
    try:
        with open(CONTACTS_FILE, encoding="utf-8") as f:
            return json.load(f)
    except (OSError, ValueError):
        return []


def save(contacts):
    tmp = CONTACTS_FILE + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(contacts, f, ensure_ascii=False, indent=1)
    os.replace(tmp, CONTACTS_FILE)


def clear():
    for p in (CONTACTS_FILE,):
        try:
            os.remove(p)
        except OSError:
            pass


# --------------------------------------------------------------- linking
def match(contacts, chats):
    """{chat_id: contact} for private chats. First by phone number (last 9 digits, so that
    +32 470… and 0470… match), otherwise by name if that name occurs only once."""
    by_phone, by_name = {}, {}
    for c in contacts:
        for p in c.get("phones", []):
            d = digits(p)
            if len(d) >= 8:
                by_phone.setdefault(d[-9:], c)
        if c.get("name"):
            by_name.setdefault(fold(c["name"]), []).append(c)
    out = {}
    for chat in chats:
        if chat.type != "private" or chat.bot:
            continue
        d = digits(getattr(chat, "phone", None))
        c = by_phone.get(d[-9:]) if len(d) >= 8 else None
        if c is None:
            hits = by_name.get(fold(chat.title), [])
            c = hits[0] if len(hits) == 1 else None
        if c is not None:
            out[chat.id] = c
    return out


# ----------------------------------------------------------- geocoding
class Geocoder:
    """Converts addresses to (lat, lon) via Nominatim: one request per second in its own
    thread, with a lasting cache ('not found' is remembered too)."""

    def __init__(self):
        self.cache = {}
        try:
            with open(GEOCACHE_FILE, encoding="utf-8") as f:
                self.cache = json.load(f)
        except (OSError, ValueError):
            pass
        self.queue = []
        self.lock = threading.Lock()
        self.thread = None
        self.stopped = False

    @staticmethod
    def key(address):
        return " ".join(address.replace("\n", ", ").split()).lower()

    def known(self, address):
        """(lat, lon), None (not found) or False (not looked up yet)."""
        v = self.cache.get(self.key(address), False)
        return tuple(v) if v else v

    def lookup(self, addresses, on_result, on_done=None):
        """Looks up the addresses that are still unknown; on_result(address, coords|None) and
        on_done(n) are called in the background thread (use wx.CallAfter)."""
        todo = [a for a in dict.fromkeys(addresses) if self.known(a) is False]
        with self.lock:
            self.queue = todo
            self.on_result, self.on_done = on_result, on_done
            self.stopped = False
            if self.thread is None:
                self.thread = threading.Thread(target=self._run, name="geocoder", daemon=True)
                self.thread.start()
        return len(todo)

    def stop(self):
        self.stopped = True

    def _run(self):
        done = 0
        while True:
            with self.lock:
                if self.stopped or not self.queue:
                    self.thread = None
                    on_done = self.on_done
                    break
                address = self.queue.pop(0)
                on_result = self.on_result
            coords = self._query(address)
            if coords is not False:
                self.cache[self.key(address)] = list(coords) if coords else None
                self._save()
            done += 1
            on_result(address, coords or None)
            time.sleep(1.1)                       # Nominatim usage policy: at most 1 per second
        if on_done:
            on_done(done)

    def _query(self, address):
        q = urllib.parse.urlencode({"q": address.replace("\n", ", "), "format": "jsonv2", "limit": 1})
        req = urllib.request.Request(f"{NOMINATIM}?{q}", headers={"User-Agent": USER_AGENT,
                                                                 "Accept-Language": f"{i18n.current},en"})
        try:
            with urllib.request.urlopen(req, timeout=20) as r:
                data = json.load(r)
        except Exception:
            return False                          # network error: don't cache, try again later
        if not data:
            return None
        return float(data[0]["lat"]), float(data[0]["lon"])

    def _save(self):
        try:
            tmp = GEOCACHE_FILE + ".tmp"
            with open(tmp, "w", encoding="utf-8") as f:
                json.dump(self.cache, f, ensure_ascii=False)
            os.replace(tmp, GEOCACHE_FILE)
        except OSError:
            pass
