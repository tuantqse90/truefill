"""Pack the market the app ships with (SOL on Lighter, 1 hour, 400 days to 11 Dec 2026) from the golden files.

    node golden/export.mjs && python3 -I scripts/pack_sample.py

Writes crates/host/assets/sample_sol_lighter_1h.tfd: bars, volume in coins, funding in percent per bar, and for the
last 1,200 hours the series the perps indicators read (the other venue's funding and close, open interest, …).
"""
import json
import os
import struct

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
s = json.load(open(os.path.join(ROOT, "golden/out/sol_h1.json")))
g = json.load(open(os.path.join(ROOT, "golden/out/ind.json")))["data"]
nan = float("nan")
num = lambda x: nan if x is None else float(x)
bars = s["bars"]
n = len(bars)
close = [float(r[4]) for r in bars]
cols = {"t": [float(r[0]) for r in bars], "o": [float(r[1]) for r in bars], "h": [float(r[2]) for r in bars], "l": [float(r[3]) for r in bars], "c": close,
        "v": [num(s["vol"][i]) * 1000 / close[i] if i < len(s["vol"]) else nan for i in range(n)], "f": [num(x) for x in s["fund"]]}
at = {int(t): k for k, t in enumerate(g["t"])}
for key, ys in sorted(g["x"].items()):
    if key == "f":
        continue
    cols[key] = [num(ys[at[int(r[0])]]) if int(r[0]) in at else nan for r in bars]
head = json.dumps({"n": n, "cols": list(cols), "meta": {"venue": "lighter", "symbol": "SOL", "tf": "1h", "sample": True}}).encode()
out = os.path.join(ROOT, "crates/host/assets/sample_sol_lighter_1h.tfd")
with open(out, "wb") as f:
    f.write(b"TFD1" + struct.pack("<I", len(head)) + head)
    for ys in cols.values():
        f.write(struct.pack(f"<{n}d", *ys))
print(out, os.path.getsize(out), "bytes,", n, "bars,", list(cols))
