"""Tests for the parts without a window. Run with:  python -m unittest discover tests"""
import datetime as dt
import os
import tempfile
import unittest
from unittest import mock

from multizilla import cmdparse, config, export, i18n, osutil
from multizilla.model import Msg, View


def _d(day, h, m=0):
    return dt.datetime(2026, 12, day, h, m).astimezone()


class ExportTest(unittest.TestCase):
    ROWS = [(_d(5, 20, 14), "msg", "Anna", "Hello", "", ""),
            (_d(5, 20, 15), "info", "", "message from MultiZilla", "", ""),
            (_d(6, 8, 2), "msg", "Tom", "line 1\nline 2", "Photo", "Lien"),
            (_d(6, 8, 3), "service", "Tom", "Tom left the group", "", "")]

    def tearDown(self):
        i18n.setup("en")

    def test_log_layout(self):
        i18n.setup("en")
        lines = export.format_log("Family", self.ROWS).split("\r\n")
        self.assertEqual(lines[0], "Conversation: Family")
        self.assertIn("3 messages", lines[1])                    # info doesn't count
        self.assertIn("--- Saturday 5 December 2026 ---", lines)
        self.assertIn("[20:14] <Anna> Hello", lines)
        self.assertNotIn("message from MultiZilla", "\n".join(lines))
        self.assertIn("[08:02] <Tom> (forwarded from Lien) [Photo] line 1", lines)
        self.assertIn("        line 2", lines)                     # continuation line indented
        self.assertIn("[08:03] * Tom left the group", lines)

    def test_log_layout_dutch(self):
        self.assertEqual(i18n.setup("nl"), "nl")
        lines = export.format_log("Family", self.ROWS).split("\r\n")
        self.assertEqual(lines[0], "Gesprek: Family")
        self.assertIn("3 berichten", lines[1])
        self.assertIn("--- zaterdag 5 december 2026 ---", lines)
        self.assertIn("[08:02] <Tom> (doorgestuurd van Lien) [Photo] line 1", lines)

    def test_safe_filename(self):
        name = export.safe_filename('a/b:c*d?"e"<f>|')
        self.assertTrue(name.endswith(".txt"))
        for ch in '/\\:*?"<>|':
            self.assertNotIn(ch, name)
        self.assertTrue(export.safe_filename("...").startswith("conversation"))


class I18nTest(unittest.TestCase):
    def tearDown(self):
        i18n.setup("en")

    def test_fallback_to_english(self):
        self.assertEqual(i18n.setup("xx"), "en")           # no translation: English
        self.assertEqual(i18n._("Photo"), "Photo")
        self.assertEqual(i18n.fmt_number(2.5), "2.5")

    def test_dutch(self):
        self.assertEqual(i18n.setup("nl_BE"), "nl")        # region falls back to the language
        self.assertEqual(i18n._("Photo"), "Foto")
        self.assertEqual(i18n.ngettext("(+{n} exception)", "(+{n} exceptions)", 1), "(+{n} uitzondering)")
        self.assertEqual(i18n.ngettext("(+{n} exception)", "(+{n} exceptions)", 2), "(+{n} uitzonderingen)")
        self.assertEqual(i18n.fmt_number(2.5), "2,5")
        self.assertEqual(i18n.fmt_int(12345), "12.345")
        self.assertIn("nl", i18n.available())


class KeyfileTest(unittest.TestCase):
    def check(self, content):
        with tempfile.TemporaryDirectory() as d:
            p = os.path.join(d, "telegram.config")
            with open(p, "w", encoding="utf-8") as f:
                f.write(content)
            with mock.patch.object(config, "KEYFILES", [p]):
                return config.read_keyfile()

    def test_formats(self):
        h = "0123456789abcdef0123456789abcdef"
        for content in (f"api_id 12345\napi_hash {h}\n", f"API_ID=12345\napi_hash: '{h}'\n",
                        f"# key\napi_id: \"12345\"\napi_hash = {h}  # comment\n"):
            res = self.check(content)
            self.assertIsNotNone(res, content)
            self.assertEqual(res[1:], (12345, h))

    def test_invalid(self):
        self.assertIsNone(self.check("api_id abc\napi_hash short\n"))


class ModelTest(unittest.TestCase):
    def test_prepend_and_ids(self):
        v = View()
        for i in (10, 11, 12):
            v.add(Msg(id=i, date=_d(6, 9, i)))
        new = v.prepend([Msg(id=8, date=_d(6, 8)), Msg(id=9, date=_d(6, 8, 30)), Msg(id=10, date=_d(6, 9, 10))])
        self.assertEqual([m.id for m in new], [8, 9])               # 10 already existed
        self.assertEqual([m.id for m in v.msgs], [8, 9, 10, 11, 12])
        self.assertEqual((v.oldest_id(), v.newest_id()), (8, 12))


