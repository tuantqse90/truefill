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


def _fee(v: str) -> float:
    """A taker fee: `0.05%`, or the share it is (0.0005). A plain 0.05 is 5% of every order, which nobody means."""
    import truefill as tf

    try:
        x = float(tf._share(v))
    except ValueError:
        raise argparse.ArgumentTypeError(f"{v} is not a number. Write it with its sign: 0.05%") from None
    if x >= 0.01 and not v.strip().endswith("%"):
        raise argparse.ArgumentTypeError(f"{v} is {x * 100:g}% of every order. Write the sign: {v}% or {x * 100:g}%")
    return x


def _cash(v: str) -> float:
    try:
        x = float(v)
    except ValueError:
        raise argparse.ArgumentTypeError(f"{v} is not a number") from None
    if not 0 < x < float("inf"):
        raise argparse.ArgumentTypeError(f"a test needs a balance above zero, not {v}")
    return x


def _leverage(v: str) -> float:
    try:
        x = float(v.strip().rstrip("xX"))
    except ValueError:
        raise argparse.ArgumentTypeError(f"{v} is not a number") from None
    if not 0 < x <= 100:
        raise argparse.ArgumentTypeError(f"leverage is above 0 and at most 100, not {v}")
    return x


def _bar(v: str) -> int:
    try:
        return int(v)
    except ValueError:
        raise argparse.ArgumentTypeError(f"{v} is not the number of a bar" + (" but a date" if v.count("-") == 2 or v.count("/") == 2 else "")) from None


def _params(asked: list[str], cls) -> dict:
    """`--set name=value` as the bot's numbers. A share takes its sign: a plain 10 for `Param("10%")` is ten times the balance."""
    import truefill as tf

    have, out = {p["name"]: p for p in cls.params()}, {}
    for kv in asked:
        k, eq, v = (x.strip() for x in kv.partition("="))
        if k not in have:
            shown = ", ".join(f"{n} ({p['value'] * 100:g}%)" if p["percent"] else f"{n} ({p['value']})" for n, p in have.items())
            raise ValueError(f"--set {kv}: {cls.__name__} has no parameter called {k}. " + (f"It has {shown}." if have else "It has none."))
        try:
            x = tf._share(v) if v.endswith("%") else (int(v) if v.lstrip("-").isdigit() else float(v))
        except ValueError:
            raise ValueError(f"--set {kv}: {k} takes a number, for example {k}={'10%' if have[k]['percent'] else have[k]['value']}") from None
        if have[k]["percent"] and not v.endswith("%") and abs(x) >= 1:
            raise ValueError(f"--set {kv}: {k} is a share, and {v} is {x * 100:g}%. Write the sign: {k}={v}%")
        out[k] = x
    return out


def _other_market(cls, meta: dict) -> str | None:
    """The market a bot says it was written for, when the file holds another one."""
    want, tf = (str(cls.market or ""), str(cls.timeframe or ""))
    base = lambda s: s.upper().split("/")[-1].split("-")[0].split(":")[-1]
    on, at = str(meta.get("symbol") or ""), str(meta.get("tf") or "")
    if (want and on and base(want) != base(on)) or (tf and at and tf.lower() != at.lower()):
        return f"{cls.__name__} is written for {' '.join(x for x in (want, tf) if x)} and was tested on {' '.join(x for x in (on, at) if x)}."
    return None


def _range(path: str, bars: int, i0: int, i1: int | None) -> str | None:
    """What is wrong with the bars asked for, when none would be tested."""
    if i0 < 2:
        return "A test starts at bar 2 or later: a bot needs a closed bar to look at."
    if i0 >= bars:
        return f"{path} has {bars:,} bars and the test starts at bar {i0:,}" + (": the bars before it warm the indicators up. --from starts it earlier." if i0 == 300 else ". --from takes a lower number.")
    if i1 is not None and i1 <= i0:
        return f"--to {i1} leaves nothing to test: the test starts at bar {i0:,}."
    return None


def _on(data, r: dict, fee: float) -> str:
    """What the figures were made on, in one line."""
    from ._run import _day as day

    m, t = json.loads(data.meta or "{}"), data.column("time").tolist()
    a, z = t[r["i0"]], t[r["i1"] - 1]
    venue = str(m.get("venue") or "")
    what = " ".join(x for x in (str(m.get("symbol") or ""), str(m.get("tf") or ""), "on " + {"okx": "OKX"}.get(venue, venue.capitalize()) if venue else "") if x)
    return f"{what or 'Candles'}: {day(a)} to {day(z)}, {r['i1'] - r['i0']:,} bars, fee {fee * 100:.4g}% a side"


