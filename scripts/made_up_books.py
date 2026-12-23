"""Makes the recordings the tests and the design's reference read. No venue's data is in them: every price, size and
trade comes from the number sequence below, so each run writes the same bytes.

    python3 -I scripts/made_up_books.py

* crates/fill/tests/fixtures/made_up_20s.tape       a whole book, then every level change and trade of 20 seconds
* crates/fill/tests/fixtures/made_up_75s.jsonl.gz   75 seconds shaped like Hyperliquid's messages: a whole book of 20
                                                    levels about every 18 s, trades between, and old trades first
* golden/ref/tape.js                                100 seconds as a grid, four looks a second (the book indicators)
"""
import gzip
import io
import json
import math
import os
import struct

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
T0 = 1_800_000_000_000
TICKS = 1000  # 0.001 a tick


class Numbers:
    """The same generator as `Rng` in crates/fill/tests/common."""

    def __init__(self, seed):
        self.v = seed

    def below(self, n):
        self.v = (self.v * 6364136223846793005 + 1442695040888963407) % (1 << 64)
        return (self.v >> 33) % n


class Market:
    """A book in ticks and thousandths of a coin. The price walks a tick at a time; a trade prints first and the book
    shows it a moment later, as on a venue."""

    def __init__(self, seed, mid, reach):
        self.r, self.mid, self.reach = Numbers(seed), mid, reach
        self.book = {1: {}, -1: {}}
        for k in range(1, reach + 1):
            for side in (1, -1):
                if k < 4 or self.r.below(5) > 0:
                    self.book[side][mid - side * k] = self.size(k)

    def size(self, k):
        big = 9 if self.r.below(23) == 0 else 1
        return (4_000 + self.r.below(30_000) + min(k, 40) * (500 + self.r.below(2_500))) * big

    def best(self, side):
        return max(self.book[1]) if side > 0 else min(self.book[-1])

    def move(self, step):
        """The price goes one tick up (1) or down (-1): the side in the way leaves, the other follows."""
        out, was = [], self.mid
        self.mid += step
        for p in [p for p in self.book[-step] if (p - self.mid) * step <= 0]:
            del self.book[-step][p]
            out.append((-step, p, 0))
        behind = was if self.best(step) != was else None
        if behind is not None:
            self.book[step][behind] = self.size(1)
            out.append((step, behind, self.book[step][behind]))
        far = self.mid + step * self.reach
        self.book[-step][far] = self.size(self.reach)
        out.append((-step, far, self.book[-step][far]))
        for p in [p for p in self.book[step] if abs(p - self.mid) > self.reach + 5]:
            del self.book[step][p]
            out.append((step, p, 0))
        return out

    def shuffle(self, n):
        """A few levels change their size, or leave, or come back. The best three of a side always stay."""
        out = []
        for _ in range(n):
            side = 1 if self.r.below(2) else -1
            k = 1 + (self.r.below(12) if self.r.below(3) else self.r.below(self.reach))
            p = self.mid - side * k
            if k > 3 and p in self.book[side] and self.r.below(4) == 0:
                del self.book[side][p]
                out.append((side, p, 0))
            else:
                self.book[side][p] = self.size(k)
                out.append((side, p, self.book[side][p]))
        return out

    def trade(self, side):
        """Somebody takes from the best price. Returns the trade and the change the book shows afterwards."""
        p = self.best(-side)
        there = self.book[-side][p]
        took = min(there, 11 + self.r.below(1 << self.r.below(16)))
        left = there - took
        if left == 0 and len(self.book[-side]) > 1:
            del self.book[-side][p]
        else:
            left = max(left, 1)
            self.book[-side][p] = left
        return (p, took, side), (-side, p, left)

    def lean(self, s):
        """Which way the price goes at second `s`: a fall in the middle, half of it back, else to and fro."""
        x = self.r.below(100)
        if s:
            return s if x < 55 else 0
        return 1 if x < 11 else -1 if x < 22 else 0


price = lambda p: p / TICKS
coins = lambda q: q / 1000


def var(v):
    out = bytearray()
    while v >= 0x80:
        out.append(v & 0x7F | 0x80)
        v >>= 7
    out.append(v)
    return bytes(out)


def tape_20s():
    """The bytes of `truefill_core::tape::encode`, first time against 0."""
    m = Market(20, 60_000, 90)
    out, last = bytearray(), 0
    pair = lambda p, q: struct.pack("<dd", price(p), coins(q))

    def put(tag, t, body):
        nonlocal last
        out.extend(bytes([tag]) + var(t - last) + body)
        last = t

    bids, asks = sorted(m.book[1].items(), reverse=True), sorted(m.book[-1].items())
    put(0, T0, var(len(bids)) + var(len(asks)) + b"".join(pair(p, q) for p, q in bids + asks))
    t = T0
    while True:
        t += 18 + m.r.below(45)
        if t > T0 + 19_900:
            break
        s = (t - T0) / 1000
        way = -1 if 8 <= s < 11 else 1 if 12 <= s < 14 else 0
        if m.r.below(4) == 0:
            (p, q, side), shown = m.trade(way or (1 if m.r.below(2) else -1))
            put(3 if side > 0 else 4, t, pair(p, q))
            t += 5 + m.r.below(20)
            put(1 if shown[0] > 0 else 2, t, pair(shown[1], shown[2]))
            t += 1
        step = m.lean(way)
        for side, p, q in (m.move(step) if step else []) + m.shuffle(2 + m.r.below(6)):
            put(1 if side > 0 else 2, t, pair(p, q))
    return bytes(out)


