"""Makes the per-bar series the perps indicators are tested on: open interest, long shares, taker volume, premium, a
second venue's funding and its price. No venue's data is in them: every figure comes from the number sequence below, so
each run writes the same bytes. They go with the 1,200 bars of golden/ref/ind_data.js in the tests only; the sample
market the app ships carries none of them.

    python3 -I scripts/made_up_series.py

* golden/ref/ind_series.js    eight series of 1,200 bars. `gap` is the distance of the second price from the bar's
                              close, in hundredths of a basis point: golden/export.mjs makes the price of it
"""
import os

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
BARS = 1200
FIRST = 1      # like the recorded kind: the first bar has none
SHORT = 483    # and what a venue keeps for 30 days begins later


class Numbers:
    """The same generator as in made_up_books.py."""

    def __init__(self, seed):
        self.v = seed

    def below(self, n):
        self.v = (self.v * 6364136223846793005 + 1442695040888963407) % (1 << 64)
        return (self.v >> 33) % n

    def about(self, reach):
        """A whole number from -reach to reach, the middle more often."""
        return (self.below(reach + 1) + self.below(reach + 1)) - reach


def walk(r, start, step, low, high, back):
    """A figure that wanders and is pulled back to where it started: one bar after another, in whole numbers."""
    x, out = start, []
    for _ in range(BARS):
        x += r.about(step) + (start - x) // back
        x = max(low, min(high, x))
        out.append(x)
    return out


def takers(r, lean):
    """Coins bought or sold at the market: quiet and busy hours, and now and then a burst."""
    out = []
    for i in range(BARS):
        busy = 120_000 + 90_000 * min(i % 24, 24 - i % 24) // 12
        burst = 6 if r.below(40) == 0 else 1
        out.append((busy // 2 + r.below(busy)) * burst * (100 + lean[i]) // 100)
    return out


def base36(n):
    if n == 0:
        return "0"
    digits, m = "", abs(n)
    while m:
        digits = "0123456789abcdefghijklmnopqrstuvwxyz"[m % 36] + digits
        m //= 36
    return "-" + digits if n < 0 else digits


def pack(rows, first):
    return ",".join("" if i < first else base36(x) for i, x in enumerate(rows))


def main():
    r = Numbers(904)
    lean = walk(r, 0, 9, -30, 30, 12)
    series = [
        ("f2", walk(r, 60, 60, -2_500, 2_500, 14), FIRST, 100_000),
        ("gap", walk(r, 0, 90, -1_200, 1_200, 6), FIRST, 1),
        ("oi", walk(r, 9_400_000, 60_000, 6_000_000, 13_000_000, 90), SHORT, 1),
        ("ls", walk(r, 6_900, 45, 4_000, 8_800, 60), SHORT, 100),
        ("top", walk(r, 5_700, 40, 4_000, 8_000, 60), SHORT, 100),
        ("buy", takers(r, lean), FIRST, 1),
        ("sell", takers(r, [-x for x in lean]), FIRST, 1),
        ("pr", walk(r, -30_000, 14_000, -160_000, 120_000, 10), FIRST, 1_000_000),
    ]
    with open(os.path.join(ROOT, "golden/ref/ind_series.js"), "w", encoding="utf-8", newline="\n") as f:
        f.write("// Made up by scripts/made_up_series.py: no venue's figures.\nconst IM = {\n")
        for name, rows, first, k in series:
            f.write(f"  {name}: dec2('{pack(rows, first)}', {k}),\n")
        f.write("};\n")


if __name__ == "__main__":
    main()
