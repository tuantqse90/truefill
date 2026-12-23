"""What the library says about itself (`truefill.api()`, `truefill.docs()`) against what it does.

The editor suggests from it, the Docs screen shows it and an AI assistant writes bots from it, so every line of it
is held to the library here. Run: .venv/bin/python python/tests/test_api.py
"""

import inspect
import json
import os
import re
import sys
import tempfile

sys.path.insert(0, os.path.dirname(__file__))
from common import ROOT, sol  # noqa: E402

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
    open(p, "w").write("import truefill\nfrom truefill import *\n\nclass Snips(Bot):\n    def on_bar(self, bar):\n        if bar.index % 500 == 0:\n"
                       + "".join("            " + ln + "\n" for code in snips for ln in code.splitlines() if ln.strip()))
    try:
        r = tf.test(p, s)
        check("every snippet of the guide runs inside a bot", r["n"] >= 1, f'{r["n"]} trades')
    except Exception as e:  # noqa: BLE001
        check("every snippet of the guide runs inside a bot", False, f"{type(e).__name__}: {e}")
    p = os.path.join(d, "twice.py")
    open(p, "w").write("from truefill import Bot\n\nclass Twice(Bot):\n    def on_bar(self, bar):\n        self.buy()\n")
    check("buy while long does nothing", tf.test(p, s)["n"] == 1)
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
