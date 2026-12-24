"""A second Truefill, to check the first one with: an engine, the indicators the starter bots read, the rules. It was
written from the words of README.md and DOCS.md, not from crates/core, and it has to stay that way: when the two differ, find
out which one is right by hand; do not copy the answer over. Plain Python, no package, slow. A bot file runs on it
unchanged: `run()` puts this module in the place of `truefill` while the file is read. Everything here may only look back.
`test_second.py` holds the two against each other."""

from __future__ import annotations

import bisect
import math
import sys
import types

NAN = float("nan")
DAY = 86_400_000


# ---------------------------------------------------------------- the market and what a bot reads
class Market:
    def __init__(self, t, o, h, l, c, v, f):
        self.t, self.o, self.h, self.l, self.c, self.v = t, o, h, l, c, v
        self.f = f  # funding charged at each bar's close, a share
        self.n = len(t)
        self.minutes = min(b - a for a, b in zip(t, t[1:])) / 60_000
        self.cache = {}


M: Market = None  # the market of the run
CUR = 0           # how many bars have closed


class S(list):
    """One number a bar; a bot sees the first CUR of them."""
    owner = None  # the indicator it is the figure of: its direction rule

    def __getitem__(self, k):
        if isinstance(k, slice):
            return list.__getitem__(self, slice(0, CUR))[k]
        return list.__getitem__(self, CUR + k if k < 0 else k)

    last = property(lambda s: s[-1])

    def tolist(self):
        return list.__getitem__(self, slice(0, CUR))

    def _with(self, x, f):
        a = list(iter(self))
        b = list(iter(x)) if isinstance(x, S) else [float(x)] * len(a)
        return S(f(p, q) for p, q in zip(a, b))

    def __add__(self, x): return self._with(x, lambda p, q: p + q)
    __radd__ = __add__
    def __sub__(self, x): return self._with(x, lambda p, q: p - q)
    def __mul__(self, x): return self._with(x, lambda p, q: p * q)
    __rmul__ = __mul__
    def __gt__(self, x): return self.last > _last(x)
    def __lt__(self, x): return self.last < _last(x)
    def __ge__(self, x): return self.last >= _last(x)
    def __le__(self, x): return self.last <= _last(x)
    __hash__ = object.__hash__


def _last(x):
    return x.last if isinstance(x, (S, Lines)) else float(x)


class Lines:
    def __init__(self, direction=None, value=None, **lines):
        self.__dict__.update(lines)
        self.names = list(lines)
        self.lines = list(lines.values())
        self.value = lines[value] if value else self.lines[0]
        self.direction = direction
        self.last_ = None

    last = property(lambda s: s.value.last)


def ind(f):
    """An indicator is worked out once a market for its numbers."""
    def g(*a, **k):
        key = (f.__name__,) + tuple(id(x) if isinstance(x, S) else x for x in a) + tuple(sorted(k.items()))
        if key not in M.cache:
            M.cache[key] = (f(*a, **k), a)
        return M.cache[key][0]
    g.__name__ = f.__name__
    return g


# ---------------------------------------------------------------- plain maths over whole columns, looking back only
def first(x):
    return next((i for i, v in enumerate(x) if v == v), len(x))


def roll(x, k, f):
    x, out, s = list(iter(x)), [NAN] * len(x), first(x)
    for i in range(s + k - 1, len(x)):
        out[i] = f(x[i - k + 1:i + 1])
    return S(out)


def mean(w): return math.fsum(w) / len(w)
def avg(x, k): return roll(x, k, mean)
def wavg(x, k): return roll(x, k, lambda w: math.fsum((j + 1) * v for j, v in enumerate(w)) / (k * (k + 1) / 2))
def high(x, k): return roll(x, k, max)
def low(x, k): return roll(x, k, min)
def dev(x, k): return roll(x, k, lambda w: math.sqrt(math.fsum((v - mean(w)) ** 2 for v in w) / k))


