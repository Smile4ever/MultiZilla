"""Spell checking with the built-in spell checker of Windows (ISpellChecker, Windows 8+).

Everything happens locally. Which languages are available depends on the language packs in
Windows (Settings › Time & language › Language). For each message we automatically choose the
language with the fewest errors among the languages the user selected.

Directly with ctypes (no comtypes needed): we call the COM methods via their
position in the vtable, in the order of spellcheck.h."""
import ctypes
import re
from ctypes import POINTER, byref, c_int, c_uint32, c_void_p, c_wchar_p, wintypes

_ole32 = ctypes.windll.ole32
_ole32.CoTaskMemFree.argtypes = [c_void_p]


class GUID(ctypes.Structure):
    _fields_ = [("d1", c_uint32), ("d2", ctypes.c_uint16), ("d3", ctypes.c_uint16), ("d4", ctypes.c_ubyte * 8)]

    def __init__(self, s):
        super().__init__()
        _ole32.CLSIDFromString(c_wchar_p("{" + s + "}"), byref(self))


CLSID_SpellCheckerFactory = GUID("7AB36653-1796-484B-BDFA-E74F1DB7C1DC")
IID_ISpellCheckerFactory = GUID("8E018A9D-2415-4677-BF08-794EA61F94BB")
CLSCTX_INPROC_SERVER = 1
S_OK, S_FALSE = 0, 1

# CORRECTIVE_ACTION
CA_NONE, CA_GET_SUGGESTIONS, CA_REPLACE, CA_DELETE = 0, 1, 2, 3


def _method(ptr, index, *argtypes):
    """Function at position `index` in the vtable of COM object `ptr` (0-2 = IUnknown)."""
    vtbl = ctypes.cast(ptr, POINTER(POINTER(c_void_p)))[0]
    proto = ctypes.WINFUNCTYPE(ctypes.HRESULT, c_void_p, *argtypes)
    fn = proto(vtbl[index])
    return lambda *args: fn(ptr, *args)


def _release(ptr):
    if ptr:
        vtbl = ctypes.cast(ptr, POINTER(POINTER(c_void_p)))[0]
        ctypes.WINFUNCTYPE(c_uint32, c_void_p)(vtbl[2])(ptr)


def _enum_strings(penum):
    """IEnumString → list of str (and releases the object)."""
    out = []
    nxt = _method(penum, 3, c_uint32, POINTER(c_void_p), POINTER(c_uint32))
    while True:
        s, got = c_void_p(), c_uint32()
        try:
            hr = nxt(1, byref(s), byref(got))
        except OSError:
            break
        if hr != S_OK or not got.value:
            break
        out.append(ctypes.wstring_at(s.value))
        _ole32.CoTaskMemFree(s)
    _release(penum)
    return out


class _Checker:
    def __init__(self, ptr, tag):
        self.ptr, self.tag = ptr, tag
        self._check = _method(ptr, 4, c_wchar_p, POINTER(c_void_p))
        self._suggest = _method(ptr, 5, c_wchar_p, POINTER(c_void_p))
        self._add = _method(ptr, 6, c_wchar_p)
        self._ignore = _method(ptr, 7, c_wchar_p)

    def errors(self, text):
        """[(start, length)] of misspelled words."""
        penum = c_void_p()
        self._check(text, byref(penum))
        out = []
        nxt = _method(penum, 3, POINTER(c_void_p))
        while True:
            perr = c_void_p()
            try:
                hr = nxt(byref(perr))
            except OSError:
                break
            if hr != S_OK or not perr:
                break
            start, length, action = c_uint32(), c_uint32(), c_int()
            _method(perr, 3, POINTER(c_uint32))(byref(start))
            _method(perr, 4, POINTER(c_uint32))(byref(length))
            _method(perr, 5, POINTER(c_int))(byref(action))
            _release(perr)
            if action.value != CA_NONE:
                out.append((start.value, length.value))
        _release(penum)
        return out

    def suggest(self, word):
        penum = c_void_p()
        try:
            self._suggest(word, byref(penum))
        except OSError:
            return []
        return _enum_strings(penum) if penum else []

    def add(self, word):
        self._add(word)

    def ignore(self, word):
        self._ignore(word)


