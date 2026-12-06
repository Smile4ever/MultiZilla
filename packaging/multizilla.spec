# PyInstaller recipe for MultiZilla. Build (on the system you are building for):
#
#     pip install pyinstaller
#     pyinstaller packaging/multizilla.spec
#
# Result in dist/: on Windows a folder with MultiZilla.exe, on macOS MultiZilla.app,
# on Linux a folder with the program 'multizilla'. Personal files (telegram.config,
# sessions) never go in: only the multizilla/ folder with code and images.
import os
import sys

ROOT = os.path.abspath(os.path.join(SPECPATH, ".."))
PKG = os.path.join(ROOT, "multizilla")
ICON_WIN = os.path.join(PKG, "multizilla.ico")
ICON_MAC = os.path.join(ROOT, "packaging", "multizilla.icns")
with open(os.path.join(ROOT, "pyproject.toml"), encoding="utf-8") as f:
    VERSION = next(l.split('"')[1] for l in f if l.startswith("version ="))

datas = [
    (os.path.join(PKG, "multizilla.png"), "multizilla"),
    (os.path.join(PKG, "multizilla.ico"), "multizilla"),
    (os.path.join(PKG, "themes"), os.path.join("multizilla", "themes")),
    (os.path.join(PKG, "web"), os.path.join("multizilla", "web")),
    (os.path.join(PKG, "locale"), os.path.join("multizilla", "locale")),    # translations (.mo)
]

a = Analysis(
    [os.path.join(ROOT, "MultiZilla.pyw")],
    pathex=[ROOT],
    datas=datas,
    hiddenimports=["multizilla.inputctrl", "multizilla.inputctrl_portable", "multizilla.spellcheck",
                   "cryptg", "wx.html2", "wx.adv"],
    excludes=["tkinter"],
)
pyz = PYZ(a.pure)
exe = EXE(
    pyz, a.scripts, [],
    exclude_binaries=True,
    name="MultiZilla" if sys.platform != "linux" else "multizilla",
    console=False,
    icon=ICON_WIN if sys.platform == "win32" else None,
)
coll = COLLECT(exe, a.binaries, a.datas, name="MultiZilla")

if sys.platform == "darwin":
    app = BUNDLE(
        coll,
        name="MultiZilla.app",
        icon=ICON_MAC if os.path.exists(ICON_MAC) else None,
        bundle_identifier="org.itsafeature.multizilla",
        info_plist={
            "CFBundleName": "MultiZilla",
            "CFBundleDisplayName": "MultiZilla",
            "CFBundleShortVersionString": VERSION,
            "CFBundleVersion": VERSION,
            "NSHighResolutionCapable": True,
            "LSApplicationCategoryType": "public.app-category.social-networking",
            "LSMinimumSystemVersion": "11.0",
            "NSHumanReadableCopyright": "Geoffrey De Belie · GNU GPL v3 of later",
        },
    )
