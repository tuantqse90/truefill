"""True fill on Kuru against the chain itself, on its own: no code of Truefill, only Python's library.

    python3 scripts/second_real.py real.json          what `proof real` wrote (docs/real-orders.md): every real order
    python3 scripts/second_real.py run.json [24]      what `proof run` wrote on a Kuru market: that many bots' entries

Both end with 1 when anything differs. `check_all.sh --network` does the second one before a release.

**A real order.** It reads the receipt from Monad (what was filled, at what average price), asks the
market's contract what its book was one block earlier (`getL2Book`), walks through that book with the same coins, and
compares: side, coins, fills, levels, whether the order counts, and both prices to one part in a billion. Three small
reads an order, about five seconds.

**A bot's entry.** Bots send at a bar's open, so this is where a recording that runs ahead of its time shows. The
entry's price must be what the contract's own book pays for the same coins at one of the blocks of that second (or
the last one before it: the chain gives a block's time in whole seconds). A bot that turns around closes first, so the
coins of its close are taken from that book before the entry's. On 22 Dec 2026 a recorded book that held
the next change at every minute mark gave 18 of 24 here on MON, and 24 of 24 after its fix.
What it can not see: a book that runs ahead by less than the rest of its second. MON and WETH together make it a
good check, not a certain one.
"""
import http.client
import json
import random
import sys
import time
import urllib.request

RPC = "https://rpc.monad.xyz"
TRADES = "0xd126230928993abffb76b037ac3715a8c9048d698c12fc0b17b0bc7647c81b79"
# Kuru's account contract and withdrawal limiter, USDC, wrapped MON (docs.kuru.io)
OWN = {"0x264123a9b96cc1193944cc25c188f1bd3dfa670e", "0xf059f4aab49bd3afb62134145eeaf38fe103f0ea",
       "0x754704bc059f8c67012fed69bc8a327a5aafb603", "0x3bd359c1119da7da1d913d1c4d2b7c461115433a"}
# market -> (name, base token)
MARKETS = {
    "0xc9de998e272d59a19cea3783c8dd44f87a86405d": ("MON", "0x0000000000000000000000000000000000000000"),
    "0x8121ee960066e4344a213f9ac7502395502aee7a": ("WETH", "0xee8c0e9f1bffb4eb878d8f15f368a02a35481242"),
    "0xae8e0cf4a9ff696b5f6ec0b1339200eb4c09e422": ("cbBTC", "0xd18b7ec58cdf4876f6afebd3ed1730e4ce10414b"),
    "0x9d29630ae2dcf02cb0cf05e17f45d95f01f15798": ("XAUt0", "0x01bff41798a0bcf287b996046ca68b395dbc1071"),
    "0xf3fb2ec6ffb2a24506769bfaa3ad9b1eeb7d41eb": ("NVDAx", "0xc845b2894dbddd03858fd2d643b4ef725fe0849d"),
    "0xbb180c8b6d3ee0b4316b224c53b80dc4e354d24f": ("SPYx", "0x90a2a4c76b5d8c0bc892a69ea28aa775a8f2dd48"),
    "0xf884c7631a7150f28c139a3a9f8b669258b5b285": ("TSLAx", "0x8ad3c73f833d3f9a523ab01476625f269aeb7cf0"),
    "0xedf008258139ee23cf2bdb9c360f69131dc72708": ("QQQx", "0xa753a7395cae905cd615da0b82a53e0560f250af"),
    "0xed3727e833200c849fbd18e15ed0d091c9b0f3af": ("EWYx", "0x299c95eb52bfd5bc98d924bce17197b64864589b"),
    "0xf2f7aa2d909af0791cb32e1fabae84aa3ffd834a": ("ANTx", "0x909369940f22dc1c143ac78753a33f41597138b1"),
}
SAME = 1e-9


def ask(method, *params):
    return ask_all([(method, params)])[0]


