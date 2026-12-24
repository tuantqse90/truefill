"""Every figure worked out twice: this library against `second.py`, an engine written on its own. And the past must not
know the future: candles cut off at some bar leave every trade before it as it was.
Run: .venv/bin/python python/tests/test_second.py [how many random bots, 160]"""

import glob
import math
import os
import random
import re
import struct
import sys
import time

sys.path.insert(0, os.path.dirname(__file__))
import second  # noqa: E402
from common import ROOT  # noqa: E402

import truefill as tf  # noqa: E402

HOUR = 3_600_000
STARTERS = sorted(glob.glob(os.path.join(ROOT, "bots", "*.py")))
failed = []


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + (("  " + detail) if detail else ""), flush=True)
    if not ok:
        failed.append(name)


def both(w):
    """The same candles for the two: (t, o, h, l, c, v, funding as a share)."""
    s = tf.Session.from_columns(*[[float(x) for x in col] for col in w[:6]], {"f": [100 * x for x in w[6]]})
    return s, second.Market(*w)


def near(a, b):
    # money to a millionth of a dollar, prices and sizes to one part in a billion. Written down before the first comparison
    return a == b or abs(a - b) <= max(1e-6, 1e-9 * abs(a))


def differs(a, b):
    """The first thing two reports do not agree on, or None."""
    for k, (x, y) in enumerate(zip(a["trades"], b["trades"])):
        bad = [q for q in ("side", "i", "j", "why") if x[q] != y[q]] + [q for q in ("inp", "out", "q", "gross", "fee", "fund", "net") if not near(x[q], y[q])]
        if bad:
            return f"trade {k}: " + ", ".join(f"{q} {x[q]} / {y[q]}" for q in bad)
    if a["n"] != b["n"] or not near(a["net"], b["net"]):
        return f'{a["n"]} trades, {a["net"]} / {b["n"]}, {b["net"]}'
    if a["orders"] != b["orders"] or a["orders"]["asked"] != a["n"] + a["orders"]["held"] + a["orders"]["unpaid"]:
        return f'{a["n"]} trades, orders {a["orders"]} / {b["orders"]}'
    if abs(a["dd"] - b["dd"]) > 1e-9 or abs(a["sharpe"] - b["sharpe"]) > 1e-6 * max(1.0, abs(b["sharpe"])):
        return f'worst drop {a["dd"]} / {b["dd"]}, Sharpe {a["sharpe"]} / {b["sharpe"]}'
    return next((f"account at bar {k}: {x} / {y}" for k, (x, y) in enumerate(zip(a["eq"], b["eq"])) if not near(x, y)), None)


def sample():
    s = tf.Session.load(os.path.join(ROOT, "crates", "host", "assets", "sample_sol_lighter_1h.tfd"))
    s.seek(s.bars)
    col = lambda k: [float(x) for x in s.column(k)._all()]
    return ([int(x) for x in col("time")], *[col(k) for k in ("open", "high", "low", "close", "volume", "funding")])


def longer(w, k):
    """The candles of `k` of these, as the store builds a longer timeframe."""
    g = lambda x, f: [f(x[i:i + k]) for i in range(0, len(w[0]) - len(w[0]) % k, k)]
    return g(w[0], min), g(w[1], lambda a: a[0]), g(w[2], max), g(w[3], min), g(w[4], lambda a: a[-1]), g(w[5], sum), g(w[6], sum)


# ---- 1. every starter bot on the sample
def starters(w):
    s, m = both(w)
    bad, trades = [], 0
    for f in STARTERS:
        a, b = tf.test(f, s), second.run(open(f, encoding="utf-8").read(), m)
        trades += a["n"]
        d = differs(a, b)
        if d:
            bad.append(f"{os.path.basename(f)}: {d}")
    check(f"{len(STARTERS)} starter bots, trade by trade", not bad, f"{trades} trades" if not bad else "\n     ".join(bad))


