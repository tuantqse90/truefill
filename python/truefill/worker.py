"""One bot's process. The app writes one JSON command per line on stdin and reads one JSON answer per line on stdout.

Commands: describe {file}, test {file, data, params, i0, i1, cap, fee, name, lev, funding}, optimise {…, grid, fixed},
draw {file, data, params, name}, api (what the library offers, and the same as one Markdown page), ping, quit. While a test or an optimise run works it also writes lines with an
`event` key (how far it is); the line with `ok` is the answer. Whatever the bot prints comes back in `printed`,
never on the wire.
"""

from __future__ import annotations

import io
import json
import os
import sys


def main() -> int:
    wire = os.fdopen(os.dup(sys.stdout.fileno()), "w", encoding="utf-8")
    from . import _run

    def answer(o):
        wire.write(json.dumps(o, allow_nan=False, default=_plain) + "\n")
        wire.flush()

    for line in sys.stdin:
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
                                q.get("lev", 1.0), q.get("funding", True), q.get("hands"))
            elif cmd == "optimise":
                out = {"rows": _run.optimise(q["file"], q["data"], q["grid"], q.get("i0", 300), q.get("i1"), q.get("cap", 10_000.0), q.get("fee", 0.00028), q.get("name"), q.get("fixed"),
                                             lambda pc: answer({"event": "progress", "id": rid, "done": pc}), q.get("lev", 1.0), q.get("funding", True))}
            elif cmd == "draw":
                out = _run.draw(q["file"], q["data"], q.get("params"), q.get("name"))
            else:
                raise ValueError(f"unknown command {cmd}")
            res = {"ok": True, "id": rid, "result": _clean(out), "printed": buf.getvalue()[-20000:]}
        except BaseException as e:  # noqa: BLE001 - a bot may raise anything, SystemExit included
            if isinstance(e, KeyboardInterrupt):
                raise
            res = {"ok": False, "id": rid, "error": _run.explain(e, q.get("file")), "printed": buf.getvalue()[-20000:]}
        finally:
            sys.stdout = old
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
