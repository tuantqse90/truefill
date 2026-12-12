"""The Python library against the design's own runs. Run: .venv/bin/python python/tests/test_golden.py"""

import os
import sys
import time

sys.path.insert(0, os.path.dirname(__file__))
from common import ROOT, close, golden, sol  # noqa: E402

import truefill as tf  # noqa: E402

BOTS = os.path.join(ROOT, "bots")
failed = []


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + (("  " + detail) if detail else ""))
    if not ok:
        failed.append(name)


def same_run(name, r, w):
    ok = all(close(r[k], w[k]) for k in ("net", "dd", "sharpe", "pf", "win", "fees", "fund")) and r["n"] == w["n"]
    if ok:
        for t, x in zip(r["trades"], w["trades"]):
            if not (t["side"] == x["side"] and t["i"] == x["i"] and t["j"] == x["j"] and all(close(t[k], x[k]) for k in ("inp", "out", "q", "gross", "fee", "fund", "net")) and t["why"] == x["why"]):
                ok = False
                break
    check(name, ok, f'{r["net"]:.2f} / {r["n"]} (want {w["net"]:.2f} / {w["n"]})')


s = sol()
g = golden("macross.json")
n, sp = s.bars, g["split"]

# 1. the two bots of the design, on all three ranges
for key, file in (("plain", "ma_cross.py"), ("trend", "ma_cross_trend.py")):
    for rg, a, b in (("all", 300, n), ("search", 300, sp), ("unseen", sp, n)):
        same_run(f"{file} {rg}", tf.test(os.path.join(BOTS, file), s, i0=a, i1=b), g["runs"][f"{key}_{rg}"])

r = tf.test(os.path.join(BOTS, "ma_cross.py"), s)
check("MaCross is +$5,066.73 in 118 trades", f'{r["net"]:.2f}' == "5066.73" and r["n"] == 118)

# 2. the optimise grid of the design
t0 = time.time()
rows = tf.optimise(os.path.join(BOTS, "ma_cross.py"), s, {"fast": list(range(5, 61, 5)), "slow": list(range(40, 261, 20))}, i1=sp)
want = {(x[0], x[1]): x for x in g["grid"]}
check("optimise grid, 144 runs", len(rows) == 144 and all(close(q["net"], want[(q["params"]["fast"], q["params"]["slow"])][2]) and q["n"] == want[(q["params"]["fast"], q["params"]["slow"])][3] for q in rows),
      f"{time.time() - t0:.2f} s")

# 3. the twelve ready-made sets, written as rule bots the way "Make it a bot" writes them
c = golden("combos.json")
for i, st in enumerate(c["sets"]):
    fns = sorted({x["py"].split("(")[0] for x in st["rules"]} | {x["py"].split("(")[1] if x["way"] != "busy" else "busy" for x in st["rules"]})
    code = f'from truefill import Bot, agree, most, {", ".join(fns)}\n\nclass Set{i}(Bot):\n    stop = "2%"\n    take = "4%"\n\n    def signal(self):\n        return agree(\n' + "".join(f'            {x["py"]},\n' for x in st["rules"]) + "        )\n"
    ns = {}
    exec(compile(code, f"<set {i}>", "exec"), ns)
    r = tf.test(ns[f"Set{i}"], s)
    w = st["all"]
    check(f'set {i + 1:2} {st["name"]}', close(r["net"], w["net"]) and r["n"] == w["n"], f'{r["net"]:.0f} / {r["n"]} (want {w["net"]:.0f} / {w["n"]})')

# 4. errors name the file and the line
bad = os.path.join(ROOT, "python", "tests", "bots", "bad_attribute.py")
try:
    tf.test(bad, s)
    check("an error is raised", False)
except Exception as e:  # noqa: BLE001
    from truefill._run import explain
    x = explain(e, bad)
    check("error names file, line, function", x["type"] == "AttributeError" and x["file"] == bad and x["line"] == 9 and x["function"] == "on_bar", str({k: x[k] for k in ("type", "line", "function", "message")}))

# 5. an indicator that reads the future is refused inside a bot
try:
    tf.test(os.path.join(ROOT, "python", "tests", "bots", "peeks.py"), s)
    check("zigzag is refused in a bot", False)
except ValueError as e:
    check("zigzag is refused in a bot", "can not use it" in str(e), str(e))

# 6. Ichimoku's lagging line is the close of 26 bars later: a bot is not handed it. The anchored VWAP moves its
#    anchor with the newest bar: a bot can not call it.
lag = os.path.join(ROOT, "python", "tests", "bots", "lagging.py")
try:
    tf.test(lag, s)
    check("no lagging line, no anchored VWAP in a bot", False)
except Exception as e:  # noqa: BLE001
    check("no lagging line, no anchored VWAP in a bot", isinstance(e, ValueError) and "vwap_from() reads bars" in str(e), f"{type(e).__name__}: {e}")

# 7. a Param that takes the name of something a bot already has is refused with a sentence
try:
    tf.load(os.path.join(ROOT, "python", "tests", "bots", "param_signal.py"))
    check("a Param called signal is refused", False)
except Exception as e:  # noqa: BLE001
    text = str(e) + str(e.__cause__ or "")
    check("a Param called signal is refused", "can not be called signal" in text, text)

print()
print("FAILED: " + ", ".join(failed) if failed else "all passed")
sys.exit(1 if failed else 0)
