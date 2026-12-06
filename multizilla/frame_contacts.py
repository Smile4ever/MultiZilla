"""Google Contacts and the friends map.

Part of MainFrame (see ui.py)."""

import urllib.parse

import wx

from . import contacts as contactlib
from .config import APP
from .model import View
from .i18n import _, ngettext


class ContactsMixin:
    # ------------------------------------------------- Google Contacts
    def load_contacts(self):
        if self.backend and self.backend.is_demo:
            from .backend_demo import demo_contacts
            self.contacts = demo_contacts()
        else:
            self.contacts = contactlib.load()
        self.rematch()

    def rematch(self):
        self.contact_of = contactlib.match(self.contacts, self.chats.values()) if self.contacts else {}

    def contact_header(self, v):
        """Data from Google Contacts in the header of a private chat: folded up to one line
        (nothing private like the address in view), a click unfolds all fields."""
        c = self.contact_of.get(v.chat.id) if v.chat and not v.shared_chat and not v.media_src else None
        if not c:
            return []
        cid = v.chat.id
        name = c.get("name") or v.chat.title
        if cid not in self.contact_open:
            return [[(_("Contact"), f"contact:{cid}:0:" + _("{name} – details").format(name=name))]]
        gurl = "https://contacts.google.com/search/" + urllib.parse.quote(name)
        lines = [[(_("Contact"), f"contact:{cid}:1:" + _("{name} – hide details").format(name=name)),
                  ("Google Contacts", f"href:{gurl}\t" + _("open"))]]
        for a in c.get("addresses", []):
            text = " ".join(a["text"].replace("\n", ", ").split())
            lab = _("Address") + (f" ({a['label']})" if a.get("label") else "")
            lines.append([(lab, f"map:{cid}:{text}")])
        line = []
        if c.get("phones"):
            line.append((_("Phone"), ", ".join(c["phones"])))
        for e in c.get("emails", []):
            line.append((_("Email"), f"href:mailto:{e}\t{e}"))
        if line:
            lines.append(line)
        line = []
        if c.get("birthday"):
            line.append((_("Birthday"), contactlib.pretty_birthday(c["birthday"])))
        if c.get("org"):
            line.append((_("Work"), c["org"]))
        if line:
            lines.append(line)
        if c.get("note"):
            lines.append([(_("Note"), " ".join(c["note"].split())[:300])])
        return lines

    def toggle_contact(self, chat_id):
        self.contact_open ^= {chat_id}
        self.render_header()

    def import_contacts(self):
        with wx.FileDialog(self, _("Import Google Contacts (export from contacts.google.com)"),
                           wildcard=_("Contacts (*.csv;*.vcf)|*.csv;*.vcf|All files (*.*)|*.*"),
                           style=wx.FD_OPEN | wx.FD_FILE_MUST_EXIST) as dlg:
            if dlg.ShowModal() != wx.ID_OK:
                return
            path = dlg.GetPath()
        try:
            found = contactlib.parse_file(path)
        except Exception as e:
            wx.MessageBox(_("This file could not be read:\n{error}").format(error=e), APP, wx.OK | wx.ICON_ERROR, self)
            return
        if not found:
            wx.MessageBox(_("No contacts found. Export them in contacts.google.com as ‘Google CSV’ or ‘vCard’."),
                          APP, wx.OK | wx.ICON_WARNING, self)
            return
        self.contacts = found
        if not (self.backend and self.backend.is_demo):     # demo: don't write anything
            contactlib.save(found)
        self.rematch()
        with_addr = sum(1 for c in found if c.get("addresses"))
        self.SetStatusText(_("{n} contacts imported · {linked} linked to Telegram friends · {addresses} with an address").format(
            n=len(found), linked=len(self.contact_of), addresses=with_addr), 0)
        self.map_had_points = False
        if self.view.map_tab:
            self.map_refresh(fit=True)
        elif self.view.chat:
            self.render_header()

    def clear_contacts(self):
        if not self.contacts:
            self.SetStatusText(_("There are no imported contacts."), 0)
            return
        if wx.MessageBox(_("Remove the imported Google Contacts from MultiZilla?\n"
                           "(Your contacts at Google stay as they are.)"), APP,
                         wx.YES_NO | wx.ICON_QUESTION, self) != wx.YES:
            return
        if not (self.backend and self.backend.is_demo):
            contactlib.clear()
        self.contacts, self.contact_of = [], {}
        if self.geocoder:
            self.geocoder.stop()
        if self.view.map_tab:
            self.map_refresh()
        elif self.view.chat:
            self.render_header()

    def open_chat_by_id(self, chat_id):
        info = self.chats.get(chat_id)
        if info:
            self.open_chat(info)

    # ---------------------------------------------------------- friends map
    def open_map(self, focus_chat=None):
        for i, t in enumerate(self.views):
            if t.map_tab:
                self.switch_to(i)
                break
        else:
            t = View()
            t.map_tab = True
            self.views.append(t)
            self.switch_to(len(self.views) - 1)
        if focus_chat:
            self.mappanel.focus_chat(focus_chat)

    def map_filter_changed(self, only_telegram):
        self.cfg["map_only_telegram"] = only_telegram
        self.map_refresh(fit=True)

    def map_points(self):
        """Points for the map (contacts at the same address together) and the addresses not looked up yet."""
        if self.geocoder is None:
            self.geocoder = contactlib.Geocoder()
        only = self.cfg["map_only_telegram"]
        chat_of = {id(c): cid for cid, c in self.contact_of.items()}
        groups, unknown, missing = {}, [], 0
        for c in self.contacts:
            cid = chat_of.get(id(c))
            if only and cid is None:
                continue
            for a in c.get("addresses", []):
                ll = a.get("coords") or self.geocoder.known(a["text"])
                if ll is False:
                    unknown.append(a["text"])
                    continue
                if not ll:
                    missing += 1
                    continue
                key = (round(ll[0], 5), round(ll[1], 5))
                groups.setdefault(key, []).append({
                    "name": c.get("name") or "?", "label": a.get("label", ""), "address": a["text"],
                    "phone": (c.get("phones") or [""])[0], "chat": cid,
                    "birthday": contactlib.pretty_birthday(c.get("birthday", ""))})
        points = [{"lat": k[0], "lon": k[1], "people": p} for k, p in groups.items()]
        return points, unknown, missing

    def map_refresh(self, fit=False):
        points, unknown, missing = self.map_points()
        self.mappanel.set_points(points, fit)
        self.map_had_points = self.map_had_points or bool(points)
        if not self.contacts:
            self.mappanel.set_status(_("No contacts yet: export them in contacts.google.com "
                                       "(Export › Google CSV or vCard) and choose ‘Import contacts…’."))
            return
        if unknown:
            self.map_lookup_total = len(set(unknown))
            self.map_lookup_done = 0
            self.geocoder.lookup(unknown, lambda a, c: wx.CallAfter(self.map_progress),
                                 lambda n: wx.CallAfter(self.map_progress, True))
        self.map_status(points, missing, bool(unknown))

    def map_status(self, points, missing, busy):
        people = sum(len(p["people"]) for p in points)
        text = ngettext("{n} contact on the map", "{n} contacts on the map", people).format(n=people)
        if busy:
            text += " · " + _("looking up addresses via OpenStreetMap: {done} of {total}…").format(
                done=self.map_lookup_done, total=self.map_lookup_total)
        if missing:
            text += " · " + ngettext("{n} address not found", "{n} addresses not found", missing).format(n=missing)
        self.mappanel.set_status(text)

    def map_progress(self, finished=False):
        if not self:
            return
        if not finished:
            self.map_lookup_done += 1
        if not any(t.map_tab for t in self.views):
            return
        points, unknown, missing = self.map_points()
        first = bool(points) and not self.map_had_points
        if first or finished or self.map_lookup_done % 5 == 0:   # don't replace the whole map every second
            self.mappanel.set_points(points, fit=first or (finished and not self.map_had_points))
            self.map_had_points = self.map_had_points or bool(points)
        self.map_status(points, missing, not finished and bool(unknown))