def messages_75s():
    m = Market(75, 60_000, 60)
    rows, tid = [], 1

    def one(t, p, q, side):
        nonlocal tid
        tid += 1
        return {"coin": "SOL", "side": "B" if side > 0 else "A", "px": f"{price(p):.3f}", "sz": f"{max(q, 10) / 1000:.2f}", "time": t, "tid": tid}

    def whole(t):
        side = lambda s: [{"px": f"{price(p):.3f}", "sz": f"{max(q, 10) / 1000:.2f}", "n": 1 + m.r.below(9)} for p, q in sorted(m.book[s].items(), reverse=s > 0)[:20]]
        rows.append([t + 200 + m.r.below(250), "H", {"channel": "l2Book", "data": {"coin": "SOL", "time": t, "levels": [side(1), side(-1)]}}])

    whole(T0)
    # the first message of trades repeats old ones
    rows.append([T0 + 460, "H", {"channel": "trades", "data": [one(T0 - 40_000 + k * 1_300, m.mid + (1 if k % 3 else -1), 200 + m.r.below(9_000), 1 if k % 3 else -1) for k in range(30)]}])
    t, book = T0, T0 + 18_100
    while t < T0 + 72_300:
        t += 7_200 if T0 + 40_000 < t < T0 + 43_500 else 600 + m.r.below(3_100)
        while book <= t:
            whole(book)
            book += 18_000 + m.r.below(400)
        for _ in range(m.r.below(6)):
            step = m.lean(0)
            if step:
                m.move(step)
        m.shuffle(6)
        many = []
        for _ in range(1 + (m.r.below(6) if m.r.below(5) == 0 else 0)):
            (p, q, side), _shown = m.trade(1 if m.r.below(2) else -1)
            many.append(one(t, p, q, side))
        rows.append([t + 150 + m.r.below(300), "H", {"channel": "trades", "data": many}])
    raw = io.BytesIO()
    with gzip.GzipFile(filename="", mode="wb", fileobj=raw, mtime=0) as z:
        z.write("".join(json.dumps(r, separators=(",", ":")) + "\n" for r in rows).encode())
    return raw.getvalue()


LETTERS = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz"
COLS, ROWS, LOOK = 400, 319, 250


def grid_100s():
    m = Market(100, 60_000, 150)
    lo = m.mid - ROWS // 2
    asks, bids, trades, looks = [], [], [], []
    letter = lambda q: LETTERS[min(61, max(1, round(math.log(coins(q) / 0.2) / math.log(1.2))))]
    for c in range(COLS):
        s = c * LOOK / 1000
        way = -1 if 38 <= s < 44 else 1 if 50 <= s < 54 else 0
        for _ in range(3):
            step = m.lean(way)
            if step:
                m.move(step)
        m.shuffle(8)
        if m.r.below(3) == 0:
            (p, q, side), _shown = m.trade(way or (1 if m.r.below(2) else -1))
            trades.append([c * LOOK + m.r.below(LOOK), p - lo, coins(q), side])
        asks.append(m.best(-1) - lo)
        bids.append(m.best(1) - lo)
        looks.append({p - lo: letter(q) for side in (1, -1) for p, q in m.book[side].items()})
    grid = "".join(looks[c].get(r, "0") for r in range(ROWS) for c in range(COLS))
    assert min(bids) > 0 and max(asks) < ROWS - 1
    head = json.dumps({"lo": lo, "t0": T0, "ba": asks, "bb": bids, "trades": trades}, separators=(",", ":"))
    return (f"const TAPE = {head};\nconst A62 = '{LETTERS}';\nconst GRID = '{grid}';\n"
            f"const TW = {COLS}, TH = {ROWS}; const lvl = (r, c) => A62.indexOf(GRID[r * TW + c]); "
            "const LV = Array.from({ length: 62 }, (_, i) => i ? 0.2 * 1.2 ** i : 0);\n").encode()


if __name__ == "__main__":
    for path, data in (("crates/fill/tests/fixtures/made_up_20s.tape", tape_20s()), ("crates/fill/tests/fixtures/made_up_75s.jsonl.gz", messages_75s()), ("golden/ref/tape.js", grid_100s())):
        with open(os.path.join(ROOT, path), "wb") as f:
            f.write(data)
        print(path, len(data), "bytes")
