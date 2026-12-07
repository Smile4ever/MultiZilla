"""Main window in ChatZilla style."""
import os
import sys

import wx

from .avatars import Avatars
from .config import APP, APPDIR, APPDIR_HINT, VERSION, Config
from . import i18n
from .i18n import _
from .dialogs import PrefsDialog
from .mediautil import AudioPlayer, prune_cache, set_emoji_style
from .model import View
from .render import SCHEMES, TIME_FORMATS, scheme_label
from . import applog
from .osutil import FONT_FACES, IS_WIN, open_path
if IS_WIN:
    from .inputctrl import ChatInput
else:
    from .inputctrl_portable import ChatInput
from .mapview import MapPanel
from .spelling import SpellChecker
from .splitter import Splitter
from .viewer import MediaPanel
from .wizard import SettingsWizard
from .webout import WebOutput, setup_webview_env
from .widgets import TabBar, ChatList, Strip, PlayerStrip, Dropper, flat_button
from .frame_backend import BackendMixin
from .networks import read_token
from .frame_notify import NotifyMixin
from .frame_tabs import TabsMixin
from .frame_look import LookMixin
from .frame_sidebar import SidebarMixin
from .frame_search import SearchMixin
from .frame_input import InputMixin
from .frame_media import MediaMixin
from .frame_messages import MessagesMixin
from .frame_contacts import ContactsMixin
from .frame_commands import CommandsMixin
from .frame_more import MoreMixin
from .frame_groups import GroupsMixin
from .frame_extras import ExtrasMixin
from .frame_watch import WatchMixin



def net(label, network):
    """A menu item that only works in one network: "Send file… (Telegram)"."""
    return f"{label} ({network})"

