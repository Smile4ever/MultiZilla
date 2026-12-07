"""Discord without the discord library: text format, which network a chat is, the router."""
import unittest
from unittest import mock

from multizilla import dcformat, i18n
from multizilla.backend_multi import MultiBackend
from multizilla.networks import is_discord, network_of

TG_USER, TG_CHANNEL, DC_ID = 123456789, -1001234567890, 1180000000000000000


class NetworkTest(unittest.TestCase):
    def test_sizes(self):
        self.assertEqual(network_of(TG_USER), "tg")
        self.assertEqual(network_of(TG_CHANNEL), "tg")
        self.assertEqual(network_of(-101), "tg")          # demo
        self.assertEqual(network_of(DC_ID), "dc")
        self.assertFalse(is_discord(None))
        self.assertFalse(is_discord("abc"))


class FormatTest(unittest.TestCase):
    def setUp(self):
        i18n.setup("en")

    def test_styles_and_mentions(self):
        out = dcformat.to_html("**hi <@1>** and _it_ ~~no~~", {1: "Jan"})
        self.assertEqual(out, "<b>hi <b>@Jan</b></b> and <i>it</i> <s>no</s>")

    def test_links_are_not_styled(self):
        out = dcformat.to_html("see https://a.com/x_y_z_ now")
        self.assertIn('<a href="https://a.com/x_y_z_">https://a.com/x_y_z_</a>', out)
        self.assertNotIn("<i>", out)

    def test_masked_link_and_escaping(self):
        out = dcformat.to_html("[docs](https://d.org) <b>")
        self.assertEqual(out, '<a href="https://d.org">docs</a> &lt;b&gt;')

    def test_code_is_literal(self):
        self.assertEqual(dcformat.to_html("`**x**`"), "<code>**x**</code>")
        self.assertEqual(dcformat.to_html("```py\na < b\n```"), "<pre>a &lt; b</pre>")

    def test_plain(self):
        self.assertEqual(dcformat.plain("hey <@1> in <#2>", {1: "Jan"}, {2: "general"}), "hey @Jan in #general")
        self.assertEqual(dcformat.plain("<:blob:99>"), ":blob:")

    def test_waveform(self):
        wf = dcformat.waveform(bytes(range(0, 256, 2)), 16)
        self.assertEqual(len(wf), 16)
        self.assertEqual(max(wf), 31)
        self.assertIsNone(dcformat.waveform(None))


class FakePart:
    def __init__(self, chats=None):
        self.calls = []
        self.chats = chats or {}

    def open_chat(self, chat_id, cb):
        self.calls.append(("open_chat", chat_id))

    def sent_times(self, ids, days, each, done):
        self.calls.append(("sent_times", tuple(ids)))
        done()


class RouterTest(unittest.TestCase):
    def setUp(self):
        self.ui = mock.Mock()
        self.multi = MultiBackend(self.ui)
        self.tg = self.multi.add("tg", lambda ui: FakePart())
        self.dc = self.multi.add("dc", lambda ui: FakePart())

    def test_routes_by_chat_id(self):
        self.multi.open_chat(TG_USER, None)
        self.multi.open_chat(DC_ID, None)
        self.assertEqual(self.tg.calls, [("open_chat", TG_USER)])
        self.assertEqual(self.dc.calls, [("open_chat", DC_ID)])

    def test_missing_feature_is_an_error(self):
        self.multi.send_poll(DC_ID, "q", ["a", "b"], None)
        self.ui.on_error.assert_called_once()

    def test_account_calls_go_to_telegram(self):
        self.multi.profile(lambda r: None)                  # FakePart has no profile: error, not a crash
        self.ui.on_error.assert_called_once()

    def test_sent_times_split_and_done_once(self):
        done = mock.Mock()
        self.multi.sent_times([TG_USER, DC_ID, 42], 14, None, done)
        self.assertEqual(self.tg.calls, [("sent_times", (TG_USER, 42))])
        self.assertEqual(self.dc.calls, [("sent_times", (DC_ID,))])
        done.assert_called_once()

    def test_forward_between_networks_is_refused(self):
        self.multi.forward(TG_USER, [1], DC_ID, None)
        self.ui.on_error.assert_called_once()


if __name__ == "__main__":
    unittest.main()