class OsutilTest(unittest.TestCase):
    def test_risky(self):
        for name in ("factuur.pdf.exe", "x.BAT", "run.sh", "App.app", "setup.msi", "a.js"):
            self.assertTrue(osutil.is_risky(name), name)
        for name in ("foto.jpg", "brief.pdf", "lied.mp3", "notities.txt", "exe.png"):
            self.assertFalse(osutil.is_risky(name), name)

    def test_data_dirs(self):
        home = os.path.expanduser("~")
        with mock.patch.object(osutil, "IS_WIN", False), mock.patch.object(osutil, "IS_MAC", True):
            app, cache = osutil.data_dirs("X")
            self.assertEqual(app, os.path.join(home, "Library", "Application Support", "X"))
            self.assertEqual(cache, os.path.join(home, "Library", "Caches", "X"))
        with mock.patch.object(osutil, "IS_WIN", False), mock.patch.object(osutil, "IS_MAC", False), \
                mock.patch.dict(os.environ, {"XDG_CONFIG_HOME": "/cfg", "XDG_CACHE_HOME": "/cch"}):
            self.assertEqual(osutil.data_dirs("X"), (os.path.join("/cfg", "X"), os.path.join("/cch", "X")))
        with mock.patch.object(osutil, "IS_WIN", True), \
                mock.patch.dict(os.environ, {"APPDATA": "/ad", "LOCALAPPDATA": "/lad"}):
            self.assertEqual(osutil.data_dirs("X"), (os.path.join("/ad", "X"), os.path.join("/lad", "X", "cache")))


class RenderTest(unittest.TestCase):
    def test_view_and_flash(self):
        from multizilla.render import SCHEMES, render_view
        from multizilla.model import ChatInfo
        v = View(ChatInfo(1, "Test", "private"))
        v.loaded, v.has_older = True, False
        v.add(Msg(id=5, chat_id=1, nick="Anna", html_text="hello &lt;b&gt;", plain="hello <b>"))
        s = SCHEMES["Standaard"]
        html = render_view(v, s, True)
        self.assertIn('name="m5"', html)
        self.assertIn("hello &lt;b&gt;", html)                       # text stays escaped
        self.assertNotIn(s["hilite"], html)
        v.flash_id = 5
        self.assertIn(s["hilite"], render_view(v, s, True))


class CmdParseTest(unittest.TestCase):
    NOW = dt.datetime(2026, 12, 6, 14, 0).astimezone()

    def test_duration(self):
        self.assertEqual(cmdparse.parse_duration("30m"), 1800)
        self.assertEqual(cmdparse.parse_duration("8h"), 8 * 3600)
        self.assertEqual(cmdparse.parse_duration("2d"), 2 * 86400)
        self.assertEqual(cmdparse.parse_duration("15"), 900)
        self.assertIsNone(cmdparse.parse_duration("always"))
        with self.assertRaises(ValueError):
            cmdparse.parse_duration("sometimes")

    def test_duration_dutch(self):                    # Dutch units are accepted too
        self.assertEqual(cmdparse.parse_duration("8u"), 8 * 3600)
        self.assertEqual(cmdparse.parse_duration("3 dagen"), 3 * 86400)
        self.assertIsNone(cmdparse.parse_duration("altijd"))

    def test_when(self):
        w, rest = cmdparse.parse_when("18:30 Dinner is ready", self.NOW)
        self.assertEqual((w.day, w.hour, w.minute, rest), (6, 18, 30, "Dinner is ready"))
        w, _ = cmdparse.parse_when("9:00 early", self.NOW)                 # already past: tomorrow
        self.assertEqual((w.day, w.hour), (7, 9))
        w, rest = cmdparse.parse_when("+30m hello", self.NOW)
        self.assertEqual((w - self.NOW).total_seconds(), 1800)
        w, _ = cmdparse.parse_when("tomorrow 8h text", self.NOW)
        self.assertEqual((w.day, w.hour), (7, 8))
        w, _ = cmdparse.parse_when("morgen 8u tekst", self.NOW)            # Dutch is accepted too
        self.assertEqual((w.day, w.hour), (7, 8))
        w, _ = cmdparse.parse_when("24/12 18:00 christmas", self.NOW)
        self.assertEqual((w.year, w.month, w.day), (2026, 12, 24))
        w, _ = cmdparse.parse_when("1/1 0:00 new year", self.NOW)          # past: next year
        self.assertEqual(w.year, 2027)
        with self.assertRaises(ValueError):
            cmdparse.parse_when("later something", self.NOW)

    def test_poll(self):
        q, opts, multi, correct, anon = cmdparse.parse_poll("Where? | Ghent | Bruges")
        self.assertEqual((q, opts, multi, correct, anon), ("Where?", ["Ghent", "Bruges"], False, None, True))
        q, opts, multi, correct, anon = cmdparse.parse_poll("-m -o What? | a | b | c")
        self.assertTrue(multi)
        self.assertFalse(anon)
        _, opts, _, correct, _ = cmdparse.parse_poll("2+2? | 3 | *4 | 5")
        self.assertEqual((opts, correct), (["3", "4", "5"], 1))
        for bad in ("No options", "Question | one", "-m Q | *a | b"):
            with self.assertRaises(ValueError):
                cmdparse.parse_poll(bad)

    def test_coords(self):
        self.assertEqual(cmdparse.parse_coords("51.05, 3.72"), (51.05, 3.72))
        self.assertEqual(cmdparse.parse_coords("51,05 3,72"), (51.05, 3.72))
        self.assertIsNone(cmdparse.parse_coords("Korenmarkt 1, Gent"))
        self.assertIsNone(cmdparse.parse_coords("120, 3"))

    def test_stalk_regex(self):
        self.assertIsNone(cmdparse.stalk_regex([]))
        rx = cmdparse.stalk_regex(["bike", "good morning"])
        self.assertTrue(rx.search("Who has my Bike?"))
        self.assertFalse(rx.search("we went biking"))
        self.assertTrue(rx.search("Good   morning everyone"))
        self.assertFalse(rx.search("goodmorning"))