def ask_all(calls):
    """The answers of one POST, in the order of its calls."""
    body = json.dumps([{"jsonrpc": "2.0", "id": i, "method": m, "params": p} for i, (m, p) in enumerate(calls)]).encode()
    why = ""
    for wait in (1, 4, 8, 12, 20):
        time.sleep(wait)
        try:
            head = {"content-type": "application/json", "user-agent": "Mozilla/5.0"}
            with urllib.request.urlopen(urllib.request.Request(RPC, body, head), timeout=60) as r:
                a = json.loads(r.read())
            if isinstance(a, list) and len(a) == len(calls) and all("result" in x for x in a):
                return [x["result"] for x in sorted(a, key=lambda x: x["id"])]
            why = str(a)[:200]
        # no line, a cut answer, or a page of HTML instead of JSON
        except (OSError, http.client.HTTPException, ValueError) as e:
            why = e
    sys.exit(f"Monad's RPC did not answer {calls[0][0]}: {why}")


def in_parts(calls, n):
    return [r for i in range(0, len(calls), n) for r in ask_all(calls[i:i + n])]


def word(b, at):
    return int.from_bytes(b[at:at + 32], "big")


def fills(data):
    """(a buy?, price, size) of the taker for every resting order a trade log names."""
    b = bytes.fromhex(data[2:])
    at = word(b, 128)
    for i in range(at + 32, at + 32 + word(b, at), 64):
        w = word(b, i)
        yield not w >> 200 & 1, w >> 168 & 0xFFFFFFFF, w >> 72 & (1 << 96) - 1


def book(answer):
    b = bytes.fromhex(answer[2:])
    lists = [[word(b, word(b, 32 * k) + 32 + 32 * i) for i in range(word(b, word(b, 32 * k)))] for k in range(4)]
    side = lambda p, s: [(x, y) for x, y in zip(p, s) if x and y]
    return sorted(side(*lists[:2]), reverse=True), sorted(side(*lists[2:]))


def book_call(market, block):
    return "eth_call", ({"to": market, "data": "0xb4cc4b1a" + f"{400:064x}"}, hex(block))


def seconds(blocks):
    return [int(h["timestamp"], 16) for h in in_parts([("eth_getBlockByNumber", (hex(b), False)) for b in blocks], 50)]


