"""Which network a chat belongs to, and where the Discord login is kept.

Telegram and Discord run side by side (see backend_multi.py). Chat ids stay plain
integers: Discord ids are "snowflakes" of 17 to 19 digits, Telegram ids have at most
13 (channels: -100… plus 10 digits). So the size of an id tells the networks apart.
"""
import os

from .config import APPDIR

DISCORD_MIN = 10 ** 15

TOKEN_FILE = os.path.join(APPDIR, "discord.token")     # gives full access to the Discord account


def is_discord(chat_id):
    try:
        return chat_id is not None and abs(int(chat_id)) >= DISCORD_MIN
    except (TypeError, ValueError):
        return False


def network_of(chat_id):
    return "dc" if is_discord(chat_id) else "tg"


def read_token():
    try:
        with open(TOKEN_FILE, encoding="utf-8") as f:
            return f.read().strip() or None
    except OSError:
        return None


def save_token(token):
    tmp = TOKEN_FILE + ".tmp"
    fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)    # only readable by you
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        f.write(token.strip())
    os.replace(tmp, TOKEN_FILE)


def forget_token():
    try:
        os.remove(TOKEN_FILE)
    except OSError:
        pass
