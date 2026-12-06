"""Input line: several lines (Shift+Enter), grows with the text, spell checking with a red wavy line.

A RichEdit control (TE_RICH2). Positions in RichEdit and in the Windows spell checker count
in UTF-16 units (so an emoji counts as two); that is why we send selection and formatting
directly as Windows messages and don't calculate with Python string indexes."""
import ctypes
from ctypes import POINTER, byref, c_long, c_void_p, wintypes

import wx
from .i18n import _

_user32 = ctypes.windll.user32
_user32.SendMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
_user32.SendMessageW.restype = ctypes.c_ssize_t

EM_EXGETSEL, EM_EXSETSEL, EM_HIDESELECTION = 0x434, 0x437, 0x43F
EM_SETCHARFORMAT, EM_GETOLEINTERFACE, EM_CHARFROMPOS = 0x444, 0x43C, 0x00D7
SCF_SELECTION, SCF_ALL = 0x1, 0x4
CFM_UNDERLINE, CFE_UNDERLINE, CFM_UNDERLINETYPE = 0x4, 0x4, 0x00800000
CFU_UNDERLINEWAVE = 8
RED_INDEX = 6                       # colour index 'red' for the underline
TOM_SUSPEND, TOM_RESUME = -9999995, -9999994
MAX_LINES = 6


class CHARRANGE(ctypes.Structure):
    _fields_ = [("cpMin", c_long), ("cpMax", c_long)]


class CHARFORMAT2W(ctypes.Structure):
    _fields_ = [("cbSize", wintypes.UINT), ("dwMask", wintypes.DWORD), ("dwEffects", wintypes.DWORD),
                ("yHeight", wintypes.LONG), ("yOffset", wintypes.LONG), ("crTextColor", wintypes.DWORD),
                ("bCharSet", ctypes.c_ubyte), ("bPitchAndFamily", ctypes.c_ubyte),
                ("szFaceName", ctypes.c_wchar * 32), ("wWeight", wintypes.WORD), ("sSpacing", ctypes.c_short),
                ("crBackColor", wintypes.DWORD), ("lcid", wintypes.DWORD), ("dwCookie", wintypes.DWORD),
                ("sStyle", ctypes.c_short), ("wKerning", wintypes.WORD), ("bUnderlineType", ctypes.c_ubyte),
                ("bAnimation", ctypes.c_ubyte), ("bRevAuthor", ctypes.c_ubyte), ("bUnderlineColor", ctypes.c_ubyte)]


def _guid(s):
    from .spellcheck import GUID
    return GUID(s)


def _u16(text):
    return text.encode("utf-16-le")


def _from_u16(b):
    return b.decode("utf-16-le", errors="replace")


