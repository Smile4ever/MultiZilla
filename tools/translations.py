"""Maintains the translations of MultiZilla (GNU gettext, standard library only).

    python tools/translations.py extract   # texts from the code -> multizilla/locale/multizilla.pot
    python tools/translations.py update    # .pot -> every multizilla/locale/<lang>/LC_MESSAGES/multizilla.po
    python tools/translations.py compile   # every .po -> .mo (what the program reads)
    python tools/translations.py check     # fails if a .po is out of date or a .mo is missing/stale
    python tools/translations.py new xx    # starts a translation for language xx

The usual cycle after changing texts in the code: extract, update, translate the new entries
in the .po (Poedit, Weblate, a text editor; empty msgstr = not translated yet), compile.

Recognised in the code: _("..."), N_("...") and ngettext("...", "...", n); the strings must be
literals (no f-strings), placeholders as {name} with .format(name=...).
"""
import ast
import datetime
import os
import re
import struct
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PKG = os.path.join(ROOT, "multizilla")
LOCALEDIR = os.path.join(PKG, "locale")
DOMAIN = "multizilla"
POT = os.path.join(LOCALEDIR, DOMAIN + ".pot")

PLURAL_FORMS = {        # Plural-Forms per language; for others: see the gettext manual
    "nl": "nplurals=2; plural=(n != 1);", "de": "nplurals=2; plural=(n != 1);",
    "fr": "nplurals=2; plural=(n > 1);", "es": "nplurals=2; plural=(n != 1);",
    "it": "nplurals=2; plural=(n != 1);", "pt": "nplurals=2; plural=(n != 1);",
    "pl": "nplurals=3; plural=(n==1 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);",
    "ru": "nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);",
    "uk": "nplurals=3; plural=(n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2);",
    "ja": "nplurals=1; plural=0;", "zh": "nplurals=1; plural=0;", "tr": "nplurals=2; plural=(n != 1);",
}


# ------------------------------------------------------------------ extract
def extract():
    """{msgid or (msgid, plural): [locations]}, in the order found."""
    found = {}
    for dirpath, _dirs, files in os.walk(PKG):
        for fn in sorted(files):
            if not fn.endswith(".py"):
                continue
            path = os.path.join(dirpath, fn)
            rel = os.path.relpath(path, ROOT).replace(os.sep, "/")
            with open(path, encoding="utf-8") as f:
                tree = ast.parse(f.read(), path)
            for node in ast.walk(tree):
                if not (isinstance(node, ast.Call) and isinstance(node.func, ast.Name)):
                    continue
                name, args = node.func.id, node.args
                strs = [a.value if isinstance(a, ast.Constant) and isinstance(a.value, str) else None
                        for a in args]
                if name in ("_", "N_") and strs and strs[0] is not None:
                    key = strs[0]
                elif name == "ngettext" and len(strs) >= 2 and strs[0] is not None and strs[1] is not None:
                    key = (strs[0], strs[1])
                else:
                    # _(variable) is fine (a text marked with N_ elsewhere); an f-string or a
                    # concatenation is not: it can never match a translation
                    if name in ("_", "N_", "ngettext") and any(isinstance(a, (ast.JoinedStr, ast.BinOp))
                                                               for a in args[:2]):
                        print(f"warning: {rel}:{node.lineno}: {name}() needs a literal string", file=sys.stderr)
                    continue
                found.setdefault(key, []).append(f"{rel}:{node.lineno}")
    found = {k: sorted(v, key=_loc_key) for k, v in found.items()}
    return dict(sorted(found.items(), key=lambda kv: _loc_key(kv[1][0])))


def _loc_key(loc):
    path, line = loc.rsplit(":", 1)
    return path, int(line)


