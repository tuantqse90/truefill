"""From transaction links to the order lines `proof real` reads (docs/real-orders.md). Python's library only.

    python3 scripts/real_orders.py links.txt > orders.txt

One link or hash a line, `kuru` or `hl` before it. A Kuru order is read by `proof real` from the chain itself, so its
line only passes through. A Hyperliquid order is looked up at the venue: when it came, what it filled, when it was
cancelled. `hl <link> 60` takes this order and every other one the same account sent in the 60 minutes after it.
The account is asked for and never written: a line holds the market, the side, the size, the price and the times.
An order that never came to the book (refused, nothing filled) is a line with a `#` and the reason.
"""
import json
import re
import sys
import time
import urllib.request

INFO = "https://api.hyperliquid.xyz/info"
EXPLORER = "https://rpc.hyperliquid.xyz/explorer"
# a resting order of the plan is cancelled after ten minutes; one that filled is looked at for as long
LIFE_MS = 600_000


def ask(url, body):
    for wait in (2, 5, 15, 30, None):
        try:
            time.sleep(1)
            q = urllib.request.Request(url, json.dumps(body).encode(), {"content-type": "application/json", "user-agent": "Mozilla/5.0"})
            return json.loads(urllib.request.urlopen(q, timeout=30).read())
        except (OSError, ValueError) as e:
            if wait is None:
                sys.exit(f"no answer from {url}: {e}")
            time.sleep(wait)


def taker(fills, name):
    if len({x["time"] for x in fills}) > 1:
        return f"# {name}: filled partly at once and partly later, not one kind of order"
    f = fills[0]
    coins = sum(float(x["sz"]) for x in fills)
    avg = sum(float(x["sz"]) * float(x["px"]) for x in fills) / coins
    return f"hyperliquid,{f['coin']},{'buy' if f['side'] == 'B' else 'sell'},{coins:.10g},{avg:.12g},{f['time']}   # {len(fills)} fill(s), fee ${sum(float(x['fee']) for x in fills):.4f}"


def line(o, how, fills, now):
    """One order of the venue's history (`how`: each status it had and when) and its fills, as a line."""
    side, t, name = "buy" if o["side"] == "B" else "sell", o["timestamp"], f"{o['coin']} {o['origSz']} at {o['limitPx']}"
    bad = [s for s in how if s.endswith("Rejected")]
    if bad and not fills:
        return f"# {name}: {bad[0]}, it never came to the book"
    if fills and (o["tif"] in ("Ioc", "FrontendMarket") or min(x["time"] for x in fills) <= t):
        return taker(fills, name)
    filled = how.get("filled")
    gone = min([v for s, v in how.items() if s.lower().endswith("canceled")] + [t + LIFE_MS])
    if filled is None and gone > now:
        return f"# {name}: still on the book, ask again later"
    return f"hyperliquid-limit,{o['coin']},{side},{o['limitPx']},{o['origSz']},{t},{max(gone, filled or 0)},{filled or '-'}"


def hyperliquid(tx, minutes):
    d = ask(EXPLORER, {"type": "txDetails", "hash": tx})["tx"]
    if d.get("error") or not d["action"].get("orders"):
        return [f"# {tx}: {d.get('error') or 'not an order'}"]
    who, t0, now = d["user"], d["time"], time.time() * 1000
    t1 = t0 + int(minutes * 60_000)
    seen = {}
    for x in ask(INFO, {"type": "historicalOrders", "user": who}):
        if t0 <= x["order"]["timestamp"] <= t1:
            o, how = seen.setdefault(x["order"]["oid"], (x["order"], {}))
            how[x["status"]] = x["statusTimestamp"]
    fills = {}
    for x in ask(INFO, {"type": "userFillsByTime", "user": who, "startTime": t0 - 1, "endTime": t1 + LIFE_MS}):
        fills.setdefault(x["oid"], []).append(x)
    # the history holds an account's last 2,000 orders; the fills go back further
    if not seen and not minutes:
        mine = [x for f in fills.values() for x in f if x["hash"] == tx]
        if mine:
            return [taker(mine, tx)]
    if not seen:
        return [f"# {tx}: the venue's history does not show this order"]
    return [line(o, how, fills.get(oid, []), now) for oid, (o, how) in sorted(seen.items())]


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    for text in open(sys.argv[1]):
        m = re.match(r"\s*(kuru|hl)\b.*?(0x[0-9a-fA-F]{64})\s*(\d*)", text)
        if m:
            print(*([f"kuru,{m[2]}"] if m[1] == "kuru" else hyperliquid(m[2], int(m[3] or 0))), sep="\n", flush=True)
        elif text.strip() and not text.lstrip().startswith("#"):
            print("# not read: a line is `kuru <link>` or `hl <link>`")


main()