def _unseen_note(data, r: dict) -> str | None:
    """The sentence for a figure that has unseen days in it, or None. Unseen are the last days the app would keep back of a test
    that starts where this one did and goes to the end of the file (its setting is 100). One bar of them traded is enough:
    a `--to` one bar before the end used to leave the sentence out, with nearly all of those days in the figure."""
    from ._run import _unseen

    cut, end, kept = _unseen(data, r["i0"], None, 100)
    if r["i1"] <= cut:
        return None
    days = lambda x: max(0.1, round(x, 1))
    held, kept = days(kept * (r["i1"] - cut) / (end - cut)), days(kept)
    which = "The last" if held == kept else f"{held:g} of the last"
    return f"{which} {kept:g} {'day' if kept == 1 else 'days'} {'is' if held == 1 else 'are'} in this figure. The app keeps them unseen while you tune: leave them out with --to {cut}."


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
    t.add_argument("--from", dest="i0", type=_bar, default=300, help="first bar traded (the bars before it warm the indicators up)")
    t.add_argument("--to", dest="i1", type=_bar, default=None, help="the bar after the last one traded")
    t.add_argument("--cash", type=_cash, default=10_000.0)
    t.add_argument("--fee", type=_fee, default="0.028%", metavar="PERCENT", help="the taker fee of a side, with its sign")
    t.add_argument("--leverage", type=_leverage, default=1.0, help="every order is this many times the size the bot asks for")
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
    wrong = _range(a.data, data.bars, a.i0, a.i1) if data else None
    if wrong:
        print(wrong, file=sys.stderr)
        return 2
    try:
        if a.cmd == "describe":
            print(json.dumps(_run.describe(a.file), indent=2))
            return 0
        cls = _run._pick(_run.load(a.file), tf.Bot, a.name)
        try:
            params = _params(a.set, cls)
        except ValueError as e:
            print(e, file=sys.stderr)
            return 2
        r = _run.test(cls, data, params, a.i0, a.i1, a.cash, a.fee, lev=a.leverage, funding=not a.no_funding)
    except Exception as e:  # noqa: BLE001
        x = _run.explain(e, getattr(a, "file", None))
        print(f'{x["type"]}: {x["message"]}', file=sys.stderr)
        if x.get("file") and x.get("line"):
            print(f'  {x["file"]}, line {x["line"]}' + (f', in {x["function"]}' if x.get("function") else ""), file=sys.stderr)
        return 1
    # a run without a trade is no result: it says why, and a script that runs this sees it too
    none = r["n"] == 0
    unseen = None if none else _unseen_note(data, r)
    if a.json:
        print(json.dumps({**r, "unseen_note": unseen}))
    else:
        print(_on(data, r, a.fee), flush=True)
    log = f'self.log holds {_run._count(len(r["log"]), "line")}: --json prints them.' if r["log"] and not a.json else None
    if none:
        print("\n".join(x for x in (r["note"], log) if x), file=sys.stderr)
        return 1
    if a.json:
        return 0
    if r["others"]:
        print(f'{r["bot"]} was tested. The file also has {" and ".join(r["others"])}: --name {r["others"][0]}')
    other = _other_market(cls, json.loads(data.meta or "{}"))
    if other:
        print(other)
    sign = "+" if r["net"] >= 0 else "-"
    long = sum(t["side"] > 0 for t in r["trades"])
    print(f'{r["bot"]}  {sign}${abs(r["net"]):,.2f}  {_run._count(r["n"], "trade")} ({long:,} long, {r["n"] - long:,} short)')
    print(f'won {r["win"] * 100:.0f}%   worst drop {r["dd"] * 100:.1f}%   Sharpe {r["sharpe"]:.2f}   fees ${r["fees"]:,.2f}   funding {"-" if r["fund"] < 0 else ""}${abs(r["fund"]):,.2f}')
    small = _tiny(r, a.cash, a.leverage)
    if small:
        print(f'{small:,} {"order" if small == 1 else "orders"} of $1 or less. A plain number is dollars: buy(0.5) buys half a dollar. Half the balance is buy("50%").')
    for line in (r["note"], log, unseen):
        if line:
            print(line)
    return 0


if __name__ == "__main__":
    sys.exit(main())