class RenderOptionsTest(unittest.TestCase):
    def test_time_format(self):
        from multizilla import render
        d = _d(6, 14, 3)
        try:
            render.time_format = "uur"
            self.assertEqual(render.time_stamp(d), "14:03")
            render.time_format = "seconden"
            self.assertEqual(render.time_stamp(d), "14:03:00")
        finally:
            render.time_format = "datum"
        self.assertEqual(render.time_stamp(d), "06/12 14:03" if d.year == dt.date.today().year else "06/12/26 14:03")

    def test_same_sender(self):
        from multizilla.render import same_sender
        a = Msg(1, 1, _d(6, 14, 0), "Anna", "hoi", sender_id=5)
        b = Msg(2, 1, _d(6, 14, 3), "Anna", "nog iets", sender_id=5)
        c = Msg(3, 1, _d(6, 14, 30), "Anna", "later", sender_id=5)
        d = Msg(4, 1, _d(6, 14, 31), "Tom", "ik", sender_id=6)
        self.assertTrue(same_sender(a, b))
        self.assertFalse(same_sender(b, c))      # more than 5 minutes later
        self.assertFalse(same_sender(c, d))      # another sender
        self.assertFalse(same_sender(None, a))

    def test_sharp_size(self):
        from multizilla.mediautil import sharp_size
        self.assertEqual(sharp_size(24, 18), 24)
        self.assertEqual(sharp_size(24, 27), 24)
        self.assertEqual(sharp_size(24, 45), 48)
        self.assertEqual(sharp_size(24, 14), 14)


class MergeTest(unittest.TestCase):
    def _photo(self, **kw):
        from multizilla.model import Media
        md = Media("photo", "Photo")
        md.__dict__.update(kw)
        return md

    def test_reaction_keeps_loaded_message(self):
        v = View()
        old = Msg(7, 1, _d(6, 14), "Anna", "look", media=self._photo(thumb="t.jpg", w=200, h=150, path="photo.jpg"))
        v.add(old)
        # as Telegram sends it again: same message, thumbnail not loaded yet, now with a reaction
        new = Msg(7, 1, _d(6, 14), "Anna", "look", media=self._photo(), reactions=[("👍", 1, True, ["Alex"])])
        before, kept = v.merge(new)
        self.assertIs(kept, old)
        self.assertEqual(before.reactions, [])
        self.assertEqual(old.reactions, [("👍", 1, True, ["Alex"])])
        self.assertEqual((old.media.thumb, old.media.w, old.media.path), ("t.jpg", 200, "photo.jpg"))

    def test_edit_keeps_media_state(self):
        v = View()
        v.add(Msg(8, 1, _d(6, 14), "Anna", "old", media=self._photo(thumb="t.jpg", w=200, h=150, path="photo.jpg")))
        new = Msg(8, 1, _d(6, 14), "Anna", "new", edited=True, media=self._photo())
        _, kept = v.merge(new)
        self.assertIs(kept, new)
        self.assertEqual(v.by_id[8].html, "new")
        self.assertEqual((kept.media.thumb, kept.media.path), ("t.jpg", "photo.jpg"))


