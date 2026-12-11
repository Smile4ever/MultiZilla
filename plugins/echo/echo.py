"""Echo: an example MultiZilla plugin (see docs/plugins/README.md).

MultiZilla starts this program and talks to it in JSON, one object per line:
questions come in on stdin, answers and events go out on stdout. Anything printed on
stderr ends up in MultiZilla's log. Only the Python standard library is used.
"""

import json
import sys
import threading
import time

lock = threading.Lock()
settings = {}


def write(obj):
    """One JSON object per line on stdout (the lock keeps lines from different threads apart)."""
    with lock:
        sys.stdout.write(json.dumps(obj) + "\n")
        sys.stdout.flush()


def event(kind, **fields):
    write({"event": kind, **fields})


def answer(qid, result=None, error=None):
    if qid is None:
        return  # a notification: no answer wanted
    write({"id": qid, "error": error} if error else {"id": qid, "result": result})


def bot_says(chat, text, delay=0.6):
    def later():
        time.sleep(delay)
        said = text.upper() if settings.get("shout") else text
        event("message", message={"chat": chat, "sender": "Echo bot", "sender_id": "bot", "text": said})
    threading.Thread(target=later, daemon=True).start()


def start(params):
    global settings
    settings = params.get("settings") or {}
    nick = settings.get("nick") or "Me"
    event("status", text="connecting…", connected=False)
    event("identity", name=nick, username=nick.lower(), id="me")
    event("chat", chat={"id": "bot", "title": "Echo bot", "kind": "bot", "online": True})
    event("chat", chat={"id": "room", "title": "Echo room", "kind": "group"})
    event("status", text="connected", connected=True)
    bot_says("bot", settings.get("greeting") or "Hello from the echo plugin!")
    return None


def send(params):
    chat, text = params["chat"], params["text"]
    nick = settings.get("nick") or "Me"
    if text.strip() == "/help":
        bot_says(chat, "Anything you write comes back. Try a link: https://example.org")
    else:
        bot_says(chat, f"You said: {text}")
    # the message as sent; null would also do (MultiZilla then shows the text as it is)
    return {"id": f"m{time.time_ns()}", "sender": nick, "sender_id": "me", "text": text}


def act(params):
    op = params.get("op")
    if op == "members":
        return [{"user": "bot", "name": "Echo bot", "role": "admin", "online": True, "bot": True},
                {"user": "me", "name": settings.get("nick") or "Me", "role": "member", "online": True}]
    if op == "info":
        return {"description": "A room where everything comes back.", "members": 2, "can_members": True}
    # MultiZilla then tells the user which action Echo can't do
    raise ValueError("unsupported")


HANDLERS = {"start": start, "send": send, "act": act}


def main():
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            q = json.loads(line)
        except ValueError:
            print(f"not JSON: {line}", file=sys.stderr)
            continue
        method, qid = q.get("method"), q.get("id")
        if method == "stop":
            break
        handler = HANDLERS.get(method)
        if handler is None:
            # editing, deleting, reactions, pinning, muting: not in Echo
            if method in ("edit", "delete", "react", "pin_message", "set_pinned", "set_muted"):
                answer(qid, error="unsupported")
            # open_chat, mark_read, typing, …: this plugin has nothing to add
            elif qid is not None:
                answer(qid, None)
            continue
        try:
            answer(qid, handler(q.get("params") or {}))
        except Exception as e:  # the error text is shown to the user
            answer(qid, error=str(e))


if __name__ == "__main__":
    main()
