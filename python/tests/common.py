"""Shared by the tests: the golden SOL H1 dataset as a session."""

import json
import os
import random

from truefill import Session

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


def golden(name):
    p = os.path.join(ROOT, "golden", "out", name)
    if not os.path.exists(p):
        raise SystemExit(f"{p} is missing: run `node golden/export.mjs` in packages/truefill")
    return json.load(open(p))


def nan(v):
    return float("nan") if v is None else v


#: The figures of other venues eleven indicators read, by series: what each is around, and how far from it. Made up.
FIGURES = {"f2": (0.0, 0.002), "oi": (1e7, 1e6), "ls": (60, 10), "top": (55, 10), "buy": (3e5, 2e5), "sell": (3e5, 2e5), "pr": (-0.03, 0.05)}


def sol(figures=True) -> Session:
    g = golden("sol_h1.json")
    rows, fund, vol = g["bars"], [nan(x) for x in g["fund"]], [nan(x) for x in g["vol"]]
    col = lambda k: [float(r[k]) for r in rows]
    c = col(4)
    v = [(vol[i] if i < len(vol) else float("nan")) * 1000 / c[i] for i in range(len(rows))]
    r = random.Random(904)
    more = {k: [mid + reach * r.uniform(-1, 1) for _ in rows] for k, (mid, reach) in FIGURES.items()} | {"c2": [x * (1 + r.uniform(-1, 1) / 1000) for x in c]}
    return Session.from_columns(col(0), col(1), col(2), col(3), c, v, {"f": fund} | (more if figures else {}))


def close(a, b, rel=1e-9):
    return abs(a - b) <= rel * max(abs(a), abs(b), 1.0)