class ReadElsewhereTest(unittest.TestCase):
    """Messages read on another device (phone, web): counters and the "new messages" line."""

    def view(self):
        v = View()
        v.loaded = True
        for i in range(1, 6):            # 1, 2 mine; 3, 4, 5 from Anna
            v.add(Msg(id=i, chat_id=1, date=_d(6, 14, i), nick="Anna", plain=f"m{i}", out=i <= 2))
        v.unread, v.activity, v.new_from = 3, 3, 3
        return v

    def test_all_read(self):
        v = self.view()
        self.assertEqual(v.read_elsewhere(5), 0)
        self.assertEqual((v.unread, v.activity, v.new_from), (0, 0, None))

    def test_partly_read(self):
        v = self.view()
        self.assertEqual(v.read_elsewhere(3), 2)          # 4 and 5 are still unread
        self.assertEqual((v.unread, v.activity, v.new_from), (2, 3, 4))

    def test_older_read_changes_nothing(self):
        v = self.view()
        self.assertEqual(v.read_elsewhere(2), 3)
        self.assertEqual(v.new_from, 3)

    def test_not_loaded_uses_telegram_count(self):
        v = View()
        v.unread, v.new_count = 7, 7                      # opened at start-up, messages not loaded yet
        self.assertEqual(v.read_elsewhere(100, still_unread=2), 2)
        self.assertEqual((v.unread, v.new_count), (2, 2))
        self.assertEqual(v.read_elsewhere(120, still_unread=0), 0)


class MediaSizeTest(unittest.TestCase):
    """Inline images: display size from the box, text/DPI factor and window limits."""

    def test_photo_box_and_scale(self):
        from multizilla.mediautil import media_size
        self.assertEqual(media_size("photo", 1280, 960, 1.0), (440, 330))
        self.assertEqual(media_size("photo", 1280, 960, 1.5), (660, 495))      # larger text / 150 % DPI
        self.assertEqual(media_size("photo", 960, 1280, 1.0), (300, 400))      # portrait: box height

    def test_limits_and_upscale(self):
        from multizilla.mediautil import media_size
        self.assertEqual(media_size("photo", 1280, 960, 1.0, max_w=300), (300, 225))
        self.assertEqual(media_size("photo", 1280, 1280, 1.0, max_h=200), (200, 200))
        self.assertEqual(media_size("photo", 200, 100, 1.0), (200, 100))      # small photo: not enlarged
        self.assertEqual(media_size("video", 320, 180, 1.0, upscale=2.0), (440, 248))

    def test_display_image_exact_size(self):
        from PIL import Image
        from multizilla import mediautil
        with tempfile.TemporaryDirectory() as d, mock.patch.object(mediautil, "CACHEDIR", d):
            src = os.path.join(d, "src.jpg")
            Image.new("RGB", (800, 600), (10, 120, 200)).save(src)
            out = mediautil.display_image(src, 400, 300, play=True, label="1:35")
            self.assertNotEqual(out, src)
            with Image.open(out) as im:
                self.assertEqual(im.size, (400, 300))
            self.assertEqual(mediautil.display_image(src, 800, 600), src)    # nothing to change


class StreamerTest(unittest.TestCase):
    """The video stream serves byte ranges from a file that is still growing, and fetches
    pieces far beyond the download separately."""

    def test_ranges_while_downloading(self):
        import threading
        import time
        import urllib.request
        from multizilla import streamer
        data = bytes(range(256)) * 40000                       # about 10 MB
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "v.mp4")
            with open(path, "wb") as f:
                f.write(data[:100_000])
            fetched = []

            def fetch(offset):
                fetched.append(offset)
                return data[offset:offset + 300_000]
            url = streamer.register(("t", 1), len(data), "video/mp4", streamer.file_locator(lambda: path), fetch)

            def get(rng):
                req = urllib.request.Request(url, headers={"Range": rng})
                with urllib.request.urlopen(req, timeout=10) as r:
                    return r.status, r.headers["Content-Range"], r.read()

            def grow():                                        # the download goes on
                time.sleep(0.3)
                with open(path, "ab") as f:
                    f.write(data[100_000:200_000])
            threading.Thread(target=grow).start()
            st, cr, body = get("bytes=50000-149999")             # half on disk, half still coming
            self.assertEqual((st, cr), (206, f"bytes 50000-149999/{len(data)}"))
            self.assertEqual(body, data[50000:150000])
            self.assertEqual(fetched, [])
            st, cr, body = get(f"bytes={len(data) - 1000}-")      # the end: fetched, not waited for
            self.assertEqual(body, data[-1000:])
            self.assertEqual(fetched, [len(data) - 1000])


if __name__ == "__main__":
    unittest.main()
