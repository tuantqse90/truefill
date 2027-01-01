"""What the library says about itself (`truefill.api()`, `truefill.docs()`) against what it does.

The editor suggests from it, the Docs screen shows it and an AI assistant writes bots from it, so every line of it
is held to the library here. Run: .venv/bin/python python/tests/test_api.py
"""

import inspect
import json
import math
import os
import re
import subprocess
import sys
import tempfile

sys.path.insert(0, os.path.dirname(__file__))
from common import ROOT, close, golden, sol  # noqa: E402

import truefill as tf  # noqa: E402

failed = []


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + (("  " + detail) if detail else ""))
    if not ok:
        failed.append(name)


def raises(f, kind, text):
    try:
        f()
    except kind as e:
        return text in str(e), str(e)
    except Exception as e:  # noqa: BLE001
        return False, f"{type(e).__name__}: {e}"
    return False, "nothing was raised"


a, s = tf.api(), sol()
names = {e["name"]: e for e in a["names"]}

# 1. nothing a bot may import is left out, and everything said has a description
outside = {"Series", "Lines", "Bar", "Book", "Quote", "Session", "Cash", "Vote", "test", "optimise", "describe", "draw", "load", "api", "docs", "INDICATORS"}
missing = [n for n in tf.__all__ if n not in names and n not in outside]
check("every name a bot may import is described", not missing and len(names) == len(a["names"]), str(missing))
bare = [e["name"] for e in a["names"] if not e["doc"] or not e["sig"]]
check("every name has a description and says how it is called", not bare, str(bare))
kinds = {"Bot": tf.Bot, "Bar": tf.Bar, "Series": tf.Series, "Lines": tf.Lines, "Cash": tf.Cash, "Indicator": tf.Indicator, "Maker": tf.Maker, "Book": tf.Book, "Quote": tf.Quote}
gaps = []
for t, cls in kinds.items():
    told = {m["name"] for m in a["types"][t]["members"]}
    real = {n for n in dir(cls) if not n.startswith("_") and (t != "Cash" or n not in dir(float))}
    gaps += [f"{t}.{n} is not described" for n in sorted(real - told)] + [f"{t}.{n} does not exist" for n in sorted(told - real)]
    gaps += [f"{t}.{m['name']} has no description" for m in a["types"][t]["members"] if not m["doc"]]
check("every member of a bot, a bar, a series, lines and a maker bot is described", not gaps, "; ".join(gaps))