class MainFrame(BackendMixin, NotifyMixin, TabsMixin, LookMixin, SidebarMixin, SearchMixin, InputMixin, MediaMixin, MessagesMixin, ContactsMixin, CommandsMixin, MoreMixin, GroupsMixin, ExtrasMixin, WatchMixin,
                wx.Frame):
    def __init__(self, demo=False):
        self.cfg = Config()
        set_emoji_style(self.cfg["emoji_style"])
        prune_cache()
        super().__init__(None, title=APP)
        ico = os.path.join(os.path.dirname(os.path.abspath(__file__)), "multizilla.ico")
        if os.path.exists(ico):
            self.SetIcons(wx.IconBundle(ico, wx.BITMAP_TYPE_ICO))
        self.demo_requested = demo
        self.backend = None
        self.views = [View()]
        self.active = 0
        self.chats = {}
        self.show_archived = False       # archived chats expanded in the sidebar
        self.avatars = Avatars(self)     # profile photos (sidebar, header, notifications)
        self.me_name, self.me_id = "ik", None
        self.reply_to = None
        self.editing = None
        self.player = AudioPlayer()
        self.contacts, self.contact_of, self.geocoder = [], {}, None    # Google Contacts
        self.map_had_points = False
        self.history, self.hist_pos = [], 0
        self.render_pending = False
        self.notes = []                       # pending notifications (see notify)
        self.note_chats = {}                  # notification -> chat_id (see drop_notes)
        self.last_render = 0.0
        self.force_bottom = False
        self.scroll_anchor = None
        self.search_dlg = None           # search window (Ctrl+F), stays open next to the chat
        self.input_owner = None          # tab whose text is in the input field now (drafts)
        self.note_batch = {}             # chat_id -> notifications bundled per 10 s (see notify)
        self.contact_open = set()        # chat ids whose Google Contacts details are unfolded in the header
        self.note_hold = None           # notifications held back while you were just using the app
        self.last_active = -1e9          # time.monotonic() of the last (de)activation of the window
        self.last_typing_sent = 0
        self.read_timer = None
        self.net_hidden = False          # Telegram tab hidden (closed) until something new arrives
        self.sent = {} if demo else self.load_sent()   # chat id → times of my messages (friends)
        self.tray = None                 # icon in the system tray (see set_tray)
        self.quitting = False            # really quit, even if "close to the system tray" is on
        self.folders = []                # Telegram's chat folders (see frame_extras)
        self.recorder = None             # voice message being recorded
        self.ready_nets = set()          # networks that are logged in and have their chats ("tg", "dc")
        self.net_states = {}             # network -> connection state for the status bar
        self.net_accounts = {}           # network -> header line of the first tab
        self.account_menu = None         # Telegram accounts are switched in the account center
        self.auto_tab = None             # tab chosen at start-up while other networks were still connecting
        self.want_active = None          # chat that was active last time (restored when its network is ready)
        self.views[0].header = [[(_("Account"), _("not connected"))]]

        self.build_menu()
        self.build_ui()
        self.CreateStatusBar(2)
        self.SetStatusWidths([-1, self.FromDIP(300)])
        self.SetStatusText(_("Telegram: not connected"), 1)

        self.SetMinSize(self.FromDIP(wx.Size(640, 420)))
        win = self.cfg["window"]
        if win:
            self.SetPosition(wx.Point(win[0], win[1]))
            self.SetSize(wx.Size(win[2], win[3]))
            if wx.Display.GetFromWindow(self) == wx.NOT_FOUND:
                self.Centre()
        else:
            self.SetSize(self.FromDIP(wx.Size(1100, 720)))
            self.Centre()

        self.apply_scheme()
        self.switch_to(0)
        self.add_info(None, _("{app} {version} – a Telegram client in ChatZilla style. Type /help for commands.").format(
            app=APP, version=VERSION))

        self.typing_timer = wx.Timer(self)
        self.Bind(wx.EVT_TIMER, self.on_typing_tick, self.typing_timer)
        self.typing_timer.Start(1000)
        self.set_tray(self.cfg["tray"])
        self.Bind(wx.EVT_CLOSE, self.on_close)
        self.Bind(wx.EVT_ICONIZE, self.on_iconize)
        self.Bind(wx.EVT_ACTIVATE, self.on_activate)
        self.Bind(wx.EVT_CHAR_HOOK, self.on_char_hook)
        wx.CallAfter(self.first_start)

    # ------------------------------------------------------------ setup
    def build_menu(self):
        mb = wx.MenuBar()
        m = wx.Menu()
        self._item(m, _("&Accounts…") + "\tCtrl+Shift+Y", lambda _: self.account_center())
        self._item(m, _("&Preferences…") + "\tCtrl+,", self.on_prefs, wx.ID_PREFERENCES)
        self._item(m, _("Settings &wizard…"), lambda _: self.run_wizard())
        m.AppendSeparator()
        self._item(m, _("&Quit") + "\tCtrl+Q", lambda _: self.quit(), wx.ID_EXIT)
        mb.Append(m, f"&{APP}")

        # Chat: what you do in the open chat. Items that only work in one network say which.
        m = wx.Menu()
        self._item(m, _("&Open chat…") + "\tCtrl+O", lambda _: self.pick_chat())
        self._item(m, _("Shared &media and files") + "\tCtrl+Shift+M",
                   lambda _: self.view.chat and self.open_shared(self.view.chat))
        self._item(m, _("&Save conversation as text…") + "\tCtrl+S", lambda _: self.save_chat())
        m.AppendSeparator()
        self._item(m, _("&Emoji, sticker or GIF…") + "\tCtrl+E", lambda _: self.pick_sticker())
        self._item(m, net(_("Send &file…"), "Telegram") + "\tCtrl+U", lambda _: self.choose_files())
        self._item(m, net(_("&Record voice message"), "Telegram") + "\tCtrl+R", lambda _: self.toggle_record())
        m.AppendSeparator()
        self._item(m, net(_("New &group…"), "Telegram"), lambda _: self.new_chat(False))
        self._item(m, net(_("New c&hannel…"), "Telegram"), lambda _: self.new_chat(True))
        self._item(m, net(_("Add con&tact…"), "Telegram"), lambda _: self.add_contact())
        self._item(m, net(_("St&ories"), "Telegram"), lambda _: self.show_stories())
        mb.Append(m, _("Ch&at"))

        m = wx.Menu()
        self._item(m, _("&Copy") + "\tCtrl+Shift+C", lambda _: self.copy_selection(), wx.ID_COPY)
        self._item(m, _("Select &all"), lambda _: self.output.SelectAll(), wx.ID_SELECTALL)
        self._item(m, _("&Find in chat…") + "\tCtrl+F", lambda _: self.find_in_view())
        self._item(m, _("Search in all c&hats…") + "\tCtrl+Shift+F", lambda _: self.search_all())
        self._item(m, _("Find a friend or &group") + "\tCtrl+K", lambda _: self.search.SetFocus())
        mb.Append(m, _("&Edit"))

        m = wx.Menu()
        self.mi_users = m.AppendCheckItem(wx.ID_ANY, _("Show &friends and groups") + "\tCtrl+Shift+L")
        self.mi_header = m.AppendCheckItem(wx.ID_ANY, _("Show &header") + "\tCtrl+Shift+H")
        self.mi_time = m.AppendCheckItem(wx.ID_ANY, _("Show &timestamps") + "\tCtrl+Shift+T")
        self.mi_users.Check(self.cfg["show_users"])
        self.mi_header.Check(self.cfg["show_header"])
        self.mi_time.Check(self.cfg["show_time"])
        self.Bind(wx.EVT_MENU, lambda e: self.set_opt("show_users", e.IsChecked()), self.mi_users)
        self.Bind(wx.EVT_MENU, lambda e: self.set_opt("show_header", e.IsChecked()), self.mi_header)
        self.Bind(wx.EVT_MENU, lambda e: self.set_opt("show_time", e.IsChecked()), self.mi_time)
        self.mi_archived = m.AppendCheckItem(wx.ID_ANY, _("Show &archived chats") + "\tCtrl+Shift+A")
        self.Bind(wx.EVT_MENU, lambda e: self.toggle_archived(e.IsChecked()), self.mi_archived)
        self.mi_right = m.AppendCheckItem(wx.ID_ANY, _("Friends and groups on the &right"))
        self.mi_right.Check(self.cfg["sidebar_right"])
        self.Bind(wx.EVT_MENU, lambda e: self.set_sidebar_right(e.IsChecked()), self.mi_right)
        self.mi_collapse = m.AppendCheckItem(wx.ID_ANY, _("&Collapse consecutive messages"))
        self.mi_collapse.Check(self.cfg["collapse_msgs"])
        self.Bind(wx.EVT_MENU, lambda e: self.set_opt("collapse_msgs", e.IsChecked()), self.mi_collapse)
        sm = wx.Menu()
        self.time_items = {}
        for key, (label, _fmt) in TIME_FORMATS.items():
            mi = sm.AppendRadioItem(wx.ID_ANY, _(label))
            self.time_items[key] = mi
            self.Bind(wx.EVT_MENU, lambda _, k=key: self.set_time_format(k), mi)
        self.time_items.get(self.cfg["time_format"], self.time_items["datum"]).Check()
        m.AppendSubMenu(sm, _("Time&stamp"))
        m.AppendSeparator()
        sm = wx.Menu()
        self.scheme_items = {}
        for name in SCHEMES:
            mi = sm.AppendRadioItem(wx.ID_ANY, scheme_label(name))
            self.scheme_items[name] = mi
            self.Bind(wx.EVT_MENU, lambda _, n=name: self.set_scheme(n), mi)
        self.scheme_items.get(self.cfg["scheme"], self.scheme_items["Standaard"]).Check()
        m.AppendSubMenu(sm, _("Colour sc&heme"))
        sm = wx.Menu()
        self.emoji_items = {}
        for key, label in (("windows", _("&Colour emoji (system)")), ("emesene", "&emesene")):
            mi = sm.AppendRadioItem(wx.ID_ANY, label)
            self.emoji_items[key] = mi
            self.Bind(wx.EVT_MENU, lambda _, k=key: self.set_emoji_style(k), mi)
        self.emoji_items.get(self.cfg["emoji_style"], self.emoji_items["windows"]).Check()
        m.AppendSubMenu(sm, _("E&moticons"))
        sm = wx.Menu()
        self.face_items = {}
        for key, (label, face) in FONT_FACES.items():
            mi = sm.AppendRadioItem(wx.ID_ANY, f"{_(label)}  ({face})")
            self.face_items[key] = mi
            self.Bind(wx.EVT_MENU, lambda _, k=key: self.set_font_face(k), mi)
        self.face_items.get(self.cfg["font_face"], self.face_items["standaard"]).Check()
        m.AppendSubMenu(sm, _("&Font"))
        m.AppendSeparator()
        self._item(m, _("&Larger text") + "\tCtrl+=", lambda _: self.set_font(self.cfg["font_size"] + 1))
        self._item(m, _("&Smaller text") + "\tCtrl+-", lambda _: self.set_font(self.cfg["font_size"] - 1))
        self._item(m, _("&Normal text size") + "\tCtrl+0", lambda _: self.set_font(10))
        mb.Append(m, _("&View"))

        m = wx.Menu()
        self._item(m, _("&Next tab") + "\tCtrl+PgDn", lambda _: self.step_tab(1))
        self._item(m, _("&Previous tab") + "\tCtrl+PgUp", lambda _: self.step_tab(-1))
        self._item(m, _("Next &unread tab") + "\tCtrl+Shift+U", lambda _: self.next_unread())
        m.AppendSeparator()
        self._item(m, _("Move tab &left") + "\tCtrl+Shift+PgUp", lambda _: self.shift_tab(-1))
        self._item(m, _("Move tab &right") + "\tCtrl+Shift+PgDn", lambda _: self.shift_tab(1))
        m.AppendSeparator()
        self._item(m, _("&Close tab") + "\tCtrl+W", lambda _: self.close_view(self.active))
        self._item(m, _("Close a&ll tabs") + "\tCtrl+Shift+W", lambda _: self.close_tabs())
        mb.Append(m, _("&Tabs"))

        m = wx.Menu()
        self._item(m, _("&Import Google Contacts…"), lambda _: self.import_contacts())
        self._item(m, _("&Friends map") + "\tCtrl+Shift+K", lambda _: self.open_map())
        self._item(m, _("Open &Google Contacts"), lambda _: wx.LaunchDefaultBrowser("https://contacts.google.com/"))
        m.AppendSeparator()
        self._item(m, _("&Remove imported contacts…"), lambda _: self.clear_contacts())
        mb.Append(m, _("&Contacts"))

        m = wx.Menu()
        self._item(m, _("&Commands"), lambda _: self.cmd_help())
        self._item(m, _("Open &log file"), lambda _: self.open_log())
        self._item(m, _("&About {app}").format(app=APP), self.on_about, wx.ID_ABOUT)
        mb.Append(m, _("&Help"))
        self.SetMenuBar(mb)

    def _item(self, menu, label, handler, wid=wx.ID_ANY):
        mi = menu.Append(wid, label)
        self.Bind(wx.EVT_MENU, handler, mi)
        return mi

    def build_ui(self):
        self.root = wx.Panel(self)
        self.splitter = Splitter(self.root, self.sash_moved)
        self.splitter.SetMinimumPaneSize(self.FromDIP(120))

        # left: Friends (top) and Groups (bottom), each half the height
        self.side_box = wx.Panel(self.splitter)
        self.search = wx.SearchCtrl(self.side_box, style=wx.TE_PROCESS_ENTER)
        self.search.ShowCancelButton(True)
        self.search.SetDescriptiveText(_("Find a friend or group…") + "  (Ctrl+K)")
        self.search.Bind(wx.EVT_TEXT, lambda e: self.render_sidebar())
        self.search.Bind(wx.EVT_SEARCHCTRL_CANCEL_BTN, lambda e: self.clear_search())
        self.search.Bind(wx.EVT_TEXT_ENTER, lambda e: self.search_open())
        self.search.Bind(wx.EVT_KEY_DOWN, self.on_search_key)
        self.side = Splitter(self.side_box)
        self.folder_choice = wx.Choice(self.side_box)          # Telegram's chat folders
        self.folder_choice.SetToolTip(_("Chat folder"))
        self.folder_choice.Bind(wx.EVT_CHOICE, lambda e: self.render_sidebar())
        self.folder_choice.Hide()
        sb = wx.BoxSizer(wx.VERTICAL)
        sb.Add(self.folder_choice, 0, wx.EXPAND | wx.LEFT | wx.RIGHT | wx.TOP, self.FromDIP(4))
        sb.Add(self.search, 0, wx.EXPAND | wx.ALL, self.FromDIP(4))
        sb.Add(self.side, 1, wx.EXPAND)
        self.side_box.SetSizer(sb)
        self.side.SetSashGravity(0.5)
        self.side.SetMinimumPaneSize(self.FromDIP(60))
        self.friends = ChatList(self.side, self, _("Friends"))
        self.groups = ChatList(self.side, self, _("Groups"))
        self.side.SplitHorizontally(self.friends, self.groups, 0)     # 0 = exactly half
        self.sidebar_pending = False

        self.inner = Splitter(self.splitter)      # shows the chat or a media tab
        self.right = wx.Panel(self.inner)
        self.media = MediaPanel(self.inner, self)
        self.media.Hide()
        self.mappanel = MapPanel(self.inner, self)
        self.mappanel.Hide()
        self.allowed_reactions = {}
        self.output = WebOutput(self.right, self)     # header and messages, one web page
        self.hover = self.output.hover          # reaction bar, drawn in the page
        rs = wx.BoxSizer(wx.VERTICAL)
        rs.Add(self.output, 1, wx.EXPAND)
        self.right.SetSizer(rs)
        self.right.Bind(wx.EVT_SIZE, self.on_right_size)
        self.inner.Initialize(self.right)
        self.split_sidebar()

        self.tabbar = TabBar(self.root, self)
        self.strip = Strip(self.root, self.cancel_context)
        self.playerbar = PlayerStrip(self.root, self)
        self.nick_btn = flat_button(self.root, self.me_name, _("Your name on Telegram (click to change)"))
        self.nick_btn.Bind(wx.EVT_BUTTON, lambda e: self.change_name())
        self.input_box = wx.Panel(self.root)
        self.speller = SpellChecker()             # Windows spell checking (local)
        self.input = ChatInput(self.input_box, self)  # Enter sends, Shift+Enter = new line
        ib = wx.BoxSizer(wx.VERTICAL)
        ib.Add(self.input, 1, wx.EXPAND | wx.ALL, self.FromDIP(4))
        self.input_box.SetSizer(ib)
        self.input.Bind(wx.EVT_KEY_DOWN, self.on_key)
        self.input.Bind(wx.EVT_TEXT, self.on_input_text)
        self.attach_btn = flat_button(self.root, _("Attach…"),
                                      _("Send a file or image (Ctrl+U) – you can also drag or paste"))
        self.attach_btn.Bind(wx.EVT_BUTTON, lambda e: self.choose_files())
        self.sticker_btn = flat_button(self.root, "☺", _("Emoji, sticker or GIF (Ctrl+E)"))
        self.sticker_btn.Bind(wx.EVT_BUTTON, lambda e: self.pick_sticker())
        self.rec_btn = flat_button(self.root, _("● Voice"), _("Record a voice message; click again to send (Ctrl+R)"))
        self.rec_btn.Bind(wx.EVT_BUTTON, lambda e: self.toggle_record())

        inrow = wx.BoxSizer(wx.HORIZONTAL)
        inrow.Add(self.nick_btn, 0, wx.EXPAND | wx.RIGHT, self.FromDIP(4))
        inrow.Add(self.input_box, 1, wx.EXPAND)
        inrow.Add(self.sticker_btn, 0, wx.EXPAND | wx.LEFT, self.FromDIP(4))
        inrow.Add(self.rec_btn, 0, wx.EXPAND | wx.LEFT, self.FromDIP(4))
        inrow.Add(self.attach_btn, 0, wx.EXPAND | wx.LEFT, self.FromDIP(4))

        vs = wx.BoxSizer(wx.VERTICAL)
        vs.Add(self.splitter, 1, wx.EXPAND)
        vs.Add(self.tabbar, 0, wx.EXPAND)
        vs.Add(self.playerbar, 0, wx.EXPAND)
        vs.Add(self.strip, 0, wx.EXPAND)
        vs.Add(inrow, 0, wx.EXPAND | wx.ALL, self.FromDIP(3))
        self.root.SetSizer(vs)
        for w in (self.output, self.input, self.root):
            w.SetDropTarget(Dropper(self))
        self.bind_wheel(self)                        # Shift+wheel: tabs, Ctrl+wheel: text size

    def open_log(self):
        """Help › Open log file: handy for reporting errors."""
        path = applog.PATH or os.path.join(APPDIR, "multizilla.log")
        if not os.path.exists(path):
            wx.MessageBox(_("There is no log file yet ({path}).").format(path=path), APP, wx.OK | wx.ICON_INFORMATION, self)
            return
        sys.stdout.flush()
        open_path(path)

    # ------------------------------------------------------------ other
    def on_prefs(self, _evt, page=None):
        """Preferences; page: "accounts", "tg" or "dc" to start on another page than General."""
        action = None
        with PrefsDialog(self, self.cfg, page) as dlg:
            self.scale_dialog(dlg)
            if dlg.ShowModal() == wx.ID_OK:
                language = self.cfg["language"]
                dlg.apply(self.cfg)
                self.prefs_changed()
                self.language_changed(language)
                action = dlg.action
        if action is not None:                   # an account button: only now its own window
            wx.CallAfter(action)

    def language_changed(self, before):
        """Another language was chosen: it only applies after a restart (menus and windows are already built)."""
        if self.cfg["language"] == before or i18n.resolve(self.cfg["language"]) == i18n.current:
            return
        if wx.MessageBox(_("The new language is used after a restart of {app}. Restart now?").format(app=APP),
                         APP, wx.YES_NO | wx.ICON_QUESTION, self) == wx.YES:
            self.restart()

    def restart(self):
        """Start MultiZilla again (same program, same arguments), after quitting."""
        if getattr(sys, "frozen", False):
            self.restart_args = [sys.executable] + sys.argv[1:]
        elif os.path.basename(sys.argv[0]) == "__main__.py":
            self.restart_args = [sys.executable, "-m", "multizilla"] + sys.argv[1:]
        else:
            self.restart_args = [sys.executable] + sys.argv
        self.quit()

    def prefs_changed(self):
        """After Preferences or the wizard: update everything that depends on the settings."""
        self.mi_time.Check(self.cfg["show_time"])
        self.emoji_items[self.cfg["emoji_style"]].Check()
        set_emoji_style(self.cfg["emoji_style"])
        self.set_scheme(self.cfg["scheme"])
        self.input.spellcheck()
        self.set_tray(self.cfg["tray"])
        self.cfg.save()

    def run_wizard(self):
        wiz = SettingsWizard(self, self.cfg)
        before = self.wanted_networks()
        try:
            if wiz.run():
                language = self.cfg["language"]
                wiz.apply(self.cfg)
                self.prefs_changed()
                self.language_changed(language)
        finally:
            wiz.Destroy()
        self.start_new_networks(before)

    def start_new_networks(self, before):
        """A network newly ticked in the wizard (run later from the menu) starts right away;
        at the first start connect() starts them all."""
        if self.backend is None or self.backend.is_demo or not hasattr(self.backend, "has"):
            return
        added = self.wanted_networks() - before
        if "dc" in added and not self.backend.has("dc"):
            self.add_discord(read_token())
        if "tg" in added and not self.backend.has("tg"):
            self.add_info(None, _("Log in to Telegram via MultiZilla › Accounts… › Telegram › Connect / log in…."),
                          show=True)

    def first_start(self):
        """First time (no config.json yet): the wizard first, then connect."""
        if self.cfg.is_new and not self.demo_requested:
            self.run_wizard()
            self.cfg.save()
        self.connect()

    def on_about(self, _evt):
        mode = _("demo mode") if self.backend and self.backend.is_demo else "Telethon (MTProto)"
        if self.backend and getattr(self.backend, "has", lambda n: False)("dc"):
            mode += " · Discord (web)"
        wx.MessageBox(_("{app} {version}\n\nTelegram client in the style of ChatZilla.\n"
                        "wxPython {wx} · {mode}\n\n"
                        "Settings and session: {folder}").format(app=APP, version=VERSION, wx=wx.version(), mode=mode,
                                                                 folder=APPDIR_HINT),
                      _("About {app}").format(app=APP),
                      wx.OK | wx.ICON_INFORMATION, self)

    def on_close(self, e):
        r = self.GetRect()
        if self.IsShown() and not self.IsIconized() and not self.IsMaximized():
            self.cfg["window"] = [r.x, r.y, r.width, r.height]
        self.save_open_chats()
        if self.view.chat and self.editing is None:          # draft to Telegram (other devices)
            self.view.draft = self.input.GetValue()
            self.sync_draft(self.view)
        if self.tray and self.cfg["close_to_tray"] and not self.quitting and e.CanVeto():
            e.Veto()                             # don't quit, only hide
            self.Hide()
            return
        self.Hide()                              # gone at once; closing the connection happens behind it
        if self.tray:
            self.tray.RemoveIcon()
            self.tray.Destroy()                  # otherwise the process keeps running
            self.tray = None
        if not (self.backend and self.backend.is_demo):     # the demo must not overwrite real settings
            try:
                self.cfg.save()
            except OSError:
                pass
        self.player.stop()
        self.typing_timer.Stop()
        for note in self.notes:               # pending notifications would otherwise keep the process alive
            try:
                note.Close()
            except Exception:
                pass
        self.notes, self.note_chats = [], {}
        if self.geocoder:
            self.geocoder.stop()
        if self.backend:
            self.backend.shutdown()
        e.Skip()


