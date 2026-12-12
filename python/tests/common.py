"""Shared by the tests: the golden SOL H1 dataset as a session."""

import json
import os

from truefill import Session

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))


def golden(name):
    p = os.path.join(ROOT, "golden", "out", name)
    if not os.path.exists(p):
        raise SystemExit(f"{p} is missing: run `node golden/export.mjs` in packages/truefill")
    return json.load(open(p))


def nan(v):
    return float("nan") if v is None else v


def sol() -> Session:
    g = golden("sol_h1.json")
    rows, fund, vol = g["bars"], [nan(x) for x in g["fund"]], [nan(x) for x in g["vol"]]
    col = lambda k: [float(r[k]) for r in rows]
    c = col(4)
    v = [(vol[i] if i < len(vol) else float("nan")) * 1000 / c[i] for i in range(len(rows))]
    return Session.from_columns(col(0), col(1), col(2), col(3), c, v, {"f": fund})


def close(a, b, rel=1e-9):
    return abs(a - b) <= rel * max(abs(a), abs(b), 1.0)