def expo(x, k, alpha=None):
    """Exponential average. Of the price it starts at the first close, as MT5's does (TA-Lib starts at the plain average of
    the first k: MaCross on the sample is +$4,194.91 that way, #846); of anything else at the plain average of its first k."""
    x, out, s = list(iter(x)), [NAN] * len(x), first(x)
    a = 2 / (k + 1) if alpha is None else alpha
    if alpha is None and s == 0:
        y = out[0] = x[0]
        for i in range(1, len(x)):
            y = out[i] = a * x[i] + (1 - a) * y
        return S(out)
    if s + k > len(x):
        return S(out)
    y = out[s + k - 1] = mean(x[s:s + k])
    for i in range(s + k, len(x)):
        y = out[i] = a * x[i] + (1 - a) * y
    return S(out)


def wilder(x, k): return expo(x, k, 1 / k)


def true_ranges():
    return S([M.h[0] - M.l[0]] + [max(M.h[i], M.c[i - 1]) - min(M.l[i], M.c[i - 1]) for i in range(1, M.n)])


def fit_end(w):
    """The best straight line through the window, read at its newest end."""
    k = len(w); mx = (k - 1) / 2; my = mean(w)
    b = math.fsum((j - mx) * (v - my) for j, v in enumerate(w)) / math.fsum((j - mx) ** 2 for j in range(k))
    return my + b * (k - 1 - mx)


def sign(a, b): return S(0 if p != p or q != q or p == q else 1 if p > q else -1 for p, q in zip(iter(a), iter(b)))
def per(f): return S(f(i) for i in range(M.n))


# ---------------------------------------------------------------- the indicators of the starters
def price(column="close"):
    key = ("price", column)
    if key not in M.cache:
        M.cache[key] = (S({"open": M.o, "high": M.h, "low": M.l, "close": M.c, "volume": M.v, "time": M.t}[column]), ())
    return M.cache[key][0]


def _on(a, k):
    """ema(20) is of the close, ema(series, 20) of the series."""
    return (a[0], a[1:]) if a and isinstance(a[0], S) else (price(), a)


@ind
def sma(*a): x, (k,) = _on(a, 1); return avg(x, k)
@ind
def ema(*a): x, (k,) = _on(a, 1); return expo(x, k)


@ind
def rsi(bars=14):
    c = M.c; up = S([NAN] + [max(c[i] - c[i - 1], 0) for i in range(1, M.n)]); dn = S([NAN] + [max(c[i - 1] - c[i], 0) for i in range(1, M.n)])
    return S(100 * p / (p + q) if p + q else 50.0 if p == p else NAN for p, q in zip(iter(wilder(up, bars)), iter(wilder(dn, bars))))


@ind
def bollinger(bars=20, width=2):
    m, d = avg(price(), bars), dev(price(), bars)
    return Lines(sign(price(), m), "mid", high=m + d * width, low=m - d * width, mid=m, size=d * (2 * width))


@ind
def macd(fast=12, slow=26, signal=9, signal_line="simple"):
    line = expo(price(), fast) - expo(price(), slow)
    s = avg(line, signal) if signal_line == "simple" else expo(line, signal)
    return Lines(sign(line, s), macd=line, signal=s, hist=line - s)


@ind
def stochastic(bars=5, slow=3, signal=3):
    lo, hi = low(price("low"), bars), high(price("high"), bars)
    a, b = avg(price() - lo, slow), avg(hi - lo, slow)          # MT5: the sums are smoothed, then divided
    k = S(100 * p / q if q else 50.0 if q == q else NAN for p, q in zip(iter(a), iter(b)))
    return Lines(None, k=k, d=avg(k, signal))


@ind
def cci(bars=14):
    tp = per(lambda i: (M.h[i] + M.l[i] + M.c[i]) / 3)
    def f(w):
        m = mean(w); d = math.fsum(abs(v - m) for v in w) / len(w)
        return (w[-1] - m) / (0.015 * d) if d else 0.0
    return roll(tp, bars, f)


@ind
def atr(bars=14, average="simple"):
    return avg(true_ranges(), bars) if average == "simple" else wilder(true_ranges(), bars)


@ind
def donchian(bars=20):
    a, b = high(price("high"), bars), low(price("low"), bars)
    m = (a + b) * 0.5
    return Lines(sign(price(), m), "mid", high=a, low=b, mid=m, size=a - b)


