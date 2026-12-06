"""Spell checking for all systems.

Windows: the spell checker of Windows itself (spellcheck.py), with our own wavy line,
a language choice per message and suggestions in the right-click menu.
macOS and Linux: the input field uses the system's built-in spell checking
(wx EnableProofCheck: NSSpellChecker on macOS, gspell on Linux). It draws the wavy line
and shows suggestions itself; this module then only reports that there is no checker of our own.
"""
import locale

from .osutil import IS_WIN

if IS_WIN:
    from .spellcheck import SpellChecker, default_languages, language_name  # noqa: F401
else:
    class SpellChecker:
        """Empty counterpart: the system checks the input field itself."""
        available = False

        def supported(self):
            return []

        def is_supported(self, tag):
            return False

        def check(self, text, langs):
            return None, []

        def suggest(self, word, tag):
            return []

        def add(self, word, tag):
            pass

        def ignore(self, word):
            pass

    def default_languages():
        tag = (locale.getlocale()[0] or "").replace("_", "-")
        return [tag] if tag else []

    def language_name(tag):
        return tag
