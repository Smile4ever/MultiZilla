"""Screenshots for the documentation (docs/screenshots/), made in demo mode: fictional chats,
no account. Each scene runs in its own MultiZilla process.

    python tools/screenshots.py                 # all scenes, English interface
    python tools/screenshots.py chat dark       # only these scenes
    python tools/screenshots.py --lang nl       # Dutch interface (also the Windows dialogs)
"""
import argparse
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "docs", "screenshots")
SIZE = (1100, 720)          # window size in DIP

# scene: (what it shows, seconds to wait before the picture)
SCENES = {
    "chat": ("group chat with header, photo album, video and bot buttons", 4),
    "dark": ("the same in the dark colour scheme", 4),
    "private": ("private chat with voice messages", 4),
    "hover": ("action bar when you point at a message", 5),
    "viewer": ("photo in the viewer", 5),
    "shared": ("shared media of a group", 5),
    "map": ("friends map (needs internet for the map tiles)", 9),
    "picker": ("emoji, stickers and GIFs (dialog)", 4),
    "prefs": ("preferences (dialog)", 4),
    "open": ("open a chat with Ctrl+O (dialog)", 4),
    "accounts": ("preferences › accounts: overview (dialog)", 4),
    "accounts-tg": ("preferences › accounts › Telegram (dialog)", 4),
    "accounts-dc": ("preferences › accounts › Discord (dialog)", 4),
    "addaccount": ("add a Telegram account: phone number (dialog)", 4),
    "addaccount-code": ("add a Telegram account: code (dialog)", 4),
    "wizard-networks": ("settings wizard: which networks (dialog)", 4),
}
DIALOGS = {"picker": "pick_sticker", "prefs": "on_prefs", "open": "pick_chat",
           "accounts": "account_center", "accounts-tg": "account_center", "accounts-dc": "account_center"}


def scene(name, path, lang):
    """Runs inside the MultiZilla process."""
    import ctypes
    import wx
    sys.path.insert(0, ROOT)
    from multizilla import ui
    from multizilla.i18n import _ as _t

    def shot(frame):
        dlg = next((w for w in wx.GetTopLevelWindows() if isinstance(w, wx.Dialog) and w.IsShown()), None)
        win = dlg or frame                         # a dialog scene: only the dialog
        w, h = win.GetSize()
        bmp = wx.Bitmap(w, h)
        mdc = wx.MemoryDC(bmp)
        if sys.platform == "win32":                # with the web views in it
            pw = ctypes.windll.user32.PrintWindow
            pw.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint]
            pw(win.GetHandle(), mdc.GetHandle(), 2)
        else:
            mdc.Blit(0, 0, w, h, wx.WindowDC(win), 0, 0)
        mdc.SelectObject(wx.NullBitmap)
        bmp.SaveFile(path, wx.BITMAP_TYPE_PNG)
        if dlg:
            dlg.EndModal(wx.ID_CANCEL)
            wx.CallAfter(close, frame)
        else:
            close(frame)

    def close(frame):
        frame.quitting = True
        frame.Close()
        wx.CallLater(5000, os._exit, 0)            # the picture is saved; never hang here

    if name == "dark":                             # from the start: also dark menus and scroll bars
        class DarkConfig(ui.Config):
            def __init__(self, *a, **kw):
                super().__init__(*a, **kw)
                self["scheme"] = "Donker"          # the scheme's name in the settings
        ui.Config = DarkConfig

    def first_with(v, kind):
        return next(m for m in v.msgs if m.media and m.media.kind == kind)

    def go(frame):
        wx.CallLater(SCENES[name][1] * 1000, shot, frame)   # first: also if the scene fails
        frame.SetSize(frame.FromDIP(wx.Size(*SIZE)))
        frame.Center()
        frame.Raise()
        if name in ("chat", "dark", "hover", "viewer", "shared") or name in DIALOGS:
            frame.open_chat(frame.chats[-102], focus=True)
        elif name == "private":
            frame.open_chat(frame.chats[201], focus=True)
        elif name == "map":
            frame.open_map()

        def then():
            v = frame.view
            if name == "viewer":
                frame.open_media_tab(v, first_with(v, "photo"))
            elif name == "shared":
                frame.open_shared(frame.chats[-102])
            elif name in ("chat", "dark"):         # a bit up: photos, poll and video together
                frame.output.run("SE().scrollTop = SE().scrollHeight - SE().clientHeight - 420")
            elif name == "wizard-networks":
                from multizilla.wizard import SettingsWizard

                def wizard():
                    wiz = SettingsWizard(frame, frame.cfg)
                    wx.CallLater(300, wiz.ShowPage, wiz.pages[1])
                    wiz.run()
                    wiz.Destroy()
                wx.CallAfter(wizard)
            elif name.startswith("addaccount"):    # the window only: no real login
                from multizilla.tg_login import AddTelegramAccount

                def show():
                    dlg = AddTelegramAccount(frame, 1, "0" * 32)
                    frame.scale_dialog(dlg)
                    dlg.phone_in.SetValue("+32 470 12 34 56")
                    if name == "addaccount-code":
                        dlg.set_text(dlg.code_intro, _t("Telegram sent a code to the Telegram app on your other "
                                                        "devices (a message from “Telegram”), for {phone}.")
                                     .format(phone="+32470123456"))
                        dlg.code_in.SetValue("1234")
                        dlg.go(1)
                        dlg.set_error(dlg.code_err, _t("That code is not right. Check it and try again."))
                    dlg.ShowModal()
                    dlg.Destroy()
                wx.CallAfter(show)
            elif name in DIALOGS:                  # modal: the timer for shot() still runs
                fn = getattr(frame, DIALOGS[name])
                if name == "prefs":
                    wx.CallAfter(fn, None)
                elif name in ("accounts-tg", "accounts-dc"):
                    wx.CallAfter(fn, name[-2:])
                else:
                    wx.CallAfter(fn)
            elif name == "hover":
                ow = frame.output
                ow.scroll_bottom()
                r = ow.GetScreenRect()
                sim = wx.UIActionSimulator()
                x, y = r.x + r.width // 2, r.y + r.height - frame.FromDIP(95)
                wx.CallLater(400, sim.MouseMove, x, y)
                wx.CallLater(600, sim.MouseMove, x + 3, y + 2)
        wx.CallLater(1200, then)

    ui._screenshot = lambda frame, args: wx.CallLater(1000, go, frame)
    sys.argv = ["multizilla", "--demo", "--lang", lang, "--screenshot", path]
    ui.main()


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scenes", nargs="*", choices=[[]] + list(SCENES), metavar="scene",
                    help="one or more of: " + ", ".join(SCENES))
    ap.add_argument("--lang", default="en")
    ap.add_argument("--run", help=argparse.SUPPRESS)      # internal: one scene in this process
    ap.add_argument("--out", help=argparse.SUPPRESS)
    a = ap.parse_args()
    if a.run:
        scene(a.run, a.out, a.lang)
        return
    os.makedirs(OUT, exist_ok=True)
    for name in a.scenes or SCENES:
        path = os.path.join(OUT, f"{name}.png")
        print(f"{name}: {SCENES[name][0]}")
        try:
            subprocess.run([sys.executable, os.path.abspath(__file__), "--run", name, "--out", path,
                            "--lang", a.lang], timeout=120)
        except subprocess.TimeoutExpired:
            print(f"{name}: no picture (timed out)")
    print(f"-> {OUT}")


if __name__ == "__main__":
    main()