@ind
def hma(bars=20):
    return wavg(wavg(price(), bars // 2) * 2 - wavg(price(), bars), max(1, int(math.sqrt(bars))))


@ind
def roc(bars=12):
    return per(lambda i: (M.c[i] / M.c[i - bars] - 1) * 100 if i >= bars else NAN)


@ind
def awesome():
    m = per(lambda i: (M.h[i] + M.l[i]) / 2)
    return avg(m, 5) - avg(m, 34)


@ind
def alligator(jaw=13, teeth=8, lips=5):
    m = per(lambda i: (M.h[i] + M.l[i]) / 2)
    late = lambda x, k: S(([NAN] * k + list(iter(x)))[:M.n])     # Williams draws them 8, 5 and 3 bars ahead
    return Lines(None, jaw=late(wilder(m, jaw), 8), teeth=late(wilder(m, teeth), 5), lips=late(wilder(m, lips), 3))


@ind
def adx(bars=14):
    """MT5's Average Directional: each bar's directional move as a percent of its range, smoothed exponentially."""
    p, q = [NAN], [NAN]; tr = list(iter(true_ranges()))
    for i in range(1, M.n):
        u, d = max(M.h[i] - M.h[i - 1], 0), max(M.l[i - 1] - M.l[i], 0)
        u, d = (u, 0) if u > d else (0, d) if d > u else (0, 0)
        p.append(100 * u / tr[i] if tr[i] else 0); q.append(100 * d / tr[i] if tr[i] else 0)
    a, b = expo(S(p), bars), expo(S(q), bars)
    dx = S(100 * abs(x - y) / (x + y) if x + y else 0.0 if x == x else NAN for x, y in zip(iter(a), iter(b)))
    return Lines(sign(a, b), adx=expo(dx, bars), plus=a, minus=b)


@ind
def supertrend(bars=10, width=3):
    r = list(iter(wilder(true_ranges(), bars))); up = [NAN] * M.n; dn = [NAN] * M.n; side = [0] * M.n
    hi = lo = NAN; d = 1
    for i in range(M.n):
        if r[i] != r[i]: continue
        mid = (M.h[i] + M.l[i]) / 2; a, b = mid + width * r[i], mid - width * r[i]
        if hi == hi:
            a = a if a < hi or M.c[i - 1] > hi else hi           # the line over price only comes down, the one under only up
            b = b if b > lo or M.c[i - 1] < lo else lo
            d = -1 if d == 1 and M.c[i] < b else 1 if d == -1 and M.c[i] > a else d
        hi, lo = a, b; side[i] = d
        (up if d == 1 else dn)[i] = b if d == 1 else a
    return Lines(S(side), up=S(up), down=S(dn))


@ind
def psar(step=0.02, most=0.2):
    h, l = M.h, M.l; out = [NAN] * M.n; up = M.c[1] >= M.c[0]
    s, ep, a = (l[0], h[0], step) if up else (h[0], l[0], step)
    for i in range(1, M.n):
        s = s + a * (ep - s)
        s = min(s, l[i - 1], l[max(i - 2, 0)]) if up else max(s, h[i - 1], h[max(i - 2, 0)])
        if (up and l[i] < s) or (not up and h[i] > s):
            up = not up; s = min(ep, l[i], l[i - 1]) if up else max(ep, h[i], h[i - 1])  # never inside the bar that turned it
            ep, a = (h[i] if up else l[i]), step
        elif (up and h[i] > ep) or (not up and l[i] < ep):
            ep = h[i] if up else l[i]; a = min(a + step, most)
        out[i] = s
    return S(out)


@ind
def ichimoku(turn=9, base=26, span=52):
    mid = lambda k: (high(price("high"), k) + low(price("low"), k)) * 0.5
    t, b, s = mid(turn), mid(base), mid(span); d = [0] * M.n
    a = (t + b) * 0.5
    for i in range(base, M.n):
        x, y = list.__getitem__(a, i - base), list.__getitem__(s, i - base)
        if x == x and y == y: d[i] = 1 if M.c[i] > max(x, y) else -1 if M.c[i] < min(x, y) else 0
    return Lines(S(d), turn=t, base=b)


@ind
def obv():
    out, y = [], 0.0
    for i in range(M.n):
        if i: y += M.v[i] if M.c[i] > M.c[i - 1] else -M.v[i] if M.c[i] < M.c[i - 1] else 0
        out.append(y)
    return S(out)


@ind
def vwap_bands(starts_each="day", width=2):
    out = [[], [], []]; key = None
    for i in range(M.n):
        d = M.t[i] // DAY; d = d if starts_each == "day" else (d + 3) // 7
        if d != key: key, sv, sp, sq = d, 0.0, 0.0, 0.0
        tp, v = (M.h[i] + M.l[i] + M.c[i]) / 3, M.v[i]
        sv += v; sp += tp * v; sq += tp * tp * v
        m = sp / sv if sv else NAN; w = width * math.sqrt(max(sq / sv - m * m, 0)) if sv else NAN
        for o, x in zip(out, (m + w, m - w, m)): o.append(x)
    return Lines(None, "mid", high=S(out[0]), low=S(out[1]), mid=S(out[2]))


@ind
def prev_day():
    out = [[], [], []]; key = None; past = (NAN,) * 3; now = None
    for i in range(M.n):
        if M.t[i] // DAY != key:
            past = now or past; key = M.t[i] // DAY; now = (M.h[i], M.l[i], M.c[i])
        else: now = (max(now[0], M.h[i]), min(now[1], M.l[i]), M.c[i])
        for o, x in zip(out, past): o.append(x)
    return Lines(None, high=S(out[0]), low=S(out[1]), close=S(out[2]))


@ind
def opening_range(hours=4):
    up, dn = [], []; key = None
    for i in range(M.n):
        if M.t[i] // DAY != key: key = M.t[i] // DAY; a, b = -math.inf, math.inf
        forming = M.t[i] % DAY < hours * 3_600_000
        if forming: a, b = max(a, M.h[i]), min(b, M.l[i])
        up.append(NAN if forming or a == -math.inf else a); dn.append(NAN if forming or a == -math.inf else b)
    return Lines(None, up=S(up), down=S(dn))


@ind
def funding_yearly(hours=24):
    k = max(1, round(hours * 60 / M.minutes))
    return roll(S(M.f), k, lambda w: math.fsum(w) / hours * 24 * 365 * 100)


@ind
def squeeze(bars=20, width=2, channel=1.5):
    m, d, r = avg(price(), bars), dev(price(), bars), avg(true_ranges(), bars)
    on = S(1 if width * p < channel * q else 0 for p, q in zip(iter(d), iter(r)))
    box = (high(price("high"), bars) + low(price("low"), bars)) * 0.5
    gap = price() - (box + m) * 0.5
    return Lines(None, momentum=roll(gap, bars, fit_end), on=on)


# ---------------------------------------------------------------- crosses and rules
def cross_up(a, b):
    x = (lambda k: b[k]) if isinstance(b, S) else (lambda k: b)
    return a[-1] > x(-1) and a[-2] <= x(-2)


def cross_down(a, b):
    x = (lambda k: b[k]) if isinstance(b, S) else (lambda k: b)
    return a[-1] < x(-1) and a[-2] >= x(-2)


class Vote(int):
    side = True


def _filter(ok):
    v = Vote(1 if ok else 0); v.side = False; return v


def direction(x): return Vote(int(x.direction.last))
def above(x, level): v = x.last; return Vote(1 if v > level else -1 if v < 100 - level else 0)   # of an indicator from 0 to 100
def busy(times=1.5): return _filter(M.v[CUR - 1] > times * mean(M.v[CUR - 20:CUR]))


def agree(*votes):
    sides = [v for v in votes if v.side]
    return int(sides[0]) if sides and all(v == sides[0] for v in sides) and all(v == 1 for v in votes if not v.side) else 0


# ---------------------------------------------------------------- the bot
class Param:
    def __init__(self, value, lo=None, hi=None, **_): self.value = share(value)


def share(x): return float(x[:-1]) / 100 if isinstance(x, str) else x


class Cash(float):
    share = 1.0
    def __mul__(self, k): c = Cash(float(self) * k); c.share = self.share * k; return c
    __rmul__ = __mul__


class Bot:
    exit_when_rules_stop = False
    stop = take = None

    def __init__(self, **values):
        for k in dir(type(self)):
            p = getattr(type(self), k)
            if isinstance(p, Param): setattr(self, k, values.get(k, p.value))
        self._a = None; self._side = 0; self.orders = []

    position = property(lambda s: s._a.side)
    entry = property(lambda s: s._a.entry)
    bars_held = property(lambda s: s._a.held)
    cash = property(lambda s: Cash(s._a.balance))
    equity = property(lambda s: s._a.balance + s._a.open_result(M.c[CUR - 1]))
    bar_minutes = property(lambda s: M.minutes)
    funding = property(lambda s: price_of_funding())

    def buy(self, size=None, stop=None, take=None): self.orders.append((1, size, share(stop), share(take)))
    def sell(self, size=None, stop=None, take=None): self.orders.append((-1, size, share(stop), share(take)))
    def close(self, why=None): self.orders.append((0, why, None, None))
    def log(self, *_): pass

    def on_bar(self, bar):
        """A bot made of rules: it enters on the bar its signal turns to a side, and may leave when the rules stop."""
        now, before = self.signal(), self._side
        self._side = now
        if self.exit_when_rules_stop and self.position and now != self.position: self.close("Rules")
        if now and now != before and now != self.position: (self.buy if now == 1 else self.sell)(self.cash, self.stop, self.take)


def price_of_funding():
    if "funding" not in M.cache: M.cache["funding"] = (S(M.f), ())
    return M.cache["funding"][0]


# ---------------------------------------------------------------- money
class Account:
    """README, The bar engine's contract."""

    def __init__(self, cap, fee, lev):
        self.balance, self.fee, self.lev = cap, fee, lev
        self.side = 0; self.entry = NAN; self.held = 0; self.trades = []; self.dead = False

    def open_result(self, p): return self.side * self.q * (p - self.entry) if self.side else 0.0

    def usd(self, size):
        """What an order of this size is worth now."""
        part = self.balance * getattr(size, "share", 1.0) if size is None or isinstance(size, Cash) else self.balance * share(size) if isinstance(size, str) else float(size)
        return part * self.lev

    def open(self, i, side, size, stop, take, p):
        if self.dead or self.balance <= 0: return
        usd = self.usd(size)
        if 2 * usd * self.fee >= self.balance: return       # it cannot pay for getting in and out
        self.side, self.entry, self.q, self.held = side, p, usd / p, 0
        self.stop = p * (1 - side * stop) if stop else None
        self.take = p * (1 + side * take) if take else None
        self.now = dict(side=side, i=i, inp=p, q=self.q, fee=usd * self.fee, fund=0.0)
        self.balance -= usd * self.fee

    def ruin(self):
        """The price at which closing, fee paid, leaves nothing."""
        s, k = self.side, self.q
        return (k * self.entry - s * self.balance) / (k * (1 - s * self.fee))

    def shut(self, j, p, why):
        t = self.now; out = self.q * p * self.fee; gross = self.open_result(p)
        t.update(j=j, out=p, why=why, gross=gross, fee=t["fee"] + out)
        t["net"] = gross - t["fee"] - t["fund"]
        self.balance += gross - out
        self.dead = why == "Liquidated"
        if self.dead: self.balance = 0.0
        self.trades.append(t); self.side = 0; self.held = 0; self.entry = NAN


def run(source, market, cap=10_000.0, fee=0.00028, lev=1.0, i0=300, i1=None, params=None, name=None):
    """A bot file (its text) on a market: trades, the account at every close, the figures."""
    global M, CUR
    M = market; i1 = M.n if i1 is None else i1
    here = types.ModuleType("truefill"); here.__dict__.update({k: v for k, v in globals().items() if not k.startswith("__")})
    kept = sys.modules.get("truefill"); sys.modules["truefill"] = here
    try:
        ns = {"__name__": "second_user"}; exec(compile(source, "<bot>", "exec"), ns)
    finally:
        sys.modules.pop("truefill"); kept and sys.modules.__setitem__("truefill", kept)
    cls = ns[name] if name else next(v for v in ns.values() if isinstance(v, type) and issubclass(v, Bot) and v is not Bot)
    CUR = i0
    bot = cls(**(params or {})); a = bot._a = Account(cap, fee, lev); eq = []; count = dict(asked=0, held=0, room=0, unpaid=0)
    if hasattr(cls, "signal"):
        CUR = i0 - 1; bot._side = bot.signal()   # a signal that was there before the first bar is not a turn
    for i in range(i0, i1):
        CUR = i  # bars 0 .. i-1 have closed: the bot decides, bar i's open fills
        bot.orders = []
        bot.on_bar(types.SimpleNamespace(open=M.o[i - 1], high=M.h[i - 1], low=M.l[i - 1], close=M.c[i - 1], volume=M.v[i - 1], time=M.t[i - 1], index=i - 1))
        o = M.o[i]
        if a.side and a.side * o <= a.side * a.ruin(): a.shut(i, a.ruin(), "Liquidated")   # gone before any order could fill
        for side, size, stop, take in bot.orders:
            if side == 0:
                if a.side: a.shut(i, o, size or "Signal")
                continue
            count["asked"] += 1
            if side == a.side:       # held already: nothing happens. Was there money for more, to within 1%?
                count["held"] += 1
                count["room"] += a.usd(size) + a.q * a.entry <= 1.01 * a.balance * lev
                continue
            if a.side: a.shut(i, o, "Turn")
            a.open(i, side, size, stop, take, o)
            count["unpaid"] += not a.side
        if a.side:
            a.held += 1; s = a.side; worst, best = (M.l[i], M.h[i]) if s == 1 else (M.h[i], M.l[i])
            gone = a.ruin(); safe = a.stop is not None and s * min(s * a.stop, s * o) * s > s * gone
            if s * worst <= s * gone and not safe: a.shut(i, gone, "Liquidated")
            elif a.stop is not None and s * worst <= s * a.stop: a.shut(i, s * min(s * a.stop, s * o), "Stop")
            elif a.take is not None and s * best >= s * a.take: a.shut(i, a.take, "Take")
            else:
                f = M.f[i]; f = 0.0 if f != f else f
                paid = s * a.q * M.c[i] * f; a.now["fund"] += paid; a.balance -= paid
                if s * M.c[i] <= s * a.ruin(): a.shut(i, a.ruin(), "Liquidated")     # funding took the last of it
        eq.append(a.balance + a.open_result(M.c[i]))
    if a.side: a.shut(i1 - 1, M.c[i1 - 1], "End"); eq[-1] = a.balance
    return {"trades": a.trades, "eq": eq, "net": a.balance - cap, "n": len(a.trades), "orders": count, **figures(eq, cap, M.t[i0:i1])}


def figures(eq, cap, times):
    """The worst fall from a high, the deposit being the first high; the yearly Sharpe ratio."""
    top, dd = cap, 0.0
    for e in eq:
        top = max(top, e); dd = max(dd, 1 - e / top)
    return {"dd": dd, "sharpe": sharpe(eq, times)}


def sharpe(account, times):
    """The account looked at every 24 hours from the first bar on, 365 days a year, no riskless rate. The hours after the
    last whole day are the part of a day they are. A day without a candle is a day without a change."""
    end = times[-1]; looks = list(range(times[0], end, DAY)) + [end]
    at = [account[bisect.bisect_right(times, x) - 1] for x in looks]
    r = [(q / p - 1 if p > 0 else 0.0, (y - x) / DAY) for p, q, x, y in zip(at, at[1:], looks, looks[1:])]
    if len(r) < 2: return 0.0
    days = math.fsum(d for _, d in r); m = math.fsum(x for x, _ in r) / days
    sd = math.sqrt(math.fsum((x - m * d) ** 2 for x, d in r) / days)
    return m / sd * math.sqrt(365) if sd else 0.0