# ------------------------------------------------------------------ PO files
def _quote(s):
    s = s.replace("\\", "\\\\").replace('"', '\\"').replace("\t", "\\t").replace("\r", "\\r")
    if "\n" in s.rstrip("\n") or len(s) > 70:
        parts = re.findall(r".*?\n|.+$", s.replace("\n", "\\n\n")) if "\n" in s else _wrap(s)
        parts = [p.replace("\\n\n", "\\n") for p in parts]
        return '""\n' + "\n".join(f'"{p}"' for p in parts)
    return f'"{s.replace(chr(10), chr(92) + "n")}"'


def _wrap(s, width=70):
    out, cur = [], ""
    for word in re.findall(r"\S+\s*|\s+", s):
        if cur and len(cur) + len(word) > width:
            out.append(cur)
            cur = ""
        cur += word
    if cur:
        out.append(cur)
    return out


def _unquote(s):
    s = s.strip()
    assert s.startswith('"') and s.endswith('"'), s
    out, i, body = [], 0, s[1:-1]
    esc = {"n": "\n", "t": "\t", "r": "\r", '"': '"', "\\": "\\"}
    while i < len(body):
        c = body[i]
        if c == "\\" and i + 1 < len(body):
            out.append(esc.get(body[i + 1], body[i + 1]))
            i += 2
        else:
            out.append(c)
            i += 1
    return "".join(out)


def read_po(path):
    """[(entry dict)] with keys: comments, flags, ctx, id, plural, str (list), obsolete."""
    entries, cur, field = [], None, None

    def flush():
        if cur is not None and ("id" in cur):
            entries.append(cur)

    with open(path, encoding="utf-8") as f:
        lines = f.read().splitlines()
    cur = {"comments": [], "flags": set(), "str": {}}
    for raw in lines + [""]:
        line = raw.strip()
        obsolete = line.startswith("#~")
        if obsolete:
            line = line[2:].strip()
        if not line:
            flush()
            cur, field = {"comments": [], "flags": set(), "str": {}}, None
            continue
        if line.startswith("#,"):
            cur["flags"].update(x.strip() for x in line[2:].split(","))
        elif line.startswith("#"):
            cur["comments"].append(raw)
        elif line.startswith("msgid_plural "):
            cur["plural"], field = _unquote(line[13:]), "plural"
        elif line.startswith("msgid "):
            if "id" in cur:                       # entries without a blank line in between
                flush()
                cur = {"comments": [], "flags": set(), "str": {}}
            cur["id"], field = _unquote(line[6:]), "id"
            cur["obsolete"] = obsolete
        elif line.startswith("msgstr["):
            n = int(line[7:line.index("]")])
            cur["str"][n], field = _unquote(line[line.index("]") + 1:]), n
        elif line.startswith("msgstr "):
            cur["str"][0], field = _unquote(line[7:]), 0
        elif line.startswith('"'):
            if field in ("id", "plural"):
                cur[field] += _unquote(line)
            else:
                cur["str"][field] += _unquote(line)
    return entries


def write_po(path, header, entries):
    out = [header.rstrip("\n"), ""]
    for e in entries:
        for c in e.get("comments", []):
            if c.startswith("#:"):
                continue
            out.append(c)
        for loc_line in _wrap(" ".join(e.get("locations", [])), 76):
            out.append("#: " + loc_line.strip())
        flags = sorted(e.get("flags") or [])
        if flags:
            out.append("#, " + ", ".join(flags))
        out.append("msgid " + _quote(e["id"]))
        if e.get("plural") is not None:
            out.append("msgid_plural " + _quote(e["plural"]))
            for n in sorted(e["str"]) or [0, 1]:
                out.append(f"msgstr[{n}] " + _quote(e["str"].get(n, "")))
        else:
            out.append("msgstr " + _quote(e["str"].get(0, "")))
        out.append("")
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(out))


