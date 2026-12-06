"""Input line for macOS and Linux: several lines (Shift+Enter), grows with the text.

Same methods as the Windows version (inputctrl.py), but without Windows parts:
spell checking is the system's own (wx EnableProofCheck), with its own
wavy line and suggestions in the system's right-click menu."""
import wx

MAX_LINES = 6


class ChatInput(wx.TextCtrl):
    def __init__(self, parent, frame):
        super().__init__(parent, style=wx.TE_MULTILINE | wx.TE_PROCESS_TAB | wx.TE_NO_VSCROLL | wx.BORDER_NONE)
        self.frame = frame
        self.errors = []
        self.lang = None
        self.lines = 1
        self._hint = ""
        self._proof(frame.cfg.get("spell_check", True) if hasattr(frame, "cfg") else True)
        self.Bind(wx.EVT_TEXT, self.on_text)
        self.Bind(wx.EVT_TEXT_PASTE, self.on_paste)
        self.Bind(wx.EVT_SIZE, lambda e: (e.Skip(), wx.CallAfter(self.fit_height)))
        self.fit_height()

    def _proof(self, on):
        try:                                     # wxWidgets 3.1.6+; otherwise simply without
            opts = wx.TextProofOptions.Default() if on else wx.TextProofOptions.Disable()
            self.EnableProofCheck(opts)
        except (AttributeError, TypeError):
            pass

    # Multi-line controls don't show a hint everywhere: then in the status bar tooltip.
    def SetHint(self, text):
        self._hint = text
        try:
            ok = super().SetHint(text)
        except Exception:
            ok = False
        self.SetToolTip(text if text else None)
        return ok

    def fit_height(self):
        if not self:
            return
        n = max(1, min(MAX_LINES, self.GetNumberOfLines() if self.GetLastPosition() else 1))
        h = n * self.GetCharHeight() + self.FromDIP(6)
        if n != self.lines or self.GetMinSize().height != h:
            self.lines = n
            self.SetMinSize(wx.Size(-1, h))
            top = self.GetTopLevelParent()
            self.GetParent().Layout()
            if hasattr(top, "root"):
                top.root.Layout()
            self.ShowPosition(self.GetInsertionPoint())

    def on_text(self, e):
        e.Skip()
        wx.CallAfter(self.fit_height)

    def on_paste(self, e):
        """Paste text as plain text; images and files become an attachment."""
        text = None
        if wx.TheClipboard.Open():
            try:
                if wx.TheClipboard.IsSupported(wx.DataFormat(wx.DF_UNICODETEXT)) or \
                        wx.TheClipboard.IsSupported(wx.DataFormat(wx.DF_TEXT)):
                    d = wx.TextDataObject()
                    if wx.TheClipboard.GetData(d):
                        text = d.GetText()
            finally:
                wx.TheClipboard.Close()
        if text is None:
            paste = getattr(self.frame, "paste_files", None)
            if paste:
                paste()
            return
        self.WriteText(text.replace("\r\n", "\n"))

    # The Windows version checks by itself; here the system does. Only follow on/off.
    def spellcheck(self):
        if self and hasattr(self.frame, "cfg"):
            self._proof(self.frame.cfg.get("spell_check", True))

    def apply_marks(self, errors):
        self.errors = []

    def error_at(self, pos):
        return None

    def replace_range(self, start, length, text):
        self.Replace(start, start + length, text)

    def caret_line(self):
        """(current line, number of lines), to know whether ↑/↓ may go through the history."""
        ok, col, row = self.PositionToXY(self.GetInsertionPoint())
        return (row if ok else 0), self.GetNumberOfLines()
