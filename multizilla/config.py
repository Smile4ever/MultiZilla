"""Settings and paths.

The session and settings are deliberately kept in the system's user folder (Windows: %APPDATA%,
macOS: ~/Library/Application Support, Linux: ~/.config), not in the project folder or Dropbox:
the session file gives full access to your Telegram account.
"""
import json
import os
import re

from .osutil import data_dirs, settings_hint

APP = "MultiZilla"
VERSION = "0.3"

APPDIR, CACHEDIR = data_dirs(APP)
APPDIR_HINT = settings_hint(APPDIR)                  # readable, for messages
FILESDIR = os.path.join(CACHEDIR, "files")
SESSION = os.path.join(APPDIR, "telegram")          # Telethon adds .session
CONFIG = os.path.join(APPDIR, "config.json")

# The app used to be called TeleZilla: take over its session, settings and cache once.
for _base in {os.path.dirname(APPDIR), os.path.dirname(os.path.dirname(CACHEDIR))}:
    _old, _new = os.path.join(_base, "TeleZilla"), os.path.join(_base, APP)
    if os.path.isdir(_old) and not os.path.exists(_new):
        try:
            os.rename(_old, _new)
        except OSError:
            pass

for _d in (APPDIR, CACHEDIR, FILESDIR):
    os.makedirs(_d, exist_ok=True)

DEFAULTS = {
    "api_id": None,
    "api_hash": None,
    "language": "en",            # interface language: "en" (default), "nl", …, or "auto" = system language (i18n.py)
    "scheme": "Standaard",       # key from render.SCHEMES (the label is translated)
    "font_size": 10,
    "show_time": True,
    "show_users": True,
    "show_header": True,
    "open_chats": [],
    "window": None,          # [x, y, w, h]
    "sash": 170,
    "notify": True,
    "friend_days": 14,           # friend = got something from me in the last 14 days
    "tray": True,              # icon in the system tray
    "minimize_to_tray": False,   # minimise = hide, only the icon remains
    "close_to_tray": False,      # close (X) = hide; quit via Ctrl+Q or the icon
    "auto_open_private": False,  # never open tabs by themselves: only what you open yourself
    "keep_deleted": False,       # keep deleted messages in light grey instead of removing them
    "emoji_style": "windows",   # "windows" or "emesene"
    "map_only_telegram": False,
    "spell_check": True,
    "stalk_words": [],           # keywords: messages with these words highlighted + notification
    "notify_online": {},         # {"user-id": name}: notification when that person comes online (/notify)
    "collapse_msgs": True,       # consecutive messages from the same sender: name only once
    "font_face": "standaard",    # "standaard", "schreef", "schreefloos" or "vast" (keys of osutil.FONT_FACES)
    "time_format": "datum",      # "datum", "uur" or "seconden" (keys of render.TIME_FORMATS)
    "sidebar_right": False,      # friends and groups on the right instead of the left
    "active_chat": None,         # tab that was active at quit (0 = Telegram tab)
    "pinned_tabs": [],           # chat ids of pinned tabs, in order
    "spell_langs": None,         # None = the language of Windows
    "networks": None,            # ["tg", "dc"]: the networks chosen in the wizard; None = Telegram (older settings)
    "tab_dblclick": "none",     # "none", "close", "read" or "shared" (see TabBar.on_dclick)
}


PROJECTDIR = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KEYFILES = [os.path.join(APPDIR, "telegram.config"), os.path.join(PROJECTDIR, "telegram.config")]


def read_keyfile():
    """Reads api_id and api_hash from telegram.config (lines 'key value', also '=' or ':').
    Returns (path, api_id, api_hash), or None if there is no valid file."""
    for path in KEYFILES:
        try:
            with open(path, encoding="utf-8-sig") as f:
                text = f.read()
        except OSError:
            continue
        vals = {m.group(1).lower(): m.group(2)
                for m in re.finditer(r"^\s*(api_id|api_hash)\s*[=:\s]\s*['\"]?([^\s'\"#]+)", text, re.I | re.M)}
        api_id, api_hash = vals.get("api_id", ""), vals.get("api_hash", "")
        if api_id.isdigit() and len(api_hash) == 32:
            return path, int(api_id), api_hash
    return None


class Config(dict):
    def __init__(self):
        super().__init__(DEFAULTS)
        self.is_new = not os.path.exists(CONFIG)     # first start: show the setup wizard
        try:
            with open(CONFIG, encoding="utf-8") as f:
                self.update(json.load(f))
        except (OSError, ValueError):
            pass
        if not self.get("auto_open_off_v1"):         # once: switch off the old default (on)
            self["auto_open_private"] = False
            self["auto_open_off_v1"] = True

    def save(self):
        data = dict(self)
        if read_keyfile():                  # key is in telegram.config: don't duplicate it
            data["api_id"] = data["api_hash"] = None
        tmp = CONFIG + ".tmp"
        with open(tmp, "w", encoding="utf-8") as f:
            json.dump(data, f, indent=2)
        os.replace(tmp, CONFIG)
