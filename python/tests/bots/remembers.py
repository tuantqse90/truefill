from truefill import Bot, Param

asked = []


class Remembers(Bot):
    """Buys the highest close it has seen. It keeps the closes in a list of the class and counts its bars in a list of the file."""

    hold = Param(10, 5, 50)
    seen = []

    def on_bar(self, bar):
        asked.append(bar.index)
        if self.position == 0 and self.seen and bar.close > max(self.seen) and len(asked) < 10_000:
            self.buy(self.cash)
        if self.position and self.bars_held >= self.hold:
            self.close()
        self.seen.append(bar.close)
