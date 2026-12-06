"""Everything that differs per operating system: folders, opening files, fonts.

MultiZilla runs on Windows, macOS and Linux. Windows gets a few extras
(spell checking with a wavy line, its own taskbar button); elsewhere we fall back on
what wxWidgets and the system itself offer.
"""
import os
import subprocess
import sys
from .i18n import N_

IS_WIN = sys.platform == "win32"
IS_MAC = sys.platform == "darwin"
IS_LINUX = not (IS_WIN or IS_MAC)


def data_dirs(app):
    """(folder for settings and session, folder for the cache) following each system's conventions.

    Windows: %APPDATA%\\app and %LOCALAPPDATA%\\app\\cache
    macOS:   ~/Library/Application Support/app and ~/Library/Caches/app
    Linux:   $XDG_CONFIG_HOME/app (~/.config) and $XDG_CACHE_HOME/app (~/.cache)"""
    home = os.path.expanduser("~")
    if IS_WIN:
        appdir = os.path.join(os.environ.get("APPDATA") or home, app)
        cache = os.path.join(os.environ.get("LOCALAPPDATA") or appdir, app, "cache")
    elif IS_MAC:
        appdir = os.path.join(home, "Library", "Application Support", app)
        cache = os.path.join(home, "Library", "Caches", app)
    else:
        appdir = os.path.join(os.environ.get("XDG_CONFIG_HOME") or os.path.join(home, ".config"), app)
        cache = os.path.join(os.environ.get("XDG_CACHE_HOME") or os.path.join(home, ".cache"), app)
    return appdir, cache


def open_path(path):
    """Open a file or folder with the system's default program."""
    if IS_WIN:
        os.startfile(path)
    elif IS_MAC:
        subprocess.Popen(["open", path])
    else:
        subprocess.Popen(["xdg-open", path])


def reveal_path(path):
    """Show the folder the file is in, with the file selected where possible."""
    if IS_WIN:
        subprocess.Popen(["explorer", "/select,", os.path.normpath(path)])
    elif IS_MAC:
        subprocess.Popen(["open", "-R", path])
    else:
        subprocess.Popen(["xdg-open", os.path.dirname(path) or "."])


# File types that start a program or script when you open them. An attachment from
# someone else with such an extension is not opened just like that: a warning first.
RISKY_EXTENSIONS = {
    # Windows
    ".exe", ".com", ".scr", ".pif", ".bat", ".cmd", ".msi", ".msp", ".msc", ".cpl", ".hta",
    ".js", ".jse", ".vbs", ".vbe", ".wsf", ".wsh", ".ps1", ".psm1", ".reg", ".lnk", ".url",
    ".jar", ".appx", ".msix", ".application", ".gadget", ".inf", ".scf", ".chm", ".iso", ".img", ".vhd",
    # macOS
    ".app", ".command", ".pkg", ".dmg", ".tool", ".workflow", ".terminal",
    # Linux / general
    ".sh", ".bash", ".zsh", ".run", ".bin", ".desktop", ".appimage", ".deb", ".rpm", ".py", ".pyw",
    ".pl", ".rb", ".php",
}


def is_risky(path):
    name = os.path.basename(path).lower()
    return any(name.endswith(ext) for ext in RISKY_EXTENSIONS)


# Fonts: first what the system itself uses, then common fallbacks.
if IS_WIN:
    UI_FONT, MONO_FONT = "Segoe UI", "Consolas"
elif IS_MAC:
    UI_FONT, MONO_FONT = "Helvetica Neue", "Menlo"
else:
    UI_FONT, MONO_FONT = "Noto Sans", "DejaVu Sans Mono"

SYMBOL_FONT = "Segoe UI Symbol" if IS_WIN else None   # arrows and symbols with another font

# View › Font (message window and header), as in ChatZilla
FONT_FACES = {
    "standaard": (N_("&Default"), UI_FONT),
    "schreef": (N_("&Serif"), "Georgia" if IS_WIN or IS_MAC else "DejaVu Serif"),
    "schreefloos": (N_("Sans se&rif"), "Arial" if IS_WIN else "Helvetica" if IS_MAC else "DejaVu Sans"),
    "vast": (N_("&Fixed width"), MONO_FONT),
}

CSS_FONTS = "'Segoe UI',system-ui,-apple-system,'Helvetica Neue',Cantarell,'Noto Sans','DejaVu Sans',sans-serif"


def _font_dirs():
    if IS_WIN:
        return [os.path.join(os.environ.get("WINDIR", r"C:\Windows"), "Fonts")]
    if IS_MAC:
        return ["/System/Library/Fonts", "/System/Library/Fonts/Supplemental", "/Library/Fonts",
                os.path.expanduser("~/Library/Fonts")]
    return ["/usr/share/fonts", "/usr/local/share/fonts", os.path.expanduser("~/.local/share/fonts"),
            os.path.expanduser("~/.fonts")]


def find_font(*names):
    """Full path of the first font file that exists (also in subfolders on Linux)."""
    wanted = [n.lower() for n in names]
    for d in _font_dirs():
        for n in names:
            p = os.path.join(d, n)
            if os.path.exists(p):
                return p
        if IS_LINUX and os.path.isdir(d):
            for root, _, files in os.walk(d):
                for f in files:
                    if f.lower() in wanted:
                        return os.path.join(root, f)
    return None


def bold_font_candidates():
    """Bold font for initials in profile photos and the badge in the system tray."""
    return [find_font("segoeuib.ttf"), find_font("arialbd.ttf"),
            find_font("HelveticaNeue.ttc", "Helvetica.ttc", "Arial Bold.ttf"),
            find_font("DejaVuSans-Bold.ttf", "NotoSans-Bold.ttf", "LiberationSans-Bold.ttf"),
            "DejaVuSans-Bold.ttf"]


def emoji_font_candidates():
    """(path, size) of colour emoji. Bitmap fonts (Apple, Noto) only know a few
    fixed sizes; we have to ask for one of those exactly."""
    out = []
    p = find_font("seguiemj.ttf")
    if p:
        out.append((p, 96))
    p = find_font("Apple Color Emoji.ttc")
    if p:
        out += [(p, 96), (p, 160)]
    p = find_font("NotoColorEmoji.ttf", "NotoColorEmoji_WindowsCompatible.ttf")
    if p:
        out.append((p, 109))
    return out


def settings_hint(appdir):
    """Readable location of the settings, for messages and the About window."""
    if IS_WIN:
        return "%APPDATA%\\" + os.path.basename(appdir)
    return appdir.replace(os.path.expanduser("~"), "~", 1)