# ---- 2. bots that do anything at any time, on candles with jumps, still bars, no volume, tiny prices
FUZZ = '''
import random
import re
from truefill import Bot, Param
class Fuzz(Bot):
    seed = Param(1)
    def on_bar(self, bar):
        r = random.Random(self.seed * 1_000_003 + bar.index)
        for _ in range(r.choice((0, 0, 0, 1, 1, 2, 3))):
            a = r.random()
            size = r.choice((None, "50%", "7.5%", self.cash, self.cash * 0.3, 2000, 0.5, "100%", 30000))
            stop = r.choice((None, "2%", 0.001, 0.05, "0.3%")); take = r.choice((None, "4%", 0.002, "0.5%", 0.1))
            if a < .4: self.buy(size, stop=stop, take=take)
            elif a < .8: self.sell(size, stop=stop, take=take)
            else: self.close("Out")
'''


def world(seed):
    """Candles of our own; the odd ones have holes in them (a weekend, a night)."""
    r = random.Random(seed)
    scale, n = r.choice((1e-7, 3e-5, 1, 60, 4e4)), r.choice((420, 700))
    step, wild = r.choice((60_000, 900_000, HOUR, 4 * HOUR, 24 * HOUR)), r.choice((0.002, 0.01, 0.05))
    t, p, w = 1_700_006_400_000, scale * r.uniform(1, 9), [[] for _ in range(7)]
    for _ in range(n):
        o = p * math.exp(r.gauss(0, wild)) if r.random() < 0.2 else p
        if r.random() < 0.05:
            h = l = c = o
            v = 0.0
        else:
            c = o * math.exp(r.gauss(0, wild))
            h, l, v = max(o, c) * math.exp(abs(r.gauss(0, wild / 2))), min(o, c) * math.exp(-abs(r.gauss(0, wild / 2))), r.uniform(0, 1e6)
        if scale < 1:
            o, h, l, c = (round(x, 12) for x in (o, h, l, c))
        for col, x in zip(w, (t, o, h, l, c, v, r.gauss(0, 2e-4) if r.random() < 0.5 else 0.0)):
            col.append(x)
        t += step * (r.randint(2, 90) if seed % 2 and r.random() < 0.02 else 1)
        p = c
    return w


def anything(count):
    ns = {}
    exec(compile(FUZZ, "<fuzz>", "exec"), ns)
    bad, trades, gone = [], 0, 0
    for seed in range(1, count + 1):
        r = random.Random(seed ^ 77)
        s, m = both(world(seed))
        lev, fee, i0, i1 = r.choice((1, 1, 2, 5, 20, 100)), r.choice((0, 0.00028, 0.001)), r.choice((2, 50, 300)), r.choice((None, m.n - 7))
        a = tf.test(ns["Fuzz"], s, {"seed": seed}, i0=i0, i1=i1, fee=fee, lev=lev)
        b = second.run(FUZZ, m, fee=fee, lev=lev, i0=i0, i1=i1, params={"seed": seed})
        trades += a["n"]
        gone += any(t["why"] == "Liquidated" for t in a["trades"])
        d = differs(a, b) or (f'the account ends at {a["eq"][-1]}' if a["eq"][-1] < -1e-6 or a["dd"] > 1 + 1e-9 else None)
        if d:
            bad.append(f"seed {seed}, {lev}x: {d}")
    check(f"{count} random bots, trade by trade", not bad, f"{trades} trades, {gone} accounts that ran dry" if not bad else "\n     ".join(bad[:6]))


# ---- 3. every timeframe: a day is a day
def timeframes(w):
    bad = []
    for name, k in (("4h", 4), ("1d", 24)):
        s, m = both(longer(w, k))
        for f in ("ma_cross", "supertrend", "band_breakout", "parabolic_sar", "buy_and_hold"):
            p = os.path.join(ROOT, "bots", f + ".py")
            i0 = 300 if k < 24 else 60
            d = differs(tf.test(p, s, i0=i0), second.run(open(p, encoding="utf-8").read(), m, i0=i0))
            if d:
                bad.append(f"{name} {f}: {d}")
    check("the same on 4h and on 1d candles, the Sharpe ratio too", not bad, "\n     ".join(bad))