def _header(lang=None, plural=None):
    now = datetime.datetime.now().strftime("%Y-%m-%d %H:%M%z") or "YEAR-MO-DA HO:MI+ZONE"
    head = (f'# Translations of MultiZilla{" into " + lang if lang else ""}.\n'
            "# This file is distributed under the same license as MultiZilla (GPL-3.0-or-later).\n"
            'msgid ""\nmsgstr ""\n'
            '"Project-Id-Version: MultiZilla\\n"\n'
            f'"POT-Creation-Date: {now}\\n"\n'
            f'"Language: {lang or ""}\\n"\n'
            '"MIME-Version: 1.0\\n"\n'
            '"Content-Type: text/plain; charset=UTF-8\\n"\n'
            '"Content-Transfer-Encoding: 8bit\\n"\n')
    if plural:
        head += f'"Plural-Forms: {plural}\\n"\n'
    return head


def _to_entries(found):
    entries = []
    for key, locs in found.items():
        e = {"locations": locs, "flags": set(), "str": {}}
        if isinstance(key, tuple):
            e["id"], e["plural"] = key
        else:
            e["id"] = key
        if "{" in e["id"]:
            e["flags"].add("python-brace-format")
        entries.append(e)
    return entries


def cmd_extract():
    os.makedirs(LOCALEDIR, exist_ok=True)
    entries = _to_entries(extract())
    write_po(POT, _header(), entries)
    print(f"{len(entries)} texts -> {os.path.relpath(POT, ROOT)}")


def po_files():
    out = []
    if os.path.isdir(LOCALEDIR):
        for code in sorted(os.listdir(LOCALEDIR)):
            p = os.path.join(LOCALEDIR, code, "LC_MESSAGES", DOMAIN + ".po")
            if os.path.exists(p):
                out.append((code, p))
    return out


def _header_of(path):
    with open(path, encoding="utf-8") as f:
        text = f.read()
    m = re.match(r'((?:#.*\n)*msgid ""\nmsgstr ""\n(?:".*"\n)*)', text)
    return m.group(1) if m else None


def merge(code, path, pot_entries):
    old = {(e["id"], e.get("plural")): e for e in read_po(path) if e["id"]}
    old_by_id = {e["id"]: e for e in old.values()}
    merged = []
    for t in pot_entries:
        key = (t["id"], t.get("plural"))
        prev = old.get(key) or old_by_id.get(t["id"])
        e = dict(t, str=dict(prev["str"]) if prev else {}, flags=set(t["flags"]))
        if prev and "fuzzy" in prev["flags"]:
            e["flags"].add("fuzzy")
        e["comments"] = [c for c in (prev or {}).get("comments", []) if c.startswith("# ")]
        if t.get("plural") is not None and not e["str"]:
            n = int(re.search(r"nplurals=(\d)", PLURAL_FORMS.get(code, "nplurals=2")).group(1))
            e["str"] = {i: "" for i in range(n)}
        merged.append(e)
    return merged


def cmd_update():
    pot = [e for e in read_po(POT) if e["id"]]
    for e in pot:
        e["locations"] = [c[2:].strip() for c in e["comments"] if c.startswith("#:")]
        e["locations"] = " ".join(e["locations"]).split()
    for code, path in po_files():
        merged = merge(code, path, pot)
        write_po(path, _header_of(path) or _header(code, PLURAL_FORMS.get(code)), merged)
        todo = sum(1 for e in merged if not all(e["str"].values()) or "fuzzy" in e["flags"])
        print(f"{code}: {len(merged)} texts, {todo} to translate")


def cmd_new(code):
    d = os.path.join(LOCALEDIR, code, "LC_MESSAGES")
    os.makedirs(d, exist_ok=True)
    path = os.path.join(d, DOMAIN + ".po")
    if os.path.exists(path):
        sys.exit(f"{path} already exists")
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(_header(code, PLURAL_FORMS.get(code, "nplurals=2; plural=(n != 1);")))
    cmd_update()
    print(f"Add the language to LANGUAGES in multizilla/i18n.py, translate {os.path.relpath(path, ROOT)}, then compile.")


