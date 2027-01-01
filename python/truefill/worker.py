"""One bot's process. The app writes one JSON command per line on stdin and reads one JSON answer per line on stdout.

Commands: describe {file}, test {file, data, params, i0, i1, cap, fee, name, lev, funding, hands, live}, optimise {…, grid, fixed, soft},
draw {file, data, params, name}, api (what the library offers, and the same as one Markdown page), ping, quit. While a test or an optimise run works it also writes lines with an
`event` key (how far it is); the line with `ok` is the answer. Whatever the bot prints comes back in `printed`,
never on the wire.

A maker bot keeps this process for its run: maker_open {file, cfg, name, params, kept} loads it and starts the
quoter, maker_push {tape, broken} hands over the book's events (the recording's bytes, base64; the bot is asked as
they go in) and answers a glance {t, fills, inv, pnl}, maker_answer {finish} answers the quoter's whole answer.

The app gives each run a process of its own, so nothing a bot imports or changes is there for the next one.
"""

from __future__ import annotations

import io
import json
import os
import queue
import sys
import threading


def _commands(app: bool):
    """The lines on stdin. Under the app they are read in a thread: the pipe ends when the app does (quit, crash, force
    quit), and then this process ends too, also in the middle of a bot's loop that never would."""
    if not app:
        yield from sys.stdin
        return
    q: queue.SimpleQueue = queue.SimpleQueue()

    def read():
        for line in sys.stdin:
            q.put(line)
        os._exit(0)

    threading.Thread(target=read, daemon=True).start()
    while True:
        yield q.get()


def main() -> int:
    # the answers have the pipe to themselves: what a program started by a bot prints goes where errors go
    wire = os.fdopen(os.dup(sys.stdout.fileno()), "w", encoding="utf-8")
    os.dup2(sys.stderr.fileno(), sys.stdout.fileno())
    from . import _run

    app = bool(os.environ.pop("TRUEFILL_APP", None))
    if app:
        _run.importable(os.getcwd())

    def answer(o):
        wire.write(json.dumps(o, allow_nan=False, default=_plain) + "\n")
        wire.flush()

    for line in _commands(app):
        line = line.strip()
        if not line:
            continue
        try:
            q = json.loads(line)
        except ValueError as e:
            answer({"ok": False, "error": {"type": "ProtocolError", "message": str(e)}})
            continue
        cmd, rid = q.get("cmd"), q.get("id")
        if cmd == "quit":
            if app:
                os._exit(0)  # the reading thread is inside stdin, an ordinary exit would wait for it
            break
        buf = io.StringIO()
        old, sys.stdout = sys.stdout, buf
        try:
            if cmd == "ping":
                out = {"pong": True}
            elif cmd == "api":
                from . import _api
                out = {**_api.api(), "markdown": _api.docs()}
            elif cmd == "describe":
                out = _run.describe(q["file"])
            elif cmd == "test":
                out = _run.test(q["file"], q["data"], q.get("params"), q.get("i0", 300), q.get("i1"), q.get("cap", 10_000.0), q.get("fee", 0.00028), q.get("name"),
                                lambda done, equity, trades, t: answer({"event": "progress", "id": rid, "done": done, "equity": equity, "trades": trades, "t": t}),
                                q.get("lev", 1.0), q.get("funding", True), q.get("hands"), q.get("live", False))
            elif cmd == "optimise":
                out = {"rows": _run._grid(q["file"], q["data"], q["grid"], q.get("i0", 300), q.get("i1"), q.get("cap", 10_000.0), q.get("fee", 0.00028), q.get("name"), q.get("fixed"),
                                          lambda pc: answer({"event": "progress", "id": rid, "done": pc}), q.get("lev", 1.0), q.get("funding", True), q.get("soft", False))}
            elif cmd == "draw":
                out = _run.draw(q["file"], q["data"], q.get("params"), q.get("name"))
            elif cmd == "maker_open":
                out = _run.maker_open(q["file"], q["cfg"], q.get("name"), q.get("params"), q.get("kept"))
            elif cmd == "maker_push":
                out = _run.maker_push(q.get("tape", ""), q.get("broken", False))
            elif cmd == "maker_answer":
                out = _run.maker_answer(q.get("finish", False))
            else:
                raise ValueError(f"unknown command {cmd}")
            if isinstance(out, _run.Raw):
                res = None
                head = json.dumps({"ok": True, "id": rid, "printed": buf.getvalue()[-20000:]})
                raw = head[:-1] + ', "result": ' + out + "}"
            else:
                res = {"ok": True, "id": rid, "result": _clean(out), "printed": buf.getvalue()[-20000:]}
        except BaseException as e:  # noqa: BLE001 - a bot may raise anything, SystemExit included
            if isinstance(e, KeyboardInterrupt):
                raise
            res = {"ok": False, "id": rid, "error": _run.explain(e, q.get("file") or _run.maker_file()), "printed": buf.getvalue()[-20000:]}
        finally:
            sys.stdout = old
        if res is None:
            wire.write(raw + "\n")
            wire.flush()
        else:
            answer(res)
    return 0


def _plain(o):
    return str(o)


def _clean(o):
    """NaN and infinity are not JSON: send null."""
    if isinstance(o, float):
        return o if o == o and o not in (float("inf"), float("-inf")) else None
    if isinstance(o, dict):
        return {k: _clean(v) for k, v in o.items()}
    if isinstance(o, (list, tuple)):
        return [_clean(v) for v in o]
    return o


if __name__ == "__main__":
    sys.exit(main())