def holes(w):
    """Missing candles, one of them the second of the market; a coin that was listed late; hours nobody traded in. Not
    `opening_range`: it takes the first four candles of the day, `second.py` the first four hours."""
    r, n, bad, trades = random.Random(3), len(w[0]), [], 0
    pick = lambda idx: [[col[i] for i in idx] for col in w]
    dead = pick(range(2000))
    for i in range(900, 1100):
        dead[5][i] = 0.0
        for k in (1, 2, 3, 4):
            dead[k][i] = dead[4][899]
    for name, x in (("holes", pick([i for i in range(n) if not (1 <= i < 6 or 3000 <= i < 3140 or r.random() < 0.01)])), ("listed late", pick(range(n - 700, n))), ("dead hours", dead)):
        s, m = both(x)
        for f in ("ma_cross", "supertrend", "back_to_vwap", "yesterday", "collect_funding", "time_of_day", "day_of_the_week", "volume_agrees", "crowded_side"):
            p = os.path.join(ROOT, "bots", f + ".py")
            a = tf.test(p, s)
            trades += a["n"]
            d = differs(a, second.run(open(p, encoding="utf-8").read(), m))
            if d:
                bad.append(f"{name}, {f}: {d}")
    check("candles with holes, a late listing, dead hours", not bad, f"{trades} trades" if not bad else "\n     ".join(bad))


# ---- 4. the past does not know the future
def bits(v):
    return struct.pack("<d", v) if v == v else b"nan"


def cut_bots(w):
    whole, _ = both(w)
    bad, trades = [], 0
    for f in STARTERS:
        full = tf.test(f, whole)
        for n in (331, 2417, 7777):
            r = tf.test(f, both([col[:n] for col in w])[0])
            a, b = ([t for t in x["trades"] if t["j"] < n - 1] for x in (full, r))
            trades += len(b)
            if a != b or full["eq"][:n - 301] != r["eq"][:n - 301]:
                bad.append(f"{os.path.basename(f)} cut at {n}")
    check(f"{len(STARTERS)} starter bots on candles cut at three bars, bit for bit", not bad, f"{trades} trades before the cuts" if not bad else ", ".join(bad))


class Reads(tf.Bot):
    """Writes down what an indicator says on every bar."""
    what, seen = None, {}

    def on_bar(self, bar):
        f, a = self.what
        x = f(*a)
        lines = list(x.lines if hasattr(x, "lines") and not callable(x.lines) else [x])
        try:
            lines.append(x.direction)
        except (AttributeError, ValueError):
            pass
        self.seen[bar.index] = [bits(q) for l in lines for q in (l[-1], l[-2])]


def cut_indicators(w):
    extra = ("f", "f2", "c2", "oi", "pr", "buy", "sell", "ls", "top")
    r = random.Random(5)
    at, n = 2003, 1500
    cols = [col[at:at + n] for col in w[:6]]
    more = {k: [100 * x for x in w[6][at:at + n]] if k == "f" else [r.uniform(1, 2) for _ in range(n)] for k in extra}
    ses = lambda e: tf.Session.from_columns(*[[float(x) for x in col[:e]] for col in cols], {k: v[:e] for k, v in more.items()})
    full, cuts = ses(n), [(e, ses(e)) for e in (337, 1201)]
    bad, runs, refused = [], 0, []
    for x in tf.INDICATORS:
        def pick(p):
            if "choices" in p:
                return r.choice(p["choices"])
            lo, hi = p["min"], min(p["max"], 150)
            return r.uniform(lo, hi) if p["default"] != int(p["default"]) else r.randint(int(lo), int(hi))
        for a in [[p["default"] if "choices" in p or p["default"] != int(p["default"]) else int(p["default"]) for p in x["params"]], [pick(p) for p in x["params"]]][:2 if x["params"] else 1]:
            Reads.what, Reads.seen = (getattr(tf, x["py"]), a), {}
            try:
                tf.test(Reads, full, i0=2)
            except Exception as e:
                (refused if x["lookahead"] else bad).append(f'{x["py"]}{a}: {type(e).__name__} {str(e)[:90]}')
                break
            whole = Reads.seen
            runs += 1
            for e, s in cuts:
                Reads.seen = {}
                tf.test(Reads, s, i0=2)
                d = [i for i, v in Reads.seen.items() if whole[i] != v]
                if d:
                    bad.append(f'{x["py"]}{a} cut at {e}: another value at bar {d[0]}')
    ahead = sum(1 for x in tf.INDICATORS if x["lookahead"])
    check("every indicator on candles cut at two bars, bit for bit", not bad and len(refused) == ahead,
          f"{runs} settings; the {ahead} that look ahead are refused" if not bad else "\n     ".join(bad[:8]))