# 2. what an indicator is said to give back is what it gives on real bars
s.seek(s.bars)
before, wrong = tf._use(s), []
try:
    for x in tf.INDICATORS:
        e, r = names[x["py"]], getattr(tf, x["py"])()
        if isinstance(r, tf.Lines):
            try:
                r.direction
                way = True
            except ValueError:
                way = False
            got = ("Lines", list(r.names), way)
        else:
            got = ("Series", [], False)
        if got != (e["returns"], e["lines"], e["direction"]):
            wrong.append(f'{x["py"]}: said {e["returns"]} {e["lines"]}, gives {got}')
        for n in e["lines"]:
            if not isinstance(getattr(r, n), tf.Series):
                wrong.append(f'{x["py"]}.{n} is not a series')
    check("every indicator gives what the docs say (a series, or these lines)", not wrong, "; ".join(wrong[:4]))

    # 3. values by name land in the same places as values in order
    same = lambda p, q: p.tolist()[-50:] == q.tolist()[-50:]
    check("bollinger(width=2.5) is bollinger(20, 2.5)", same(tf.bollinger(width=2.5).low, tf.bollinger(20, 2.5).low))
    check("a series first, then a value by name", same(tf.ema(tf.rsi(14), bars=5), tf.ema(tf.rsi(14), 5)))
    check("macd(signal_line=...) skips over the defaults", same(tf.macd(signal_line="exponential").signal, tf.macd(12, 26, 9, "exponential").signal))
    check("every value has a keyword of its own", all(len({p["name"] for p in e["params"]}) == len(e["params"]) and all(re.fullmatch(r"[a-z][a-z0-9_]*", p["name"]) for p in e["params"]) for e in a["names"] if e["kind"] == "indicator"))
    ok, said = raises(lambda: tf.ema(length=20), TypeError, "ema() has no value called length. It takes: bars")
    check("a keyword that does not exist is answered with the ones that do", ok, said)
    ok, said = raises(lambda: tf.ema(20, bars=30), TypeError, "ema() got bars twice")
    check("a value given twice is refused", ok, said)
    check("help() shows how an indicator is called", str(inspect.signature(tf.bollinger)) == "(bars=20, width=2)" and "bars: 2 to 200" in tf.bollinger.__doc__)

    # 4. sentences of the guide
    hi, c = tf.donchian(20).high, tf.price("close")
    n = len(c)
    check("a channel's high holds the bar that just closed", not any(c[i] > hi[i] for i in range(300, n)) and any(c[i] > hi[i - 1] for i in range(300, n)))
    # 4b. what the reference says under each indicator, on a spread of bars
    sign = lambda v: 0 if v != v else (v > 0) - (v < 0)
    spots, wrong, read = list(range(400, n, 53)), [], 0
    own = {"macd": lambda r, px: r.macd.last - r.signal.last, "cross": lambda r, px: r.fast.last - r.slow.last, "supertrend": lambda r, px: px - r.last,
           "aroon": lambda r, px: r.lines[0].last - r.lines[1].last, "rwi": lambda r, px: r.high.last - r.low.last,
           **{k: (lambda r, px: r.plus.last - r.minus.last) for k in ("adx", "adx_wilder", "vortex")},
           **{k: (lambda r, px: px - r.mid.last) for k in ("vwap_bands", "bollinger", "envelopes", "keltner", "donchian", "starc")},
           **{k: (lambda r, px: r.last - tf.ema(r, 20).last) for k in ("obv", "acc_dist", "pvt", "cvd")}}
    three = lambda up, down: 1 if up else -1 if down else 0

    def cloud(r, px):
        # the cloud drawn at a bar was computed 26 bars before: the middle of turn and base, and the middle of the last 52 bars
        hs, ls = tf.price("high").tolist(), tf.price("low").tolist()
        k = len(hs) - 1 - 26
        a, b = (r.turn[-27] + r.base[-27]) / 2, (max(hs[k - 51:k + 1]) + min(ls[k - 51:k + 1])) / 2
        return three(px > max(a, b), px < min(a, b))

    def impulse(r, px):
        avg, hist = tf.ema(13), tf.macd(12, 26, 9, "exponential").hist
        e, h = avg[-1] - avg[-2], hist[-1] - hist[-2]
        return three(e > 0 and h > 0, e < 0 and h < 0)

    own.update({
        "ichimoku": cloud, "impulse": impulse,
        "alligator": lambda r, px: three(r.lips.last > r.teeth.last > r.jaw.last, r.lips.last < r.teeth.last < r.jaw.last),
        "chandelier": lambda r, px: 1 if r.up.last == r.up.last else -1,
        "chande_kroll": lambda r, px: three(px > max(r.long.last, r.short.last), px < min(r.long.last, r.short.last)),
        "rvi": lambda r, px: r.line.last - r.signal.last, "ppo": lambda r, px: r.ppo.last - r.signal.last,
        "nvi": lambda r, px: r.line.last - r.signal.last, "pvi": lambda r, px: r.line.last - r.signal.last,
        **{k: (lambda r, px: px - r.pivot.last) for k in ("pivots", "pivots_fib", "pivots_camarilla", "pivots_woodie")},
        **{k: (lambda r, px: three(px > r.high.last, px < r.low.last)) for k in ("prev_day", "prev_week")},
        "opening_range": lambda r, px: three(px > r.up.last, px < r.down.last),
    })
    from truefill import _api
    check("every direction rule the reference words is held here", set(own) | {"heikin_ashi"} == set(_api._OWN_SIDE), str(set(own) ^ set(_api._OWN_SIDE)))
    for x in tf.INDICATORS:
        if x["lookahead"] or x["side"] == "none" or (x["side"] == "own" and x["py"] not in own):
            continue
        for i in spots:
            s.seek(i)
            r, px = getattr(tf, x["py"])(), c[i - 1]
            if x["side"] == "own":
                want = own[x["py"]](r, px)
            elif not x["figure"]:
                continue
            else:
                want = px - r.last if x["side"] == "price" else r.last - x["mid"]
            if want != want:
                continue
            read += 1
            if int(tf.direction(r)) != sign(want):
                wrong.append((x["py"], i))
    # a drawing for the chart gives a bot nothing: the guide, the help text and the app say so
    drawn = [x for x in tf.INDICATORS if not x["lookahead"] and not x["figure"]]
    given = []
    for x in drawn:
        for i in spots:
            s.seek(i)
            r = getattr(tf, x["py"])()
            if x["side"] != "none" or int(tf.direction(r)) or r.last == r.last:
                given.append((x["py"], i))
    check("a drawing for the chart gives a bot neither a figure nor a direction", len(drawn) >= 4 and not given, f"{len(drawn)} drawings, wrong: {given[:4]}")
    check("an indicator's direction is what the reference says", not wrong and read > 2000, f"{read} read, wrong: {wrong[:6]}")
    check("no indicator is left with only \"a rule of its own\"", "a rule of its own" not in tf.docs())
    check("a bot can read how long a bar is", tf.Bot().bar_minutes == 60 and type(tf.Bot().bar_minutes) is int)
    figs = []
    for e in a["names"]:
        if e["kind"] == "indicator" and e.get("figure_line") and e["bot"]:
            s.seek(n)
            r = getattr(tf, e["name"])()
            if not (r.last == getattr(r, e["figure_line"]).last or (r.last != r.last)):
                figs.append(e["name"])
    check("used whole, lines stand for the line the reference names", not figs, str(figs))
    bad = []
    for i in spots:
        s.seek(i)
        v = tf.rsi(14).last
        if int(tf.above(tf.rsi(14), 60)) != (1 if v > 60 else -1 if v < 40 else 0) or int(tf.below(tf.rsi(14), 30)) != (1 if v < 30 else -1 if v > 70 else 0):
            bad.append(i)
        if int(tf.above(tf.rsi(14))) != sign(v - 50) or (int(tf.at_least(tf.adx(14))) == 2) != (tf.adx(14).last > 25):
            bad.append(i)
        if int(tf.above(tf.price("close"), tf.ema(100))) != int(c[i - 1] > tf.ema(100).last) or tf.cross_up(tf.rsi(14), 30) != (tf.rsi(14)[-1] > 30 >= tf.rsi(14)[-2]):
            bad.append(i)
    check("a level, its mirror and the usual levels are what the docs say", not bad, str(bad[:6]))
    # the average of `busy` is the one asked for: Combine writes it when the person moved it, and the bot has to trade on those bars
    vol, bad, apart = s.column("volume"), [], 0
    for i in spots:
        s.seek(i)
        want = lambda n: vol[i - 1] > 1.5 * sum(float(vol[k]) for k in range(i - n, i)) / n
        got = [int(tf.busy(1.5, n)) == 2 for n in (5, 20, 100)]
        apart += len(set(got)) > 1
        if got != [bool(want(n)) for n in (5, 20, 100)] or (int(tf.busy(1.5)) == 2) != got[1]:
            bad.append(i)
    check("busy compares with the average it is given, 20 bars without one", not bad and apart > 0, f"{bad[:6]} {apart}")
    bad = []
    for i in spots:
        s.seek(i)
        st, bb, m = tf.supertrend(10, 3), tf.bollinger(20, 2), tf.macd(12, 26, 9)
        up, down, way = st.up.last, st.down.last, st.direction.last
        if (up == up) != (way == 1) or (down == down) != (way == -1) or st.last != (up if way == 1 else down):
            bad.append(("supertrend", i))
        if abs(bb.size.last - (bb.high.last - bb.low.last)) > 1e-9 or abs(m.hist.last - (m.macd.last - m.signal.last)) > 1e-9:
            bad.append(("size, hist", i))
        if (tf.direction(st) == 1) != (way == 1) or min(tf.bollinger_width(20, 2).tolist()[-120:]) > tf.bollinger_width(20, 2).last:
            bad.append(("direction as a number, tolist", i))
    check("supertrend's lines, a band's size, MACD's hist and tolist are what the guide says", not bad, str(bad[:6]))
    check("a share may have a decimal", tf._share("1.5%") == 0.015)
    s.seek(n)
    paid = sorted(v for v in tf.funding_paid(24).tolist() if v == v)
    scale = tuple(f"{v:.3f}" for v in (paid[len(paid) // 2], paid[len(paid) * 9 // 10], paid[-1]))
    check("the funding figures of the guide are the sample's", scale == _api.SCALE, f"measured {scale}, the guide says {_api.SCALE}")
    # the same market on 4h bars: a bar's length is read off the data, and hours stay hours
    col = lambda k: tf.price(k).tolist()
    t, o, h, l, f = col("time"), col("open"), col("high"), col("low"), tf.funding().tolist()
    cl, vol, m = c.tolist(), col("volume"), (n // 4) * 4
    four = tf.Session.from_columns([int(t[j]) for j in range(0, m, 4)], [o[j] for j in range(0, m, 4)], [max(h[j:j + 4]) for j in range(0, m, 4)],
                                   [min(l[j:j + 4]) for j in range(0, m, 4)], [cl[j + 3] for j in range(0, m, 4)], [sum(vol[j:j + 4]) for j in range(0, m, 4)],
                                   {"f": [sum(f[j:j + 4]) for j in range(0, m, 4)]})
    four.seek(m // 4)
    tf._use(four)
    try:
        day, week, year = tf.funding_paid(24).last, tf.funding_paid(168).last, tf.funding_yearly(24).last
        long_bar = tf.Bot().bar_minutes
        levels = lambda: (tf.prev_day().high.last, tf.prev_day().low.last, tf.prev_day().close.last, tf.prev_week().high.last, tf.pivots().pivot.last, tf.pivots().r1.last, tf.pivots_camarilla().s4.last)
        days4 = levels()
    finally:
        tf._use(s)
    s.seek(m)
    check("a bot reads the length of the bar it runs on", long_bar == 240, str(long_bar))
    check("hours are hours on a longer timeframe", abs(day - tf.funding_paid(24).last) < 1e-9 and abs(week - tf.funding_paid(168).last) < 1e-9 and abs(year - tf.funding_yearly(24).last) < 1e-6,
          f"4h: {day:.6f} {week:.6f} {year:.4f}; 1h: {tf.funding_paid(24).last:.6f} {tf.funding_paid(168).last:.6f} {tf.funding_yearly(24).last:.4f}")
    check("a day's levels are the same on a longer timeframe", days4 == levels() and all(x == x for x in days4), f"4h {days4}; 1h {levels()}")
    s.seek(n)
    check("an indicator may be given a value outside its range", abs(tf.sma(300).last - sum(c[i] for i in range(n - 300, n)) / 300) < 1e-9)
    s.seek(10)
    check("a comparison with a value that is not a number yet is False", not (tf.sma(50) > 0) and not (tf.sma(50) < 0))
finally:
    tf._use(before)

# 5. every whole bot in the guide runs and trades; the snippets run inside a bot
bots = [b["code"] for sec in a["guide"] for b in sec["blocks"] if b.get("run")]
snips = [b["code"] for sec in a["guide"] for b in sec["blocks"] if "code" in b and not b.get("run") and not b.get("maker")]
check("the guide has whole bots and snippets", len(bots) >= 3 and len(snips) >= 2)
with tempfile.TemporaryDirectory() as d:
    for k, code in enumerate(bots):
        p = os.path.join(d, f"guide{k}.py")
        open(p, "w").write(code)
        try:
            r = tf.test(p, s)
            check(f"guide bot {r['bot']} runs and trades", r["n"] >= 5, f'{r["n"]} trades, net {r["net"]:.0f}')
        except Exception as e:  # noqa: BLE001
            check(f"guide bot {k} runs", False, f"{type(e).__name__}: {e}")
    p = os.path.join(d, "snips.py")
    open(p, "w").write("import truefill\nfrom truefill import *\n\nclass Snips(Bot):\n    part = Param(\"50%\")\n    def on_bar(self, bar):\n        if bar.index % 500 == 0:\n"
                       + "".join("            " + ln + "\n" for code in snips for ln in code.splitlines() if ln.strip()))
    try:
        r = tf.test(p, s)
        check("every snippet of the guide runs inside a bot", r["n"] >= 1, f'{r["n"]} trades')
    except Exception as e:  # noqa: BLE001
        check("every snippet of the guide runs inside a bot", False, f"{type(e).__name__}: {e}")
    p = os.path.join(d, "twice.py")
    open(p, "w").write("from truefill import Bot\n\nclass Twice(Bot):\n    def on_bar(self, bar):\n        self.buy()\n")
    r = tf.test(p, s)
    check("buy while long does nothing", r["n"] == 1)
    # a figure of another venue the market has none of: the bot stops at its first bar and the call is named (#904)
    from truefill import _run
    crowd = os.path.join(d, "crowd.py")
    open(crowd, "w").write("from truefill import Bot, open_interest\n\nclass Crowd(Bot):\n    def on_bar(self, bar):\n        if open_interest().last > 1e7: self.buy()\n        else: self.close()\n")
    bare, ours = sol(figures=False), [x["py"] for x in tf.INDICATORS if x["source"]]
    check("eleven indicators read figures of other venues", len(ours) == 11 and {x["source"] for x in tf.INDICATORS} == {None, "Binance", "Hyperliquid"}, str(ours))
    ok, said = raises(lambda: tf.test(crowd, bare), ValueError, "open_interest() has no figures on this market.")
    check("a bot on a market without the figures it reads stops and says which call", ok, said)
    bare.seek(bare.bars)
    kept = tf._use(bare)
    quiet = [x["py"] for x in tf.INDICATORS if not raises(getattr(tf, x["py"]), ValueError, f'{x["py"]}() has no figures on this market.')[0]]
    tf._use(kept)
    check("only those eleven do", len(quiet) == len(tf.INDICATORS) - 11 and not set(quiet) & set(ours), f"{len(quiet)} work")
    c = tf.test(crowd, s)
    check("with the figures there it runs, and says nothing of them", c["n"] > 50 and c["note"] is None, f'{c["n"]} trades, {c["note"]}')
    ok, said = raises(lambda: tf.test(crowd, s, live=True), ValueError, "so a paper bot can not use it")
    check("a paper bot is refused them", ok and not raises(lambda: tf.test(crowd, s), ValueError, "")[0], said)
    check("which a file reads is said before it runs", [b["figures"] for f in (crowd, os.path.join(d, "twice.py")) for b in _run.describe(f)["bots"]] == [["open_interest"], []])
    # the venue keeps 30 days of it: the test runs, does nothing before them, and the report has the day
    own = lambda k: s.column(k).tolist()
    n30 = s.bars - 720
    late = tf.Session.from_columns(*[own(k) for k in ("time", "open", "high", "low", "close", "volume")], {"oi": [float("nan")] * n30 + s.column("oi").tolist()[n30:]})
    c, day = tf.test(crowd, late), _run._day(late.column("time").tolist()[n30])
    check("a test the figures cover in part says from which day", c["n"] > 5 and min(t["t_in"] for t in c["trades"]) >= late.column("time").tolist()[n30]
          and c["note"] == f"open_interest() had no figures before {day}.", str(c["note"]))
    check("and a bot after it that reads none hears nothing of them", tf.test(p, late)["note"] is None)
    # orders that did nothing are counted; the sentence comes only where the balance had money for one of them (#932)
    asked = s.bars - 300
    check("a bot that says 'be long' on every bar is counted and gets no warning", r["orders"] == {"asked": asked, "held": asked - 1, "room": 0, "unpaid": 0} and r["note"] is None, str((r["orders"], r["note"])))
    GRID = """from truefill import Bot

class Grid(Bot):
    last = asked = None
    def on_bar(self, bar):
        if self.last is None: self.last, Grid.asked = bar.close, 0
        if abs(bar.close / self.last - 1) >= 0.01:
            (self.buy if bar.close < self.last else self.sell)(self.cash * 0.1)
            self.last = bar.close
            Grid.asked += 1
"""
    open(p, "w").write(GRID)
    r = tf.test(p, s)
    o = r["orders"]
    check("a grid is told that Truefill never adds to a position", o["asked"] == sys.modules["truefill_user_twice"].Grid.asked and o["held"] == o["room"] == o["asked"] - r["n"] > 100 and o["unpaid"] == 0
          and r["note"] == f"{o['held']:,} of {o['asked']:,} orders did nothing: the bot already held that side. Truefill holds one position and never adds to it, so a grid or buying more on the way down can not be tested here.",
          str((o, r["note"])))

    def refused(code):
        open(p, "w").write("from truefill import Bot\n\n" + code)
        try:
            tf.test(p, s)
        except LookupError as e:
            return str(e)
        return None
    no = "Grid has no on_bar and no signal, so it would never trade."
    for code, says in [("class Grid(Bot):\n    def on_bars(self, bar):\n        self.buy()\n", f"{no} It has on_bars: did you mean on_bar?"),
                       ("class Grid(Bot):\n    def signals(self):\n        return 1\n", f"{no} It has signals: did you mean signal?"),
                       ("class Grid(Bot):\n    def next(self):\n        self.buy()\n", f"{no} It has next: here it is called on_bar."),
                       ("class Grid(Bot):\n    pass\n\nclass Fast(Bot):\n    def on_bar(self, bar):\n        self.buy()\n", f"{no} This file also has Fast."),
                       ("class Grid(Bot):\n    def helper(self):\n        pass\n\nclass Fast(Grid):\n    def on_bar(self, bar):\n        self.buy()\n", None),
                       ("class Grid:\n    def on_bar(self, bar):\n        pass\n", "Grid does not extend Bot. Write class Grid(Bot):"),
                       ("class Grid(Bot):\n    pass\n", f"{no} Write on_bar(self, bar): it is called once for every bar."),
                       ("class Base(Bot):\n    def on_bar(self, bar):\n        self.buy()\n\nclass Fast(Base):\n    pass\n", None)]:
        got = refused(code)
        check(f"without on_bar: {says or 'one it inherits is enough'}", got == says, str(got))

    from truefill import _run
    # a line of the class that is never read, an account that is gone, an answer that is no direction (an outside developer, 22 Dec)
    def bot(code):
        open(p, "w").write("from truefill import Bot, Param, ema, price\n\nclass X(Bot):\n" + code)
        return tf.test(p, s)
    never = "The stop on the class was never used: in on_bar it goes with the order, self.buy(stop=self.stop)."
    cross = "    def on_bar(self, bar):\n        if bar.index %% 40 == 0: self.buy(1000%s)\n        if bar.index %% 40 == 20: self.close()\n"
    for name, code, says in [("a stop on the class that no order carries", '    stop = "2%"\n' + cross % "", never),
                             ("a stop and a take that no order carries", '    stop, take = "2%", 0.04\n' + cross % "", "The stop and take on the class were never used: in on_bar they go with the order, self.buy(stop=self.stop, take=self.take)."),
                             ("the same stop given with the order", '    stop = "2%"\n' + cross % ", stop=self.stop", None),
                             ("a stop the bot looks after itself", '    stop = Param("2%")\n' + cross % "" + "        if self.position and bar.close < self.entry * (1 - self.stop): self.close()\n", None),
                             ("no stop at all", cross % "", None),
                             ("signal beside on_bar", cross % "" + "    def signal(self): return 1\n", "signal was never asked: this bot has an on_bar, and that decides."),
                             ("signal that on_bar asks", "    def on_bar(self, bar):\n        if self.signal() and not self.position: self.buy(1000)\n    def signal(self): return 1\n", None),
                             ("a stop on the class of a bot made of rules", '    stop = "2%"\n    def signal(self): return 1 if price("close").last > ema(50).last else -1\n', None),
                             ("a line of the class with a letter missing", "    exit_when_rule_stop = True\n" + cross % "", "The line exit_when_rule_stop was never read: did you mean exit_when_rules_stop?"),
                             ("the same line, read by the bot itself", "    stops = 0.02\n" + cross % ", stop=self.stops", None),
                             ("on_bar that answers as signal does", "    def on_bar(self, bar):\n        return 1\n", "X has no self.buy() or self.sell(), so it asked for no order. Answering 1, -1 or 0 is for signal, not on_bar."),
                             ("a signal that never turns", "    def signal(self): return 1\n", "signal said 1 on every bar. A bot made of rules enters on the bar its signal turns to a side, and this one never turned.")]:
        got = bot(code)["note"]
        check(f"{name}: {says or 'no word'}", got == says, str(got))
    bot("    def on_bar(self, bar):\n        if not self.position: self.buy()\n")
    got = tf.test(p, s, lev=50)
    check("an account that is gone is dated", got["trades"][-1]["why"] == "Liquidated" and got["note"].startswith("The account was gone on 20") and "a loss reached the whole balance." in got["note"], str(got["note"]))
    for code, says, line in [("    def signal(self):\n        return 'buy'\n", "signal returned 'buy'. Return 1 for long, -1 for short, 0 for neither.", 4),
                             ("    def signal(self):\n        pass\n", "signal returned None. Return 1 for long, -1 for short, 0 for neither.", 4),
                             ("    def on_bar(self, bar):\n        self.buy(limit=20)\n", "There are no limit orders: an order fills at the next open.", 5),
                             ("    def on_bar(self, bar):\n        self.sell(trail='2%')\n", "There is no trailing stop: keep the best price on self and call self.close() in on_bar.", 5),
                             ("    def on_bar(self, bar):\n        yield self.buy()\n", "on_bar has a yield in it, so its lines would never run. Take the yield out.", 4),
                             ("    async def on_bar(self, bar):\n        self.buy()\n", "on_bar is async, so its lines would never run. Write def on_bar(self, bar):", 4),
                             ("    def on_bar(self):\n        self.buy()\n", "on_bar is written def on_bar(self, bar):", 4),
                             ("    def signal(self, bar):\n        return 1\n", "signal is written def signal(self):", 4),
                             ("    def on_bars(self, bar):\n        pass\n", "did you mean on_bar?", 3)]:
        try:
            bot(code)
            x = {}
        except Exception as e:  # noqa: BLE001
            x = _run.explain(e, p)
        check(f"the error names its line and what to write: {says[:40]}", x.get("message", "").endswith(says) and x.get("line") == line, str(x))

    # a Param as the size of an order: with a percent it is a share of the balance, as "50%" is; a plain number is dollars
    size = "    part = Param(%s)\n    def on_bar(self, bar):\n        if bar.index %% 40 == 0: self.buy(%s)\n        if bar.index %% 40 == 20: self.close()\n"
    def nets(*what): return [(round(r["net"], 6), r["n"]) for r in (bot(size % w) for w in what)]
    half, text, cash, turned = nets(('"50%"', "self.part"), ("1", '"50%"'), ('"50%"', "self.cash * self.part"), ('"50%"', "self.part * self.cash"))
    check('Param("50%") buys half of the balance, as "50%" and self.cash * self.part do', half == text == cash == turned and half[1] > 100, str((half, text, cash, turned)))
    sums, dollars, plain, half_dollar = nets(('"50%"', "2000 * self.part"), ("1000", "self.part"), ("1", "1000"), ("0.5", "self.part"))
    check("a Param in dollars is dollars, and so is a sum with a percent in it", sums == dollars == plain and plain != half, str((sums, dollars, plain)))
    check("a plain 0.5 stays half a dollar", abs(half_dollar[0]) < 5 and half_dollar[1] == half[1], str(half_dollar))
    set_ = tf.test(p, s, {"part": 0.5})
    bot(size % ('"10%"', "self.part"))
    check("a percent set from the app is a share too", (round(tf.test(p, s, {"part": 0.5})["net"], 6), set_["n"]) == half)
    check("and the report holds it as a number", json.dumps(tf.test(p, s)["params"]) == '{"part": 0.1}')

    # a bot saved again is run again: the same length in the same second was the old bot to Python, and a helper file stayed as first read
    with tempfile.TemporaryDirectory() as d:
        x, h = os.path.join(d, "again.py"), os.path.join(d, "steps_of_mine.py")
        code = "from truefill import Bot\nfrom steps_of_mine import EVERY\n\nclass X(Bot):\n    def on_bar(self, bar):\n        if bar.index % EVERY == 0: self.buy(1000)\n        if bar.index % EVERY == 10: self.close()\n"
        got = []
        for every, more in ((50, ""), (30, ""), (30, "self.position or ")):
            open(h, "w").write(f"EVERY = {every}\n")
            open(x, "w").write(code.replace("1000", "2000" if more else "1000"))
            r = tf.test(x, s)
            got.append((r["n"], round(r["trades"][0]["q"] * r["trades"][0]["inp"], -2)))
        check("a bot and its helper are read again after every save", got[0][0] < got[1][0] == got[2][0] and [g[1] for g in got] == [1000, 1000, 2000], str(got))
        check("and no compiled copy is left beside them", sorted(os.listdir(d)) == ["again.py", "steps_of_mine.py"], str(os.listdir(d)))

    # the command: what it was tested on, why there is no trade, and an exit code a script can read
    def cmd(code, *more):
        open(p, "w").write(code)
        data = os.path.join(ROOT, "crates", "host", "assets", "sample_sol_lighter_1h.tfd")
        x = subprocess.run([sys.executable, "-m", "truefill", "test", p, "--data", data, *more], capture_output=True, text=True, env={**os.environ, "PYTHONPATH": os.path.join(ROOT, "python")})
        return x.returncode, x.stdout, x.stderr
    quiet = "from truefill import Bot\n\nclass Quiet(Bot):\n    def on_bar(self, bar):\n        if bar.close < 0: self.buy()\n"
    c, out, err = cmd(GRID)
    check("the command says what it tested on, the figures, and the orders that did nothing", c == 0 and out.startswith("SOL 1h on Lighter: 2025-11-18 to 2026-12-11, 9,300 bars, fee 0.028% a side\nGrid  ") and "orders did nothing" in out and " trades (" in out and "leave them out with --to 7200.\n" in out and not err, out + err)
    c, out, err = cmd(quiet)
    check("no order: the reason and exit code 1", (c, err) == (1, "Quiet asked for no order in the 9,300 bars it was shown. A print() in on_bar shows what it saw.\n") and "$" not in out, str((c, out, err)))
    c, out, err = cmd(quiet, "--json")
    check("the same with --json", c == 1 and json.loads(out)["note"] == err.strip() and json.loads(out)["n"] == 0, str((c, out[:200], err)))
    c, out, err = cmd(quiet, "--from", "9598")
    check("few bars are named", c == 1 and "in the 2 bars it was shown. The first 9,598 of 9,600 bars only warm its indicators up." in err, err)
    c, out, err = cmd("from truefill import Bot\n\nclass Poor(Bot):\n    def on_bar(self, bar):\n        self.buy(1_000_000)\n", "--cash", "100")
    check("orders the balance can not pay", c == 1 and "asked for 9,300 orders and none was filled: a balance of $100.00 can not pay the fees." in err, err)
    c, out, err = cmd(GRID + "\n\nclass Other(Grid):\n    pass\n")
    check("two bots in a file: the one tested and the other are named", c == 0 and "Grid was tested. The file also has Other: --name Other\n" in out, out + err)
    for more, says in [(["--fee", "0.05"], "0.05 is 5% of every order. Write the sign: 0.05% or 5%"), (["--cash", "0"], "a test needs a balance above zero"), (["--from", "99999"], "has 9,600 bars and the test starts at bar 99,999"),
                       (["--to", "200"], "--to 200 leaves nothing to test"), (["--from", "1"], "A test starts at bar 2 or later"), (["--leverage", "0"], "leverage is above 0 and at most 100, not 0"), (["--leverage", "-2"], "not -2"),
                       (["--from", "2026-01-01"], "2026-01-01 is not the number of a bar but a date"), (["--set", "part=10"], "Grid has no parameter called part. It has none.")]:
        c, out, err = cmd(GRID, *more)
        check(f"{' '.join(more)} is refused with the reason", c == 2 and says in err and not out, str((c, out, err)))
    check("a fee given as the share it is still works", cmd(GRID, "--fee", "0.0005")[0] == 0)
    check("with --to nothing is said of the last days", "last 100 days" not in cmd(GRID, "--to", "7200")[1])
    # the unseen days: said where any bar of them is in the figure, in the JSON as in the lines
    LEAVE = " in this figure. The app keeps them unseen while you tune: leave them out with --to 7200."
    for more, says in [([], "The last 100 days are" + LEAVE), (["--to", "9599"], "The last 100 days are" + LEAVE), (["--to", "8400"], "50 of the last 100 days are" + LEAVE), (["--to", "7224"], "1 of the last 100 days is" + LEAVE),
                       (["--to", "7201"], "0.1 of the last 100 days are" + LEAVE), (["--to", "7200"], None), (["--from", "9561"], None)]:
        lines, x = cmd(GRID, *more)[1].splitlines(), json.loads(cmd(GRID, *more, "--json")[1])
        check(f"{' '.join(more) or 'the whole file'}: {says or 'no word of unseen days'}", "unseen_note" in x and x["unseen_note"] == says and [ln for ln in lines if "unseen" in ln] == ([says] if says else []), str((lines, x.get("unseen_note"))))
    check("a test without a trade has no figure to say it of", json.loads(cmd(quiet, "--json")[1])["unseen_note"] is None)
    HELP = GRID.replace("class Grid(Bot):", "class Base(Bot):\n    def size(self):\n        return 0.1\n\nclass Grid(Base):")
    c, out, err = cmd(HELP)
    check("a class that only helps the bot is not offered as a second bot", c == 0 and "Grid  -$1,130.60" in out and "--name" not in out, str((c, out, err)))
    open(p, "w").write(HELP)
    check("and the app does not list it", [b["name"] for b in _run.describe(p)["bots"]] == ["Grid"])
    c, out, err = cmd(GRID.replace("    def on_bar(self, bar):\n", "    def on_bar(self, bar):\n        if bar.index % 1000 == 0: self.log(bar.close)\n"))
    check("the command says where self.log went", c == 0 and "self.log holds 9 lines: --json prints them." in out, str((c, out, err)))
    PART = GRID.replace("import Bot", "import Bot, Param").replace("    last = asked", '    market, timeframe = "BTC", "4h"\n    part, n = Param("10%"), Param(3)\n    last = asked').replace("0.1)", "self.part)")
    for more, code, says in [(["--set", "part=10"], 2, "--set part=10: part is a share, and 10 is 1000%. Write the sign: part=10%"), (["--set", "trail=5"], 2, "Grid has no parameter called trail. It has part (10%), n (3)."),
                             (["--set", "part=x"], 2, "part takes a number, for example part=10%"), (["--set", "part=10%"], 0, "Grid is written for BTC 4h and was tested on SOL 1h."), (["--set", "part=0.1", "--set", "n=5"], 0, "777 of")][:4]:
        c, out, err = cmd(PART, *more)
        check(f"{' '.join(more)}: {says[:60]}", c == code and says in (err if code else out), str((c, out, err)))
    open(p, "w").write("from truefill import Bot\n\nclass Both(Bot):\n    held = []\n    def on_bar(self, bar):\n        if self.position:\n            Both.held.append(self.bars_held)\n"
                       "        self.buy(1000, stop=0.002, take=0.002)\n")
    r = tf.test(p, s)
    before = tf._use(s)
    try:
        s.seek(n)
        hi, lo = tf.price("high").tolist(), tf.price("low").tolist()
    finally:
        tf._use(before)
    both = [t for t in r["trades"] if hi[t["j"]] >= t["inp"] * 1.002 and lo[t["j"]] <= t["inp"] * 0.998 and t["why"] in ("Stop", "Take")]
    check("a bar that reaches the stop and the take is closed at the stop", len(both) > 20 and all(t["why"] == "Stop" for t in both) and sum(t["why"] == "Take" for t in r["trades"]) > 20,
          f"{len(both)} such bars, {sum(t['why'] == 'Take' for t in r['trades'])} takes on other bars")
    open(p, "w").write("from truefill import Bot, Param\n\nclass Held(Bot):\n    stop = Param(\"3%\", \"1%\", \"6%\")\n    def on_bar(self, bar):\n        if self.position == 0:\n            self.buy(1000)\n"
                       "        elif self.bars_held >= 5:\n            self.close()\n")
    r = tf.test(p, s)
    check("bars_held is 1 on the bar the position was entered at", r["n"] > 100 and all(t["j"] - t["i"] == 5 for t in r["trades"][:-1]), str([(t["i"], t["j"]) for t in r["trades"][:3]]))
    held = tf.load(p).Held.params()
    check("a share may have a range", [(q["name"], q["value"], q["lo"], q["hi"], q["percent"]) for q in held] == [("stop", 0.03, 0.01, 0.06, True)], str(held))
    # what a reader of the page had to guess on 12 Dec, measured: two orders on one bar, a stop inside a bar, a turn, too few bars
    open(p, "w").write("""from truefill import Bot, ichimoku

class Facts(Bot):
    seen = {}
    def on_bar(self, bar):
        s, i = Facts.seen, bar.index
        if i == 305: s["few"] = (ichimoku(9, 120, 240).direction.last, ichimoku(9, 120, 240).direction.last == 1)
        if self.position == 0 and i % 50 == 0 and i < 2000: self.buy(1000, stop=0.004)
        if i == 3000: self.buy(1000)
        if i == 3010: self.sell(1000)
        if i in (3011, 3012): s.setdefault("turn", []).append((self.position, self.bars_held))
        if i == 3020: self.close()
        if i == 3100: self.buy(1000)
        if i == 3110: self.close("Out"); self.buy(2000)
        if i == 3111: s["again"] = (self.position, self.bars_held)
        if i == 3120: self.close()
        if i == 3200: self.buy(1000); self.sell(1000)
        if i == 3201: s["both"] = (self.position, self.bars_held)
        if i == 3210: self.close()
        if i == 3300: self.buy(0.5)
        if i == 3310: self.close()
        if i == 3400: self.buy(self.cash * 0.5)
        if i == 3410: self.close()
        s.setdefault("pos", {})[i] = self.position
""")
    mod = tf.load(p); r = tf.test(mod.Facts, s); seen = mod.Facts.seen
    at = lambda i: [t for t in r["trades"] if t["i"] == i]
    stops = [t for t in r["trades"] if t["why"] == "Stop"]
    check("with too few bars a direction is 0", seen["few"] == (0, False), str(seen["few"]))
    check("a stop inside a bar has closed the position before on_bar runs for it", len(stops) > 10 and all(seen["pos"][t["j"]] == 0 for t in stops) and any(t["j"] == t["i"] for t in stops), f"{len(stops)} stops")
    check("bars_held is 1 again on the bar that filled a turn", seen["turn"] == [(-1, 1), (-1, 2)], str(seen["turn"]))
    check("close then buy on one bar closes and opens again", seen["again"] == (1, 1) and [t["why"] for t in at(3101)] == ["Out"] and len(at(3111)) == 1, str((seen["again"], at(3101), at(3111))))
    check("buy then sell on one bar fills both, in that order", seen["both"] == (-1, 1) and [(t["side"], t["j"]) for t in at(3201)] == [(1, 3201), (-1, 3211)], str(at(3201)))
    half = at(3401)[0]
    check("a plain number is USD, a part of the cash is a share", abs(at(3301)[0]["q"] * at(3301)[0]["inp"] - 0.5) < 1e-9 and 0.45 < half["q"] * half["inp"] / 10_000 < 0.6, str((at(3301)[0]["q"] * at(3301)[0]["inp"], half["q"] * half["inp"])))
    made = lambda n, v: type("B", (tf.Bot,), {n: v})

    def no(n):
        try:
            made(n, tf.Param(1))
        except TypeError as e:
            return "already has" in str(e)
        return False
    said = [x for sec in tf.api()["guide"] for b in sec["blocks"] for x in b.get("list", []) if "can not take the name" in x][0]
    refused = [n for n in ("cash", "equity", "position", "entry", "bars_held", "bar_minutes", "funding", "buy", "sell", "close", "log", "signal", "on_bar") if no(n)]
    check("the names a Param may not take are the ones the guide lists", len(refused) == 13 and all(f"`{n}`" in said for n in refused) and made("stop", tf.Param("2%")) and made("take", tf.Param("4%")), str(refused))

# 5. a bot can not see the future: not in its __init__ either, where people who come from another tester work things out first
c, told = s.column("close").tolist(), {"later": []}


class Early(tf.Bot):
    def __init__(self, **p):
        super().__init__(**p)
        self.price = tf.price("close")
        told.update(last=self.price.last, bars=len(self.price.tolist()), highest=max(self.price.tolist()))

    def on_bar(self, bar):
        told["later"].append(self.price.last == bar.close)


tf.test(Early, s)
check("__init__ sees the bars before the test begins and no later one", (told["last"], told["bars"], told["highest"]) == (c[298], 299, max(c[:299])), f"{told['last']} {told['bars']}")
check("a series kept there goes on with the bars", len(told["later"]) == s.bars - 300 and all(told["later"]))
tf.test(Early, s, i0=5000)
check("a later start sees up to there", told["last"] == c[4998])


class Peeks(tf.Bot):
    def __init__(self, **p):
        super().__init__(**p)
        self.turns = tf.zigzag(4)

    def on_bar(self, bar):
        pass


ok, said = raises(lambda: tf.test(Peeks, s), ValueError, "a bot can not use it")
check("an indicator that redraws is refused in __init__ too", ok, said)
held = tf._use(s)
tf.zigzag(4)
tf._use(held)
ok, said = raises(lambda: tf.test(os.path.join(ROOT, "python", "tests", "bots", "peeks.py"), s), ValueError, "a bot can not use it")
check("and when it was drawn on these bars before", ok, said)
check("after a test the whole data is there again", len(s.column("close").tolist()) == s.bars)


class Keeps(tf.Bot):
    old = None

    def on_bar(self, bar):
        if self.old is not None:
            told["later"].append((self.old.index, self.old.close) == (bar.index - 1, c[bar.index - 1]) and self.old.low <= self.old.close)
        self.old = bar


told["later"] = []
tf.test(Keeps, s)
check("a bar kept on self stays that bar", len(told["later"]) == s.bars - 301 and all(told["later"]), f"{sum(told['later'])} of {len(told['later'])}")

# every combination of a search is the test of the same numbers: nothing one run left in a list is there for the next
HAS, holds = os.path.join(ROOT, "python", "tests", "bots", "remembers.py"), [10, 20, 30]
rows, alone = tf.optimise(HAS, s, {"hold": holds}), [tf.test(HAS, s, {"hold": h}) for h in holds]
check("a list of the class or of the file starts empty for each combination", [(r["net"], r["n"]) for r in rows] == [(r["net"], r["n"]) for r in alone] and all(r["n"] > 1 for r in alone),
      f'{[r["n"] for r in rows]} and {[r["n"] for r in alone]}')


class Lists(tf.Bot):
    seen = []

    def on_bar(self, bar):
        if self.seen and bar.close > max(self.seen):
            self.buy(self.cash)
        self.seen.append(bar.close)


one, two = tf.test(Lists, s), tf.test(Lists, s)
check("a class tested twice gives the same test", one["n"] > 0 and one == two and Lists.seen == [], f'{one["n"]} and {two["n"]}')

# a bot file that writes to the list by the class's name and reads it through self, the other way round, and one whose list stands in a
# class of a file beside it: each is the same bot, in a test and in every combination of a search
lists = tempfile.mkdtemp()
with open(os.path.join(lists, "keeps_seen.py"), "w") as f:
    f.write("from truefill import Bot\n\n\nclass Base(Bot):\n    seen = []\n")
ways = {}
for way, base, put, get in (("self", "Bot", "self", "self"), ("name", "Bot", "Mine", "self"), ("read_by_name", "Bot", "self", "Mine"), ("beside", "Base", "self", "self")):
    p = os.path.join(lists, f"list_{way}.py")
    with open(p, "w") as f:
        f.write("from truefill import Bot, Param\n" + ("from keeps_seen import Base\n" if base == "Base" else "") + f"\n\nclass Mine({base}):\n    n = Param(20, 5, 60)\n" + ("    seen = []\n" if base == "Bot" else "")
                + f"\n    def on_bar(self, bar):\n        {put}.seen.append(bar.close)\n        if len({get}.seen) == self.n:\n            self.buy(self.cash)\n        elif len({get}.seen) == 700:\n            self.close()\n")
    ways[way] = [(r["net"], r["n"]) for r in (tf.test(p, s), tf.test(p, s), *tf.optimise(p, s, {"n": [20, 30, 40]}))]
check("a list of the class is one list under both its names, and new for every test", all(v == ways["self"] for v in ways.values()) and ways["self"][0] == ways["self"][1] == ways["self"][2] and all(x[1] > 0 for x in ways["self"]),
      str({k: [x[1] for x in v] for k, v in ways.items()}))

# 5a. the unseen days: nothing is left out by itself, and `unseen_days` splits the bars the way the app does (`Setup::on` in cmd/test.rs)
MA, cut, g = os.path.join(ROOT, "bots", "ma_cross.py"), s.bars - 2400, golden("macross.json")
six = lambda x: {k: x[k] for k in ("net", "n", "dd", "win", "pf", "sharpe")}
whole, early, late, r = tf.test(MA, s), tf.test(MA, s, i1=cut), tf.test(MA, s, i0=cut), tf.test(MA, s, unseen_days=100)
check("without unseen_days a report has the keys it had, and every bar", (whole["i0"], whole["i1"]) == (300, s.bars) and whole == tf.test(MA, s, unseen_days=0)
      and set(whole) == {"net", "dd", "sharpe", "pf", "win", "fees", "fund", "n", "i0", "i1", "cap", "trades", "eq", "dn", "orders", "params", "log", "bot", "others", "fee", "note"}, str(sorted(whole)))
check("a report names the fee it used", whole.get("fee") == 0.00028 and tf.test(MA, s, fee=0.00045).get("fee") == 0.00045)
check("unseen_days: the report of the days before and the figures of the last days, each as if run alone", r == {**early, "unseen": six(late), "unseen_stopped": None, "unseen_days": 100.0} and r["i1"] == cut and late["n"] > 20)
check("the two parts are the design's, which the app is held to", g["split"] == cut and all(close(x[k], g["runs"][w][k]) for x, w in ((r, "plain_search"), (r["unseen"], "plain_unseen")) for k in ("net", "n", "dd", "win", "pf", "sharpe")),
      f'{r["net"]:.2f} and {r["unseen"]["net"]:.2f}')
GRID2 = {"fast": [10, 15, 30], "slow": [100, 140]}
rows, plain = tf.optimise(MA, s, {k: iter(v) for k, v in GRID2.items()}, unseen_days=100), tf.optimise(MA, s, GRID2)
want = {(x[0], x[1]): x[2:] for x in g["grid"]}
check("without unseen_days a row has the keys it had", len(plain) == 6 and all(set(x) == {"params", "net", "n", "dd", "sharpe", "win", "pf"} for x in plain) and close(plain[3]["net"], whole["net"]))
check("optimise with unseen_days: a row for each combination, the two parts of each", [{k: v for k, v in x.items() if k not in ("unseen", "unseen_stopped")} for x in rows] == tf.optimise(MA, s, GRID2, i1=cut) and all(x["unseen_stopped"] is None for x in rows)
      and [x["unseen"] for x in rows] == [six(x) for x in tf.optimise(MA, s, GRID2, i0=cut)] and rows[3]["unseen"] == six(late), str(rows[:1]))
check("and they are the design's", all(close(a, b) for x in rows if (x["params"]["fast"], x["params"]["slow"]) in want for a, b in zip((x["net"], x["n"], x["unseen"]["net"], x["unseen"]["n"]), want[(x["params"]["fast"], x["params"]["slow"])]))
      and sum((x["params"]["fast"], x["params"]["slow"]) in want for x in rows) >= 4)
# other candles on the unseen days: nothing before them moves
s.seek(s.bars)
cols = {k: s.column(k).tolist() for k in ("time", "open", "high", "low", "close", "volume")}
bent = {k: v if k in ("time", "volume") else [x * (1 + 0.2 * math.sin(i / 60)) if i >= cut else x for i, x in enumerate(v)] for k, v in cols.items()}
one, two = (tf.Session.from_columns(*c.values()) for c in (cols, bent))
a1, a2, b1, b2 = tf.test(MA, one, unseen_days=100), tf.test(MA, two, unseen_days=100), tf.optimise(MA, one, GRID2, unseen_days=100), tf.optimise(MA, two, GRID2, unseen_days=100)
bare = lambda x: {k: v for k, v in x.items() if k != "unseen"}
check("other candles on the unseen days change only their own figures", bare(a1) == bare(a2) and a1["unseen"] != a2["unseen"] and list(map(bare, b1)) == list(map(bare, b2)) and all(x["unseen"] != y["unseen"] for x, y in zip(b1, b2)))
# the rule at its edges: half the range, none under 40 bars, one bar alone, the days of a longer bar
got = [(x["i1"], x["unseen_days"], x["unseen"] is None) for x in (tf.test(MA, s, i1=1300, unseen_days=100), tf.test(MA, s, i1=339, unseen_days=100), tf.test(MA, s, i1=340, unseen_days=100), tf.test(MA, s, unseen_days=0.04), tf.test(MA, four, unseen_days=100))]
check("never more than half the range, none under 40 bars, and days are days on every timeframe", got == [(800, 500 / 24, False), (339, 0.0, True), (320, 20 / 24, False), (s.bars - 1, 1 / 24, True), (four.bars - 600, 100.0, False)], str(got))
check("optimise says None where no days are kept", [x["unseen"] for x in tf.optimise(MA, s, GRID2, i1=339, unseen_days=100)] == [None] * 6)
seen = []
tf.test(MA, s, unseen_days=100, on_progress=lambda done, *x: seen.append(done))
turns = []
tf.optimise(MA, s, GRID2, unseen_days=100, on_progress=turns.append)
# a bot that stops only in the unseen days: what the search found stays, and those days say why they have no figure
s.seek(s.bars)
day0, code = int(s.column("time").tolist()[cut]), open(MA).read()
def stops(when):
    p = os.path.join(tempfile.mkdtemp(), "stops.py")
    with open(p, "w") as f:
        f.write(code.replace("        fast = ema(self.fast)\n", f"        if {when}:\n            raise ValueError('no such day')\n        fast = ema(self.fast)\n", 1))
    return p
late_only, one_only, early_too = stops(f"bar.time >= {day0}"), stops(f"bar.time >= {day0} and self.fast == 15"), stops("bar.time > 0")
x, y, z = tf.test(late_only, s, unseen_days=100), tf.optimise(late_only, s, GRID2, unseen_days=100), tf.optimise(one_only, s, GRID2, unseen_days=100)
check("a test that stops only in the unseen days keeps its report and says why", (x["net"], x["n"], x["unseen"], x["unseen_stopped"], x["unseen_days"]) == (early["net"], early["n"], None, "ValueError: no such day", 100.0), str(x["unseen_stopped"]))
check("a search that stops only there keeps its rows and says why", [(v["params"], v["net"], v["unseen"], v["unseen_stopped"]) for v in y] == [(v["params"], v["net"], None, "ValueError: no such day") for v in rows], str(y[:1]))
check("the combinations that did not stop there have their figures", [v["unseen"] for v in z] == [None if v["params"]["fast"] == 15 else v["unseen"] for v in rows]
      and [v["unseen_stopped"] is None for v in z] == [v["params"]["fast"] != 15 for v in rows], str(z[2:4]))
for what, f in (("test", lambda: tf.test(early_too, s, unseen_days=100)), ("optimise", lambda: tf.optimise(early_too, s, GRID2, unseen_days=100)), ("optimise without unseen_days", lambda: tf.optimise(late_only, s, GRID2))):
    check(f"{what}: a bot that stops in the figure's own days is still an error", *raises(f, ValueError, "no such day"))
wordy = stops(f"bar.time >= {day0}")
text = open(wordy).read().replace("'no such day'", "'x' * 5000")
with open(wordy, "w") as f:
    f.write(text)
long = [v["unseen_stopped"] for v in tf.optimise(wordy, s, GRID2, unseen_days=100)]
check("a long reason is cut: a search keeps one for each row", len(long) == 6 and all(len(v) == 300 and v.startswith("ValueError: xxx") and v.endswith("…") for v in long), str(long[:1])[:90])
def enough(done, *more):
    if done > cut - 300:
        raise RuntimeError("enough")
check("who stops the test from on_progress stops it, in the unseen days too", *raises(lambda: tf.test(MA, s, unseen_days=100, on_progress=enough), RuntimeError, "enough"))
check("the progress goes on from the first part to the second", seen == sorted(seen) and seen[-1] > 9000 and turns == sorted(turns) and turns[0] == 0 and turns[-1] > 80, str((seen[-1], turns)))

# 5b. every maker bot of the guide quotes and fills on a made-up book, the same whether the events come whole or in pieces


def made_up_book(moments=6000, seed=3):
    """A book a tick apart around a walking mid, with trades that take the touch and now and then a few levels: events as
    `_core.Quoting.push_events` takes them."""
    import random
    rnd, t0, mid, ev, book = random.Random(seed), 1_800_000_000_000, 10_000, [], {}
    for n in range(moments):
        t = t0 + n * 100 + rnd.randrange(40)
        mid += rnd.choice((1, -1, 0, 0, 1, -1, 3 if n % 2 else 0))
        now = {}
        for k in range(1, 21):
            now[(1, mid - k)] = 5.0 + (mid - k) % 13
            now[(-1, mid + k)] = 4.0 + (mid + k) % 11
        if n and rnd.randrange(3) == 0:
            side = rnd.choice((1, -1))
            prices = sorted((p for (sd, p) in book if sd == -side), reverse=side < 0)
            deep = 1 + (rnd.randrange(8) == 0) * rnd.randrange(1, 5)
            for p in prices[:deep]:
                ev.append(("trade", t, p / 100, book[(-side, p)] if p != prices[deep - 1] else 1.0 + rnd.randrange(6), side))
        if n == 0:
            ev.append(("book", t, [(p / 100, q) for (sd, p), q in sorted(now.items(), reverse=True) if sd == 1], [(p / 100, q) for (sd, p), q in sorted(now.items()) if sd == -1]))
        else:
            ev += [("level", t, sd, p / 100, 0.0) for (sd, p) in book if (sd, p) not in now]
            ev += [("level", t, sd, p / 100, q) for (sd, p), q in now.items() if book.get((sd, p)) != q]
        book = now
    return ev


def quoted(bot, ev, chunk=None):
    cfg = {"rule": {"spread": {"ticks": 1}, "size": {"coins": 1}, "refresh_ms": 1000, "max_inv": 0, "skew_bps": 0, "sides": "both"},
           "submit_ms": 50, "cancel_ms": 50, "maker_fee": 0.0, "taker_fee": 0.0002, "gap_ms": 5000, "tick": None}
    q = tf._core.Quoting(json.dumps(cfg), None, bot)
    step = chunk or len(ev)
    for i in range(0, len(ev), step):
        q.push_events(ev[i:i + step])
    q.finish()
    return q.answer()


makers = [b["code"] for sec in a["guide"] for b in sec["blocks"] if b.get("maker")]
check("the guide has whole maker bots", len(makers) >= 2)
ev = made_up_book()
with tempfile.TemporaryDirectory() as d:
    for k, code in enumerate(makers):
        p = os.path.join(d, f"maker{k}.py")
        open(p, "w").write(code)
        try:
            cls = next(c for c in vars(tf.load(p)).values() if isinstance(c, type) and issubclass(c, tf.Maker) and c is not tf.Maker)
            whole = quoted(cls(), ev)
            r = json.loads(whole)
            same = all(quoted(cls(), ev, chunk) == whole for chunk in (1, 77, 1000))
            check(f"guide maker bot {cls.__name__} quotes and fills, the same however the events come", r["fills_n"] >= 20 and r["looks"] >= 100 and same,
                  f'{r["looks"]} looks, {r["fills_n"]} fills, {r["orders"]} quotes sent, pnl {r["pnl"]:.2f}, same: {same}')
        except Exception as e:  # noqa: BLE001
            check(f"guide maker bot {k} runs", False, f"{type(e).__name__}: {e}")
    # what the guide says a maker bot is shown and may answer, measured
    seen = {"why": set(), "held": [], "quotes": [], "kept": 0, "after": []}

    class Watch(tf.Maker):
        refresh_ms = 300

        def on_book(self, book):
            seen["why"].add(book.why)
            seen["held"].append((self.held, self.cash, self.fills))
            seen["quotes"].append([(q.side, q.price, q.resting) for q in self.quotes])
            if seen.get("left") is not None and book.why != "fill":
                seen["after"].append(seen["left"] == seen["quotes"][-1])
            seen["left"] = None
            if book.bids(3) != book.bids(50)[:3] or book.bid != book.bids(1)[0][0] or abs(book.mid - (book.bid + book.ask) / 2) > 1e-12:
                raise AssertionError("the book's levels disagree")
            want = [self.bid(book.bid, 1), self.ask(book.ask + 0.004, 2)]
            if len(self.quotes) == 2 and all(q.resting for q in self.quotes) and abs(self.quotes[0].price - book.bid) < 0.005 and abs(self.quotes[1].price - book.ask - 0.01) < 0.005:
                seen["kept"] += 1
                seen["left"] = seen["quotes"][-1]
                return None
            return want

    r = json.loads(quoted(Watch(), ev))
    check("a maker bot is asked for fills, touch moves and time", seen["why"] == {"fill", "touch", "time"}, str(seen["why"]))
    q1 = [x for x in seen["quotes"] if len(x) == 2]
    check("an ask's price is rounded up onto the step and a bid sits at the price asked", q1 and all(x[0][0] == 1 and x[1][0] == -1 and round(x[1][1] * 100, 6) == int(round(x[1][1] * 100, 6)) for x in q1), str(q1[:2]))
    h = seen["held"]
    moved = all((a2 != a1 or c2 != c1) == (f2 > f1) for (a1, c1, f1), (a2, c2, f2) in zip(h, h[1:]))
    check("held, cash and fills move with the fills", moved and r["fills_n"] >= 10 and h[-1][2] <= r["fills_n"] and any(x[0] != 0 for x in h), f'{r["fills_n"]} fills, last seen {h[-1]}')
    check("None leaves resting quotes where they are", seen["kept"] > 20 and len(seen["after"]) > 20 and all(seen["after"]), f'{seen["kept"]} left, {sum(seen["after"])} of {len(seen["after"])} found as they were')

    class Wrong(tf.Maker):
        def on_book(self, book):
            return [self.bid(book.bid, -1)]
    ok, said = raises(lambda: quoted(Wrong(), ev), ValueError, "size must be a number of coins above 0")
    check("a quote of a wrong size is refused in words", ok, said)

    class Many(tf.Maker):
        def on_book(self, book):
            return [self.bid(book.bid - i * book.tick, 1) for i in range(21)]
    ok, said = raises(lambda: quoted(Many(), ev), ValueError, "at most 20 quotes a side")
    check("more than 20 quotes a side is refused in words", ok, said)

    class Broken(tf.Maker):
        def on_book(self, book):
            return 1 / 0
    ok, said = raises(lambda: quoted(Broken(), ev), ZeroDivisionError, "division by zero")
    check("a mistake in on_book comes back as itself", ok, said)

# 6. names in `code` marks of the guide exist
words = set()
for sec in a["guide"]:
    for b in sec["blocks"]:
        for text in ([b["p"]] if "p" in b else b.get("list", [])):
            words |= set(re.findall(r"`(?:self\.)?([a-z_]+)\(", text)) | set(re.findall(r"`self\.([a-z_]+)`", text))
members = {m["name"] for t in a["types"].values() for m in t["members"]}
ghost = sorted(w for w in words if w not in names and w not in members and w not in ("min", "max", "sum"))   # Python's own
check("every function the guide names exists", not ghost and len(words) > 15, str(ghost))

# 7. the page kept in the repository is the page the library writes
page = os.path.join(ROOT, "python", "DOCS.md")
kept = open(page).read() if os.path.exists(page) else ""
check("python/DOCS.md is what `python -m truefill docs` prints", kept == tf.docs(), "" if kept == tf.docs() else "write it again: .venv/bin/python -m truefill docs > python/DOCS.md")
check("the page names every indicator", all(f"`{e['sig']}`" in kept for e in a["names"]))

print()
print("FAILED: " + ", ".join(failed) if failed else "all passed")
sys.exit(1 if failed else 0)