def entries(run, most):
    """Entries of the bots of a `proof run`, each against the contract's book of its moment."""
    market = next(m for m, (name, _) in MARKETS.items() if name == run["symbol"])
    units = bytes.fromhex(ask("eth_call", {"to": market, "data": "0x90c9427c"}, "latest")[2:])
    per_price, per_size = word(units, 0), word(units, 32)
    # a bot that turns around sends two orders of one side at one moment, the close first: what it took is gone for the entry
    before = lambda r, x: sum(y["q"] for y in r["rows"] if y["t_exit"] == x["t_entry"] and y["side"] == -x["side"])
    seen = {(x["t_entry"], x["side"], x["q"]): {**x, "before": before(r, x)} for r in run["runs"] for x in r["rows"]}
    rows = [seen[k] for k in sorted(seen)]
    rows = random.Random(run["made"]).sample(rows, min(most, len(rows)))
    # the block of every moment: a guess from the newest block, then corrected by the time each guess has
    now = int(ask("eth_blockNumber"), 16)
    at = seconds([now])[0]
    guess = [now - round((at - x["t_entry"] / 1000) / 0.302) for x in rows]
    for _ in range(7):
        guess = [g + round((x["t_entry"] / 1000 - s) / 0.302) for g, x, s in zip(guess, rows, seconds(guess))]
    near = range(-7, 8)
    times = seconds([g + d for g in guess for d in near])
    moments = []
    for i, x in enumerate(rows):
        same = [guess[i] + d for j, d in enumerate(near) if times[i * len(near) + j] == x["t_entry"] // 1000]
        if not same:
            sys.exit(f"no block found for the second {x['t_entry'] // 1000}")
        moments.append([same[0] - 1] + same)
    books = iter(in_parts([book_call(market, b) for m in moments for b in m], 8))
    wrong = 0
    for x, m in zip(rows, moments):
        gaps = []
        for bids, asks in [book(next(books)) for _ in m]:
            gone, left, paid = x["before"], x["q"], 0.0
            for price, size in asks if x["side"] == 1 else bids:
                size /= per_size
                took = min(size, gone)
                gone -= took
                q = min(size - took, left)
                left, paid = left - q, paid + q * price / per_price
                if left <= x["q"] * 1e-12:
                    gaps.append(abs(paid / x["q"] - x["entry"]) / x["entry"])
                    break
        ok = bool(gaps) and min(gaps) <= SAME
        wrong += not ok
        off = f"{min(gaps) * 1e4:.2f} bps off the chain's book" if gaps else "more than the chain's book held"
        print(f"{run['symbol']:<5} {x['t_entry']}  {'buy ' if x['side'] == 1 else 'sell'} {x['entry']:.8g}  {'equal' if ok else off}{' (after its close)' if x['before'] else ''}")
    print(f"\n{len(rows) - wrong} of {len(rows)} entries on the chain's own book")
    return wrong or not rows


def second(tx):
    r = ask("eth_getTransactionReceipt", tx)
    logs = [(x["address"].lower(), x["topics"][0] if x["topics"] else "", x["data"]) for x in r["logs"]]
    market = next(a for a, t, _ in logs if t == TRADES and a in MARKETS)
    name, token = MARKETS[market]
    units = bytes.fromhex(ask("eth_call", {"to": market, "data": "0x90c9427c"}, "latest")[2:])
    per_price, per_size = word(units, 0), word(units, 32)
    f = [x for a, t, d in logs if a == market and t == TRADES for x in fills(d)]
    buy, coins, cost = f[0][0], sum(x[2] for x in f), sum(x[1] * x[2] for x in f)
    block, index = int(r["blockNumber"], 16), int(r["transactionIndex"], 16)
    bids, asks = book(ask_all([book_call(market, block - 1)])[0])
    left, paid, levels = coins, 0, 0
    for price, size in asks if buy else bids:
        q = min(size, left)
        left, paid, levels = left - q, paid + q * price, levels + 1
        if not left:
            break
    others = {a for a, _, _ in logs} - {market, token, r["from"].lower()} - OWN
    here = ask("eth_getLogs", {"address": market, "fromBlock": hex(block), "toBlock": hex(block)})
    first = all(int(x["transactionIndex"], 16) >= index for x in here)
    return {"symbol": name, "block": block, "side": 1 if buy else -1, "fills": len(f), "levels": levels,
            "counted": not others and first, "coins": coins / per_size, "real": cost / coins / per_price,
            "true_fill": paid / (coins - left) / per_price if coins > left else None}


def main():
    data = json.load(open(sys.argv[1]))
    if "runs" in data:
        sys.exit(1 if entries(data, int(sys.argv[2]) if len(sys.argv) > 2 else 24) else 0)
    rows = [r for r in data["rows"] if "tx" in r]
    wrong = 0
    for r in rows:
        mine, bad = second(r["tx"]), []
        for k, v in mine.items():
            same = v == r[k] if v is None or r[k] is None or not isinstance(v, float) else abs(v - r[k]) <= SAME * abs(v)
            if not same:
                bad.append(f"{k}: proof {r[k]}, second {v}")
        wrong += bool(bad)
        print(f"{r['n']:>3}  {mine['symbol']:<5} {'buy ' if mine['side'] == 1 else 'sell'} {r['usd']:>10.2f}  {'; '.join(bad) or 'equal'}", flush=True)
    print(f"\n{len(rows) - wrong} of {len(rows)} orders equal in every figure")
    sys.exit(1 if wrong or not rows else 0)


main()