class SpellChecker:
    """Multilingual spell checking. Use from the main thread (COM has already been
    initialised there by wx)."""

    def __init__(self):
        self.factory = None
        self.checkers = {}
        self.ignored = set()
        _ole32.CoInitialize(None)          # already done by wx → S_FALSE, harmless
        f = c_void_p()
        try:
            hr = _ole32.CoCreateInstance(byref(CLSID_SpellCheckerFactory), None, CLSCTX_INPROC_SERVER,
                                         byref(IID_ISpellCheckerFactory), byref(f))
        except OSError:
            return
        if hr == S_OK and f:
            self.factory = f

    @property
    def available(self):
        return self.factory is not None

    def supported(self):
        """Language codes Windows has a dictionary for, e.g. ['nl-BE', 'en-US']."""
        if not self.factory:
            return []
        penum = c_void_p()
        try:
            _method(self.factory, 3, POINTER(c_void_p))(byref(penum))
        except OSError:
            return []
        return _enum_strings(penum) if penum else []

    def is_supported(self, tag):
        if not self.factory:
            return False
        ok = wintypes.BOOL()
        try:
            _method(self.factory, 4, c_wchar_p, POINTER(wintypes.BOOL))(tag, byref(ok))
        except OSError:
            return False
        return bool(ok.value)

    def checker(self, tag):
        if tag not in self.checkers:
            p = c_void_p()
            try:
                _method(self.factory, 5, c_wchar_p, POINTER(c_void_p))(tag, byref(p))
                self.checkers[tag] = _Checker(p, tag) if p else None
            except OSError:
                self.checkers[tag] = None
        return self.checkers[tag]

    def check(self, text, langs):
        """Chooses the language with the fewest errors. Returns (language, [(start, length, word)]),
        with start and length in UTF-16 units (like RichEdit)."""
        best = (None, [])
        u16 = text.encode("utf-16-le")          # positions from Windows count in UTF-16 (emoji = 2)
        for tag in langs:
            c = self.checker(tag) if self.factory else None
            if c is None:
                continue
            errs = [(s, n, u16[2 * s:2 * (s + n)].decode("utf-16-le", "replace")) for s, n in c.errors(text)]
            errs = [e for e in errs if e[2].lower() not in self.ignored and not _skip(e[2])]
            if best[0] is None or len(errs) < len(best[1]):
                best = (tag, errs)
            if not errs:
                break
        return best

    def suggest(self, word, tag):
        c = self.checker(tag) if tag and self.factory else None
        return c.suggest(word)[:8] if c else []

    def add(self, word, tag):
        c = self.checker(tag) if tag and self.factory else None
        if c:
            c.add(word)

    def ignore(self, word):
        self.ignored.add(word.lower())


def _skip(word):
    """Not an error: @names, links, words with digits."""
    return word.startswith("@") or "://" in word or bool(re.search(r"\d", word))


def default_languages():
    """The language of Windows (e.g. nl-BE) and, if different, the other preferred languages."""
    tags = []
    k32 = ctypes.windll.kernel32
    buf = ctypes.create_unicode_buffer(85)
    if k32.GetUserDefaultLocaleName(buf, 85):
        tags.append(buf.value)
    n, size = c_uint32(), c_uint32(0)
    MUI_LANGUAGE_NAME = 0x8
    if k32.GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, byref(n), None, byref(size)) and size.value:
        b = ctypes.create_unicode_buffer(size.value)
        if k32.GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, byref(n), b, byref(size)):
            tags += [t for t in ctypes.wstring_at(ctypes.addressof(b), size.value).split("\0") if t]
    return list(dict.fromkeys(tags))


def language_name(tag):
    """Readable name (in the language of Windows), e.g. 'English (United States)'."""
    k32 = ctypes.windll.kernel32
    buf = ctypes.create_unicode_buffer(128)
    LOCALE_SLOCALIZEDDISPLAYNAME = 0x2
    if k32.GetLocaleInfoEx(tag, LOCALE_SLOCALIZEDDISPLAYNAME, buf, 128):
        return buf.value
    return tag
