"""The sample the app ships with (or any .tfd), as a CSV of candles for `truefill test --data`.

    <a Python with the library> -I scripts/sample_csv.py crates/host/assets/sample_sol_lighter_1h.tfd SOL_1H.csv

A CSV has no funding, so MaCross makes +$5,181.41 in 118 trades on it, not the sample's +$5,066.73.
"""

import sys

import truefill

s = truefill.Session.load(sys.argv[1])
with open(sys.argv[2], "w") as f:
    f.write("time,open,high,low,close,volume\n")
    for t, o, h, l, c, v in zip(*(s.column(k) for k in ("time", "open", "high", "low", "close", "volume"))):
        f.write(f"{int(t)},{float(o)!r},{float(h)!r},{float(l)!r},{float(c)!r},{float(v)!r}\n")
