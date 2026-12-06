"""Translations with GNU gettext.

The source language is English: every text shown to the user is written in English in the
code and wrapped in _("...") (or ngettext for plurals). Translations live in
multizilla/locale/<lang>/LC_MESSAGES/multizilla.po, are edited with any PO editor
(Poedit, Weblate, Lokalize, a text editor) and compiled to .mo with tools/translations.py.

Rules for code:
- _("text") for a text shown at the moment it is built;
- N_("text") only marks a text (in module-level tables, evaluated before the language is
  chosen); translate it with _(value) where it is shown;
- placeholders are named: _("Sent to {name}").format(name=...), so a translator can move them;
- ngettext("{n} message", "{n} messages", n).format(n=n) for anything with a count.
"""
import gettext
import os

DOMAIN = "multizilla"
LOCALEDIR = os.path.join(os.path.dirname(os.path.abspath(__file__)), "locale")

# Name of each language in that language (for the language choice). Add a line here when a
# new translation is added under locale/.
LANGUAGES = {
    "en": "English",
    "nl": "Nederlands",
}

_translations = gettext.NullTranslations()
current = "en"


def _(message):
    return _translations.gettext(message)


def ngettext(singular, plural, n):
    return _translations.ngettext(singular, plural, n)


def N_(message):
    """Marks a text for translation without translating it now (see the module docstring)."""
    return message


# Languages that write 1.234,5 instead of 1,234.5
_COMMA_DECIMAL = {"nl", "de", "fr", "es", "it", "pt", "pl", "ru", "uk", "tr", "da", "sv", "nb", "fi", "cs"}


def fmt_number(value, digits=1):
    """Number with the decimal separator of the chosen language: 2.5 (en) or 2,5 (nl)."""
    s = f"{value:.{digits}f}"
    return s.replace(".", ",") if current in _COMMA_DECIMAL else s


def fmt_int(n):
    """Integer with thousands separator: 12,345 (en) or 12.345 (nl)."""
    s = f"{n:,}"
    return s.replace(",", ".") if current in _COMMA_DECIMAL else s


def available():
    """Language codes with a translation, English first."""
    found = ["en"]
    try:
        for code in sorted(os.listdir(LOCALEDIR)):
            if os.path.exists(os.path.join(LOCALEDIR, code, "LC_MESSAGES", DOMAIN + ".mo")):
                found.append(code)
    except OSError:
        pass
    return found


def system_language():
    """Language of the user interface of the system, e.g. "nl_BE", or "" if unknown."""
    for var in ("LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"):    # Linux, macOS from a terminal
        val = os.environ.get(var, "").split(":")[0].split(".")[0]
        if val and val not in ("C", "POSIX"):
            return val
    try:
        import wx                                 # Windows and macOS: the system setting
        info = wx.Locale.GetLanguageInfo(wx.Locale.GetSystemLanguage())
        if info and info.CanonicalName:
            return info.CanonicalName
    except Exception:
        pass
    try:
        import locale
        return locale.getlocale()[0] or ""
    except Exception:
        return ""


def _candidates(language):
    code = system_language() if language in (None, "", "auto") else language
    code = (code or "en").replace("-", "_")
    return code, code.split("_")[0].lower()


def resolve(language="auto"):
    """The language setup(language) would use: its code, or "en" without a translation."""
    code, base = _candidates(language)
    if base != "en" and gettext.find(DOMAIN, LOCALEDIR, languages=[code, base]):
        return base
    return "en"


def setup(language="auto"):
    """Chooses the language: a code such as "nl", or "auto" for the language of the system.
    Without a translation for that language the interface stays English."""
    global _translations, current
    code, base = _candidates(language)
    if base == "en":
        _translations, current = gettext.NullTranslations(), "en"
    else:
        try:
            _translations = gettext.translation(DOMAIN, LOCALEDIR, languages=[code, base])
            current = base
        except OSError:
            _translations, current = gettext.NullTranslations(), "en"
    _system_dialogs(code if current == base else "en")
    return current


# Region used when only a language is known: Windows looks up its texts by name, e.g. "nl-NL".
_REGION = {"en": "US", "nl": "NL", "de": "DE", "fr": "FR", "es": "ES", "it": "IT", "pt": "PT", "da": "DK",
           "sv": "SE", "nb": "NO", "fi": "FI", "cs": "CZ", "pl": "PL", "ru": "RU", "uk": "UA", "tr": "TR"}


def _system_dialogs(code):
    """Windows: the standard dialogs (Yes/No/Cancel, open and save file) in the language of
    MultiZilla instead of that of Windows. If Windows has no texts for that language, it
    keeps its own."""
    import sys
    if sys.platform != "win32":
        return
    try:
        import ctypes
        base, _sep, region = code.replace("-", "_").partition("_")
        names = [f"{base}-{region.upper()}"] if region else []
        if base in _REGION and f"{base}-{_REGION[base]}" not in names:
            names.append(f"{base}-{_REGION[base]}")
        if base != "en":
            names.append("en-US")                     # rather English than the language of Windows
        buf = ctypes.create_unicode_buffer("\0".join(names) + "\0\0")
        n = ctypes.c_ulong(len(names))
        k32 = ctypes.windll.kernel32
        k32.SetProcessPreferredUILanguages(8, buf, ctypes.byref(n))     # 8 = MUI_LANGUAGE_NAME
        k32.SetThreadPreferredUILanguages(8, buf, ctypes.byref(n))
    except Exception:
        pass
