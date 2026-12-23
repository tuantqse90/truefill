"""The Hyperliquid rows of `proof real` worked out again, on their own: no code of Truefill, only Python's library and
the raw messages `scripts/listen_hl.mjs` wrote.

    python3 scripts/second_hl.py real.json raw.jsonl

**A taker order.** The newest book the venue showed with a time before the order's, walked with the same coins. The
venue sends a deep book (20 levels a side) now and then and a short one (5) about twice a second: the short one counts
as far as it reaches, the deep one below it. What public trades took after that book is not there to be taken again:
the levels better than the trade's price are gone, its own has that much less. The candle price is the last public
trade before the order's time. Every figure has to be the same to one part in a billion.

**A limit order.** It stands behind everything the last book before it showed at its price. A public trade at its
price takes from the front. When the book shows less there than the trades explain, somebody left, and a book of
levels does not say who: worked out twice, once as if all who left stood ahead (the earliest, as far as two books a
second tell) and once as if none did while others were left (the latest). It fills when the trades have gone through it, when one trades beyond
its price, or when the other side stands at it. Truefill's answer has to lie between the two, five seconds allowed.

Ends with 1 when a row differs.
"""
import json
import sys

SAME = 1e-9
SHORT = 5


def load(path):
    books, trades, seen = {}, {}, set()
    for text in open(path):
        try:
            m = json.loads(text).get("m") or {}
        except ValueError:
            continue
        d = m.get("data")
        if m.get("channel") == "l2Book":
            side = [[(float(x["px"]), float(x["sz"])) for x in s] for s in d["levels"]]
            books.setdefault(d["coin"], []).append((d["time"], side))
        elif m.get("channel") == "trades":
            for x in d:
                if x["tid"] not in seen:
                    seen.add(x["tid"])
                    trades.setdefault(x["coin"], []).append((x["time"], x["tid"], float(x["px"]), float(x["sz"]), 1 if x["side"] == "B" else -1))
    return {c: sorted(b, key=lambda x: x[0]) for c, b in books.items()}, trades


def before(books, t):
    """When, and bids and asks, as last shown before `t`: the short book on top of the deep one."""
    deep = next((b for b in reversed(books) if b[0] < t and max(map(len, b[1])) > SHORT), None)
    top = next((b for b in reversed(books) if b[0] < t and max(map(len, b[1])) <= SHORT), None)
    if not top or (deep and deep[0] > top[0]):
        return deep[0], deep[1]
    if not deep:
        return top[0], top[1]
    out = []
    for k in (0, 1):
        new, old = top[1][k], deep[1][k]
        rest = [x for x in old if len(new) == SHORT and (x[0] < new[-1][0] if k == 0 else x[0] > new[-1][0])]
        out.append(new + rest)
    return top[0], out


def taker(r, books, trades):
    left, paid, levels = r["coins"], 0.0, 0
    shown, sides = before(books, r["t"])
    book = dict(sides[1 if r["side"] == 1 else 0])
    for when, _, price, size, side in trades:
        if side == r["side"] and shown < when < r["t"]:
            book = {p: q - (size if p == price else 0.0) for p, q in book.items() if (p >= price if side == 1 else p <= price)}
    for price, size in sorted(((p, q) for p, q in book.items() if q > 1e-12), reverse=r["side"] == -1):
        q = min(size, left)
        left, paid, levels = left - q, paid + q * price, levels + 1
        if left <= r["coins"] * 1e-12:
            break
    # the last trade: of one time stamp, the one the stream sent last
    last = [x for x in trades if x[0] < r["t"]]
    newest = max((x[0] for x in last), default=None)
    candle = [x[2] for x in last if x[0] == newest]
    mine = {"levels": levels, "true_fill": paid / (r["coins"] - left)}
    bad = [f"{k}: proof {r[k]}, second {v}" for k, v in mine.items() if abs(v - r[k]) > SAME * abs(v)]
    if r["candle"] not in candle:
        bad.append(f"candle: proof {r['candle']}, second {candle[-1:]}")
    return bad


def fills(r, books, trades, first):
    """When a limit order fills, or None. `first`: whoever left without a trade stood ahead of it."""
    side, price, left = r["side"], r["price"], r["coins"]
    mine, other = (0, 1) if side == 1 else (1, 0)
    level = ahead = dict(before(books, r["placed"])[1][mine]).get(price, 0.0)
    beyond = lambda x: x < price if side == 1 else x > price
    moments = [(x[0], 0, x) for x in trades if r["placed"] <= x[0] <= r["ended"]] + [(b[0], 1, b[1]) for b in books if r["placed"] < b[0] <= r["ended"]]
    for t, kind, x in sorted(moments, key=lambda m: m[:2]):
        if kind == 0:
            if x[4] == side:
                continue
            if beyond(x[2]):
                return t
            if x[2] == price:
                use = min(ahead, x[3])
                ahead, left, level = ahead - use, left - (x[3] - use), max(level - x[3], 0.0)
                if left <= r["coins"] * 1e-9:
                    return t
        else:
            if x[other] and (x[other][0][0] == price or beyond(x[other][0][0])):
                return t
            # a price below the short book is not shown, so nothing is learned about it
            if x[mine] and (len(x[mine]) < SHORT or (price >= x[mine][-1][0] if side == 1 else price <= x[mine][-1][0])):
                now = dict(x[mine]).get(price, 0.0)
                if first:
                    ahead = max(ahead - max(level - now, 0.0), 0.0)
                ahead, level = min(ahead, now), now
    return None


def limit(r, books, trades):
    early, late = fills(r, books, trades, True), fills(r, books, trades, False)
    theirs, never = r["true_filled"], float("inf")
    t = never if theirs is None else theirs
    if (never if early is None else early) - 5_000 <= t <= (never if late is None else late) + 5_000:
        return []
    return [f"filled: proof {theirs}, second between {early} and {late}"]


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    books, trades = load(sys.argv[2])
    rows = [r for r in json.load(open(sys.argv[1]))["rows"] if r.get("venue") == "hyperliquid"]
    wrong = 0
    for r in rows:
        c = r["symbol"]
        bad = (limit if r["kind"] == "limit" else taker)(r, books.get(c, []), trades.get(c, []))
        wrong += bool(bad)
        print(f"{r['n']:>3}  {c:<5} {r['kind']:<5} {'buy ' if r['side'] == 1 else 'sell'} {r['usd']:>9.2f}  {'; '.join(bad) or 'equal'}")
    print(f"\n{len(rows) - wrong} of {len(rows)} orders the same in both")
    sys.exit(1 if wrong or not rows else 0)


main()