# ------------------------------------------------------------------ MO files
def mo_bytes(po_path):
    """GNU .mo of a .po; skips untranslated and fuzzy entries (those then stay English)."""
    pairs = {}
    with open(po_path, encoding="utf-8") as f:
        head = f.read()
    for e in read_po(po_path):
        if e.get("obsolete") or ("fuzzy" in e["flags"] and e["id"]):
            continue
        if e.get("plural") is not None:
            strs = [e["str"][i] for i in sorted(e["str"])]
            if not all(strs):
                continue
            pairs[e["id"] + "\0" + e["plural"]] = "\0".join(strs)
        elif e["str"].get(0) or not e["id"]:
            pairs[e["id"]] = e["str"].get(0, "")
    del head
    keys = sorted(pairs)
    ids = [k.encode("utf-8") for k in keys]
    strs = [pairs[k].encode("utf-8") for k in keys]
    n = len(keys)
    o_ids, o_strs = 28, 28 + n * 8
    data_start = 28 + n * 16
    table_ids, table_strs, blob = [], [], b""
    for s in ids:
        table_ids.append((len(s), data_start + len(blob)))
        blob += s + b"\0"
    for s in strs:
        table_strs.append((len(s), data_start + len(blob)))
        blob += s + b"\0"
    out = struct.pack("<IIIIIII", 0x950412DE, 0, n, o_ids, o_strs, 0, 0)
    for ln, off in table_ids + table_strs:
        out += struct.pack("<II", ln, off)
    return out + blob


def cmd_compile():
    for code, path in po_files():
        mo = os.path.splitext(path)[0] + ".mo"
        with open(mo, "wb") as f:
            f.write(mo_bytes(path))
        print(f"{code}: {os.path.relpath(mo, ROOT)}")


def cmd_check():
    """For CI: the .pot matches the code, every .po is merged with it and every .mo is current."""
    problems = []
    found = extract()
    pot_keys = {(e["id"], e.get("plural")) for e in read_po(POT) if e["id"]} if os.path.exists(POT) else set()
    code_keys = {(k, None) if isinstance(k, str) else k for k in found}
    if pot_keys != code_keys:
        problems.append(f"{os.path.relpath(POT, ROOT)} is out of date: run extract and update")
    for code, path in po_files():
        keys = {(e["id"], e.get("plural")) for e in read_po(path) if e["id"] and not e.get("obsolete")}
        if keys != code_keys:
            problems.append(f"{code}: .po is out of date: run update")
        mo = os.path.splitext(path)[0] + ".mo"
        if not os.path.exists(mo) or open(mo, "rb").read() != mo_bytes(path):
            problems.append(f"{code}: .mo is missing or stale: run compile")
        bad = _check_placeholders(path)
        problems += [f"{code}: placeholders differ: {b!r}" for b in bad]
    for p in problems:
        print(p)
    if problems:
        sys.exit(1)
    print("translations OK")


def _check_placeholders(path):
    bad = []
    for e in read_po(path):
        if not e["id"] or e.get("obsolete"):
            continue
        want = sorted(set(re.findall(r"{[^{}]*}", e["id"] + (e.get("plural") or ""))))
        for s in e["str"].values():
            if s and not set(re.findall(r"{[^{}]*}", s)) <= set(want):
                bad.append(e["id"])
    return bad


def main(argv):
    if not argv or argv[0] not in ("extract", "update", "compile", "check", "new"):
        sys.exit(__doc__)
    if argv[0] == "new":
        if len(argv) < 2:
            sys.exit("usage: translations.py new <language code>")
        cmd_extract()
        return cmd_new(argv[1])
    {"extract": cmd_extract, "update": cmd_update, "compile": cmd_compile, "check": cmd_check}[argv[0]]()


if __name__ == "__main__":
    main(sys.argv[1:])