# ---- 5. a coin at $0.00006 is a coin as well
def small_prices(w):
    """The candles at a price 2^20 times smaller. A power of two rounds nothing, so every figure is the same to the last
    bit, or smaller by just that: a fixed number of dollars in an indicator shows here."""
    k, r = 2.0 ** -20, random.Random(2)
    at = len(w[0]) - 2500
    more = {x: [r.uniform(1, 2) for _ in range(2500)] for x in ("f2", "oi", "pr", "buy", "sell", "ls", "top")}
    more["f"], other = [100 * x for x in w[6][at:]], [1 + r.gauss(0, 0.001) for _ in range(2500)]

    def session(z):
        return tf.Session.from_columns(*[[float(x) * m for x in col[at:]] for col, m in zip(w, (1, z, z, z, z, 1))], {**more, "c2": [x * z * y for x, y in zip(w[4][at:], other)]})

    def read(f, s):
        kept = tf._use(s)
        s.seek(s.bars)
        x = f()
        lines = [l.tolist() for l in (x.lines if hasattr(x, "lines") and not callable(x.lines) else [x])]
        tf._use(kept)
        return lines
    one, tiny, bad, n = session(1.0), session(k), [], 0
    for x in tf.INDICATORS:
        if x["lookahead"]:
            continue
        n += 1
        f = getattr(tf, x["py"])
        for a, b in zip(read(f, one), read(f, tiny)):
            if not any(all(p == q / k ** e or (p != p and q != q) or abs(p - q / k ** e) <= 1e-9 * abs(p) for p, q in zip(a, b)) for e in (0, 1, -1, 2)):
                bad.append(x["py"])
                break
    check(f"{n} indicators at a price a million times smaller", not bad, ", ".join(bad))


