"""`python -m truefill test bot.py --data SOL-1h.tfd` · `python -m truefill describe bot.py` · `python -m truefill indicators`"""

from __future__ import annotations

import argparse
import json
import os
import sys


def _dataset(path: str):
    """The market a test runs on, or what is wrong with the file: the bot has nothing to do with it."""
    import truefill as tf

    if not os.path.isfile(path):
        raise SystemExit(f"There is no file {path}")
    try:
        return tf.Session.load(path)
    except (RuntimeError, ValueError) as e:
        raise SystemExit(f"{path}: {e}\nA dataset is a .tfd file. The app keeps one for each market you tested, in cache/ inside its data folder.") from None


def _tiny(r: dict, cash: float, lev: float) -> int:
    """Orders of a dollar or less while there was more than $100: a plain number is dollars, not a share."""
    n = 0
    for t in r["trades"]:
        n += 0 < t["q"] * t["inp"] / lev <= 1.001 and cash > 100
        cash += t["net"]
    return n


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(prog="truefill", description="Test a trading bot on past candles.")
    sub = ap.add_subparsers(dest="cmd", required=True)
    t = sub.add_parser("test", help="run a bot on a dataset")
    t.add_argument("file")
    t.add_argument("--data", required=True, help="a dataset file (.tfd) written by the app")
    t.add_argument("--set", action="append", default=[], metavar="name=value", help="change a parameter")
    t.add_argument("--from", dest="i0", type=int, default=300, help="first bar traded (the bars before it warm the indicators up)")
    t.add_argument("--to", dest="i1", type=int, default=None)
    t.add_argument("--cash", type=float, default=10_000.0)
    t.add_argument("--fee", default="0.028%")
    t.add_argument("--leverage", type=float, default=1.0, help="every order is this many times the size the bot asks for")
    t.add_argument("--no-funding", action="store_true", help="leave the venue's funding out")
    t.add_argument("--name", default=None, help="the class, when the file has several bots")
    t.add_argument("--json", action="store_true", help="print the whole report as JSON")
    d = sub.add_parser("describe", help="list the bots of a file and their parameters")
    d.add_argument("file")
    sub.add_parser("indicators", help="list every indicator")
    sub.add_parser("docs", help="print the whole library as one Markdown page: for a person, or to hand to an AI assistant")
    sub.add_parser("worker", help="talk JSON lines on stdin and stdout (what the app runs)")
    a = ap.parse_args(argv)

    import truefill as tf
    from . import _run

    if a.cmd == "worker":
        from .worker import main as worker
        return worker()
    if a.cmd == "docs":
        sys.stdout.write(tf.docs())
        return 0
    if a.cmd == "indicators":
        for x in tf.INDICATORS:
            args = ", ".join(str(p["default"]) for p in x["params"])
            print(f'{x["py"] + "(" + args + ")":44} {x["name"]}')
        return 0
    data = _dataset(a.data) if a.cmd == "test" else None
    try:
        if a.cmd == "describe":
            print(json.dumps(_run.describe(a.file), indent=2))
            return 0
        params = {}
        for kv in a.set:
            k, _, v = kv.partition("=")
            params[k] = tf._share(v) if v.endswith("%") else (int(v) if v.lstrip("-").isdigit() else float(v))
        r = _run.test(a.file, data, params, a.i0, a.i1, a.cash, float(tf._share(a.fee)), a.name, lev=a.leverage, funding=not a.no_funding)
    except Exception as e:  # noqa: BLE001
        x = _run.explain(e, getattr(a, "file", None))
        print(f'{x["type"]}: {x["message"]}', file=sys.stderr)
        if x.get("file") and x.get("line"):
            print(f'  {x["file"]}, line {x["line"]}' + (f', in {x["function"]}' if x.get("function") else ""), file=sys.stderr)
        return 1
    if a.json:
        print(json.dumps(r))
        return 0
    sign = "+" if r["net"] >= 0 else "-"
    print(f'{r["bot"]}  {sign}${abs(r["net"]):,.2f}  {r["n"]} trades')
    print(f'won {r["win"] * 100:.0f}%   worst drop {r["dd"] * 100:.1f}%   Sharpe {r["sharpe"]:.2f}   fees ${r["fees"]:,.2f}   funding ${r["fund"]:,.2f}')
    small = _tiny(r, a.cash, a.leverage)
    if small:
        print(f'{small:,} {"order" if small == 1 else "orders"} of $1 or less. A plain number is dollars: buy(0.5) buys half a dollar. Half the balance is buy("50%").')
    return 0


if __name__ == "__main__":
    sys.exit(main())