class ChatInput(wx.TextCtrl):
    def __init__(self, parent, frame):
        super().__init__(parent, style=wx.TE_MULTILINE | wx.TE_RICH2 | wx.TE_PROCESS_TAB
                         | wx.TE_NO_VSCROLL | wx.BORDER_NONE)
        self.frame = frame
        self.hwnd = self.GetHandle()
        # don't paint over child windows (the hint)
        GWL_STYLE, WS_CLIPCHILDREN = -16, 0x02000000
        _user32.SetWindowLongW(self.hwnd, GWL_STYLE, _user32.GetWindowLongW(self.hwnd, GWL_STYLE) | WS_CLIPCHILDREN)
        # The hint is a child window: at the caret position it would hide the caret (empty input = no
        # blinking caret). So start to the right of the caret; the width follows the Windows setting.
        caret_w = wintypes.DWORD(1)
        _user32.SystemParametersInfoW(0x2006, 0, ctypes.byref(caret_w), 0)      # SPI_GETCARETWIDTH
        self.hint = wx.StaticText(self, label="", pos=(1 + max(1, caret_w.value) + self.FromDIP(2), 0))
        self.hint.Bind(wx.EVT_LEFT_DOWN, lambda e: self.SetFocus())
        self.hint.Bind(wx.EVT_RIGHT_DOWN, lambda e: self.SetFocus())
        self.errors = []                 # [(start16, length16, word)] of the last check
        self.lang = None
        self.styling = False
        self.lines = 1
        self.tom = self._text_document()
        self.spell_timer = wx.CallLater(450, self.spellcheck)
        self.spell_timer.Stop()
        self.Bind(wx.EVT_TEXT, self.on_text)
        self.Bind(wx.EVT_TEXT_PASTE, self.on_paste)
        self.Bind(wx.EVT_CONTEXT_MENU, self.on_context_menu)
        self.Bind(wx.EVT_SIZE, lambda e: (e.Skip(), wx.CallAfter(self.fit_height)))
        self.fit_height()

    # ------------------------------------------------------------ hint
    def SetHint(self, text):                   # Windows shows no hint in multi-line controls
        self.hint.SetLabel(text)
        self.update_hint()
        return True

    def update_hint(self):
        if self:
            self.hint.Show(not self.GetLastPosition())

    def SetBackgroundColour(self, c):
        ok = super().SetBackgroundColour(c)
        self.hint.SetBackgroundColour(c)
        return ok

    def SetForegroundColour(self, c):
        ok = super().SetForegroundColour(c)
        c = wx.Colour(c)
        bg = self.GetBackgroundColour()
        self.hint.SetForegroundColour(wx.Colour((c.Red() + bg.Red()) // 2, (c.Green() + bg.Green()) // 2,
                                                (c.Blue() + bg.Blue()) // 2))
        return ok

    def SetFont(self, f):
        ok = super().SetFont(f)
        self.hint.SetFont(f)
        wx.CallAfter(self.fit_height)
        return ok

    # -------------------------------------------------------- height
    def fit_height(self):
        if not self:
            return
        n = max(1, min(MAX_LINES, self.GetNumberOfLines() if self.GetLastPosition() else 1))
        h = n * self.GetCharHeight() + self.FromDIP(4)
        if n != self.lines or self.GetMinSize().height != h:
            self.lines = n
            self.SetMinSize(wx.Size(-1, h))
            top = self.GetTopLevelParent()
            self.GetParent().Layout()
            if hasattr(top, "root"):
                top.root.Layout()
            self.ShowPosition(self.GetInsertionPoint())

    # ------------------------------------------------------- input
    def on_text(self, e):
        e.Skip()
        if self.styling:
            return
        self.update_hint()
        wx.CallAfter(self.fit_height)
        if self.errors:                          # old marks are no longer correct
            self.errors = []
        self.spell_timer.Start(450)

    def on_paste(self, e):
        """Always paste as plain text (no fonts or colours from web pages)."""
        text = None
        if wx.TheClipboard.Open():
            try:
                if wx.TheClipboard.IsSupported(wx.DataFormat(wx.DF_UNICODETEXT)):
                    d = wx.TextDataObject()
                    if wx.TheClipboard.GetData(d):
                        text = d.GetText()
            finally:
                wx.TheClipboard.Close()
        if text is None:                 # image or files: as an attachment, never into the text field
            paste = getattr(self.frame, "paste_files", None)
            if paste:
                paste()
            return
        self.WriteText(text.replace("\r\n", "\n"))

    # --------------------------------------------- Windows helpers
    def _send(self, msg, wp=0, lp=0):
        return _user32.SendMessageW(self.hwnd, msg, wp, lp)

    def _get_sel(self):
        cr = CHARRANGE()
        self._send(EM_EXGETSEL, 0, ctypes.addressof(cr))
        return cr.cpMin, cr.cpMax

    def _set_sel(self, a, b):
        cr = CHARRANGE(a, b)
        self._send(EM_EXSETSEL, 0, ctypes.addressof(cr))

    def _format(self, wave, scope=SCF_SELECTION):
        cf = CHARFORMAT2W()
        cf.cbSize = ctypes.sizeof(cf)
        cf.dwMask = CFM_UNDERLINE | CFM_UNDERLINETYPE
        cf.dwEffects = CFE_UNDERLINE if wave else 0
        cf.bUnderlineType = (CFU_UNDERLINEWAVE | (RED_INDEX << 4)) if wave else 0
        cf.bUnderlineColor = RED_INDEX if wave else 0
        self._send(EM_SETCHARFORMAT, scope, ctypes.addressof(cf))

    def _text_document(self):
        """ITextDocument of the RichEdit control: to keep formatting changes out of the
        undo history (Ctrl+Z) and to avoid flicker."""
        try:
            ole = c_void_p()
            if not self._send(EM_GETOLEINTERFACE, 0, ctypes.addressof(ole)) or not ole:
                return None
            from .spellcheck import _method, _release
            doc = c_void_p()
            iid = _guid("8CC497C0-A1DF-11CE-8098-00AA0047BE5D")
            hr = _method(ole, 0, c_void_p, POINTER(c_void_p))(ctypes.addressof(iid), byref(doc))
            _release(ole)
            return doc if hr == 0 and doc else None
        except Exception:
            return None

    def _tom(self, index, *args):
        if self.tom:
            from .spellcheck import _method
            try:
                if index == 22:              # Undo(count, *prop)
                    _method(self.tom, 22, c_long, c_void_p)(args[0], None)
                else:                        # Freeze/Unfreeze(*count)
                    n = c_long()
                    _method(self.tom, index, POINTER(c_long))(byref(n))
            except OSError:
                pass

    def text16(self):
        return _u16(self.GetValue())

    # ---------------------------------------------- spell checking
    def spellcheck(self):
        if not self:
            return
        frame = self.frame
        speller = getattr(frame, "speller", None)
        text = self.GetValue()
        errors, lang = [], None
        if speller and speller.available and frame.cfg["spell_check"] and text.strip() \
                and not text.startswith("/"):
            lang, errors = speller.check(text, frame.spell_languages())
        self.apply_marks(errors)
        self.lang = lang

    def apply_marks(self, errors):
        """errors: [(start16, length16, word)] → red wavy line, the rest without."""
        if not errors and not self.errors and not self.GetLastPosition():
            return
        self.styling = True
        self._tom(22, TOM_SUSPEND)
        self._tom(18)                                     # Freeze
        self._send(EM_HIDESELECTION, 1, 0)
        try:
            a, b = self._get_sel()
            self._set_sel(0, -1)
            self._format(False)
            for start, length, _ in errors:
                self._set_sel(start, start + length)
                self._format(True)
            self._set_sel(a, b)
            if a == b:
                self._format(False)                       # keep typing without a wavy line
        finally:
            self._send(EM_HIDESELECTION, 0, 0)
            self._tom(19)                                 # Unfreeze
            self._tom(22, TOM_RESUME)
            self.styling = False
        self.errors = errors

    def error_at(self, pos16):
        return next((e for e in self.errors if e[0] <= pos16 <= e[0] + e[1]), None)

    def replace_range(self, start, length, text):
        self._set_sel(start, start + length)
        self.WriteText(text)                              # goes via EM_REPLACESEL: Ctrl+Z works

    def on_context_menu(self, e):
        pt = e.GetPosition()
        if pt == wx.DefaultPosition:                      # via the keyboard: the word at the caret
            pos16 = self._get_sel()[0]
        else:
            pt = self.ScreenToClient(pt)
            p = wintypes.POINTL(pt.x, pt.y)
            pos16 = self._send(EM_CHARFROMPOS, 0, ctypes.addressof(p))
        err = self.error_at(pos16)
        menu = wx.Menu()
        speller = getattr(self.frame, "speller", None)
        if err and speller:
            start, length, word = err
            sugg = speller.suggest(word, self.lang)
            for s in sugg:
                it = menu.Append(wx.ID_ANY, s)
                f = it.GetFont()
                f.MakeBold()
                it.SetFont(f)
                menu.Bind(wx.EVT_MENU, lambda _, s=s, st=start, n=length: self.replace_range(st, n, s), id=it.GetId())
            if not sugg:
                menu.Append(wx.ID_ANY, _("(no suggestions)")).Enable(False)
            menu.AppendSeparator()
            add = menu.Append(wx.ID_ANY, _("Add “{word}” to dictionary").format(word=word))
            ign = menu.Append(wx.ID_ANY, _("Ignore"))
            menu.Bind(wx.EVT_MENU, lambda _: (speller.add(word, self.lang), self.spellcheck()), id=add.GetId())
            menu.Bind(wx.EVT_MENU, lambda _: (speller.ignore(word), self.spellcheck()), id=ign.GetId())
            menu.AppendSeparator()
        a, b = self.GetSelection()
        for label, fn, ok in ((_("&Undo") + "\tCtrl+Z", self.Undo, self.CanUndo()),
                              (None, None, None),
                              (_("Cu&t") + "\tCtrl+X", self.Cut, a != b),
                              (_("&Copy") + "\tCtrl+C", self.Copy, a != b),
                              (_("&Paste") + "\tCtrl+V", self.Paste, True),
                              (None, None, None),
                              (_("Select &all") + "\tCtrl+A", self.SelectAll, bool(self.GetLastPosition()))):
            if label is None:
                menu.AppendSeparator()
                continue
            it = menu.Append(wx.ID_ANY, label)
            it.Enable(ok)
            menu.Bind(wx.EVT_MENU, lambda _, fn=fn: fn(), id=it.GetId())
        self.PopupMenu(menu)
        menu.Destroy()

    def caret_line(self):
        """(current line, number of lines), to know whether ↑/↓ may go through the history."""
        ok, col, row = self.PositionToXY(self.GetInsertionPoint())
        return (row if ok else 0), self.GetNumberOfLines()