def directions(w):
    """What `direction` gives a bot, bar by bar, against the sentence the reference has for it ("up while ...")."""
    n, r = 700, random.Random(3)
    t, o, h, l, c, v, f = [[float(x) for x in col[:n]] for col in w]
    more = {k: [r.uniform(1, 2) for _ in range(n)] for k in ("f2", "c2", "oi", "pr", "buy", "sell", "ls", "top")}
    ses = tf.Session.from_columns(t, o, h, l, c, v, {"f": [100 * x for x in f], **more})
    nan = float("nan")

    def average(y, k):
        out, e = [], nan
        for x in y:
            e = e if x != x else x if e != e else e + (x - e) * 2 / (k + 1)
            out.append(e)
        return out

    def side(a, b):     # None: too near to call
        return [0 if p != p or q != q else None if abs(p - q) <= 1e-9 * max(abs(p), abs(q), 1e-12) else 1 if p > q else -1 for p, q in zip(a, b)]

    def agreed(a, b):
        return [None if p is None or q is None else p if p == q else 0 for p, q in zip(a, b)]

    def told(name, text, x):
        ln = {k: getattr(x, k).tolist() for k in x.names} if hasattr(x, "names") else {}
        y = (x.value if ln else x).tolist()
        if name == "heikin_ashi":
            mid = [(a + b + d + e) / 4 for a, b, d, e in zip(o, h, l, c)]
            start = [(o[0] + c[0]) / 2]
            for m in mid[:-1]:
                start.append((start[-1] + m) / 2)
            return side(mid, start)
        if name == "impulse":
            m = [a - b for a, b in zip(average(c, 12), average(c, 26))]
            hist = [a - b for a, b in zip(m, average(m, 9))]
            return agreed(*[side(z, [nan] + z[:-1]) for z in (average(c, 13), hist)])
        if name == "ichimoku":
            one = [(a + b) / 2 for a, b in zip(ln["turn"], ln["base"])]
            two = [(max(h[i - 51:i + 1]) + min(l[i - 51:i + 1])) / 2 if i > 50 else nan for i in range(n)]
            return agreed(*[side(c, [nan] * 26 + z[:-26]) for z in (one, two)])
        if name == "alligator":
            return agreed(side(ln["lips"], ln["teeth"]), side(ln["teeth"], ln["jaw"]))
        if "is under the price" in text:
            return [1 if a == a else -1 if b == b else 0 for a, b in zip(ln["up"], ln["down"])]
        for two in (("long", "short"), ("high", "low"), ("up", "down")):
            if "neither" in text and all(f"`.{k}`" in text for k in two):
                return agreed(side(c, ln[two[0]]), side(c, ln[two[1]]))
        if "close is above it." in text:
            return side(c, y)
        if "its line is above its signal line" in text:
            return side(ln[[k for k in ln if k not in ("hist", "signal")][0]], ln["signal"])
        if "its middle line" in text:
            return side(c, ln["mid"])
        if "its own 20 bar" in text:
            return side(y, average(y, 20))
        if "its own average" in text or "the fast average" in text:
            return side(*list(ln.values())[:2])
        m = re.match(r"up while `\.(\w+)` is above `\.(\w+)`", text)
        if m:
            return side(ln[m[1]], ln[m[2]])
        m = re.match(r"up while the close is above `\.(\w+)`", text)
        if m:
            return side(c, ln[m[1]])
        m = re.match(r"up while it is above (-?[\d.]+?)\.(\s|$)", text)
        return side(y, [float(m[1])] * n) if m else None

    class Read(tf.Bot):
        def on_bar(self, bar):
            Read.got[bar.index] = int(tf.direction(getattr(tf, Read.name)()) + 0)

    text = {m[1]: m[2] for m in re.finditer(r"^- `(\w+)\(.*?\)`: (.*)$", open(os.path.join(ROOT, "python", "DOCS.md")).read(), re.M) if "irection" in m[2]}
    bad, ruled = [], 0
    for x in tf.INDICATORS:
        if x["lookahead"]:
            continue
        name = x["py"]
        Read.name, Read.got = name, {}
        try:
            tf.test(Read, ses, i0=2)
        except Exception as e:
            if "has no direction" not in str(e) or "No direction" not in text[name]:
                bad.append(f"{name}: {e}")
            continue
        tf._use(ses)
        ses.seek(n)
        rule = [0] * n if "No direction" in text[name] else told(name, text[name].split("Direction: ")[1], getattr(tf, name)())
        ruled += "No direction" not in text[name]
        off = ["no rule"] if rule is None else [i for i, d in Read.got.items() if rule[i] is not None and d != rule[i]]
        if off:
            bad.append(f"{name}: {len(off)} bars, the first {off[0]}")
    check(f"the direction of {ruled} indicators is the one the reference says", not bad, ", ".join(bad))


t0 = time.time()
w = sample()
starters(w)
anything(int(sys.argv[1]) if len(sys.argv) > 1 else 160)
timeframes(w)
holes(w)
cut_bots(w)
cut_indicators(w)
small_prices(w)
directions(w)
print(f"{time.time() - t0:.0f} s")
sys.exit(1 if failed else 0)
