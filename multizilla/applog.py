"""Log file: everything MultiZilla writes to the console (messages, errors,
tracebacks) also goes to multizilla.log in the settings folder.

That way errors can be found when MultiZilla runs without a console (MultiZilla.pyw,
an installed version, or started from the macOS/Linux menu).
Help › Open log file shows the file."""
import datetime as dt
import os
import sys
import threading
import traceback

MAX_BYTES = 1_000_000            # larger? then it becomes multizilla.log.1 and a new file starts

_lock = threading.Lock()
_file = None
PATH = None


class _Tee:
    """Writes to the original stream (if there is one) and to the log file."""

    def __init__(self, stream):
        self.stream = stream
        self.at_line_start = True

    def write(self, text):
        if self.stream is not None:
            try:
                self.stream.write(text)
            except Exception:
                pass
        if _file is None or not text:
            return len(text or "")
        with _lock:
            try:
                out = []
                for part in text.splitlines(keepends=True):
                    if self.at_line_start:
                        out.append(dt.datetime.now().strftime("%Y-%m-%d %H:%M:%S  "))
                    out.append(part)
                    self.at_line_start = part.endswith("\n")
                _file.write("".join(out))
                _file.flush()
            except Exception:
                pass
        return len(text)

    def flush(self):
        if self.stream is not None:
            try:
                self.stream.flush()
            except Exception:
                pass

    def isatty(self):
        return False

    @property
    def encoding(self):
        return getattr(self.stream, "encoding", "utf-8") or "utf-8"


def setup(appdir, app, version):
    """Opens the log file (and moves the previous one aside if it grew too large)."""
    global _file, PATH
    PATH = os.path.join(appdir, "multizilla.log")
    try:
        if os.path.exists(PATH) and os.path.getsize(PATH) > MAX_BYTES:
            os.replace(PATH, PATH + ".1")
        _file = open(PATH, "a", encoding="utf-8")
    except OSError:
        _file = None
        return None
    sys.stdout = _Tee(sys.stdout)
    sys.stderr = _Tee(sys.stderr)

    def hook(kind, value, tb):           # unexpected errors, including those in wx events
        sys.stderr.write("".join(traceback.format_exception(kind, value, tb)))
    sys.excepthook = hook
    threading.excepthook = lambda a: hook(a.exc_type, a.exc_value, a.exc_traceback)
    print(f"--- {app} {version} started · Python {sys.version.split()[0]} · {sys.platform}")
    return PATH