def main():
    applog.setup(APPDIR, APP, VERSION)  # everything that goes to the console also goes to multizilla.log
    try:   # sharp rendering on high-DPI screens (Windows; elsewhere the system handles it)
        import ctypes
        ctypes.windll.shcore.SetProcessDpiAwareness(2)
    except Exception:
        pass
    try:   # own taskbar button with its own icon, separate from python(w).exe
        import ctypes
        ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID("itsafeature.org.MultiZilla")
    except Exception:
        pass
    args = sys.argv[1:]
    app = wx.App()
    wx.Log.SetActiveTarget(wx.LogStderr())     # wx's own errors to the log file (no console with .pyw)
    app.SetAppName("MultiZilla-demo" if "--demo" in args else "MultiZilla")
    setup_webview_env(demo="--demo" in args)     # own web engine folder per process (webout.py)
    cfg = Config()
    lang = args[args.index("--lang") + 1] if "--lang" in args else cfg["language"]
    i18n.setup(lang)                    # before the first window: everything appears in that language
    if cfg["scheme"] == "Donker" and hasattr(app, "MSWEnableDarkMode"):
        app.MSWEnableDarkMode()
    frame = MainFrame(demo="--demo" in args)
    frame.Show()
    if "--screenshot" in args:          # development aid: captures only our own window
        _screenshot(frame, args)
    app.MainLoop()
    restart = getattr(frame, "restart_args", None)
    if restart:                         # Preferences › Language: restart in the new language
        import subprocess
        subprocess.Popen(restart, close_fds=True)
    # Settings and the Telegram session have been saved at this point. Don't wait for
    # background work (thumbnails, downloads): Python would otherwise let it finish first.
    sys.stdout.flush()
    sys.stderr.flush()
    os._exit(0)


def _screenshot(frame, args):
    import ctypes
    path = args[args.index("--screenshot") + 1]
    view = int(args[args.index("--view") + 1]) if "--view" in args else None
    if "--scheme" in args:
        wx.CallLater(500, frame.set_scheme, args[args.index("--scheme") + 1])
    if view is not None:
        wx.CallLater(1200, frame.switch_to, view)
    for i, a in enumerate(args):
        if a == "--cmd":
            wx.CallLater(1500 + i * 10, frame.command, args[i + 1])

    def shot():
        w, h = frame.GetSize()
        bmp = wx.Bitmap(w, h)
        mdc = wx.MemoryDC(bmp)
        pw = ctypes.windll.user32.PrintWindow
        pw.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint]
        try:
            pw(frame.GetHandle(), mdc.GetHandle(), 2)
            mdc.SelectObject(wx.NullBitmap)
            bmp.SaveFile(path, wx.BITMAP_TYPE_PNG)
        finally:
            frame.quitting = True             # even if "close to the system tray" is on
            frame.Close()
    wx.CallLater(int(args[args.index("--delay") + 1]) if "--delay" in args else 2600, shot)
