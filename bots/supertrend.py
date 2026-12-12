from truefill import Bot, Param, supertrend


class Supertrend(Bot):
    """Always in the market on Supertrend's side: long while price is over the line, short while it is under."""

    market = "SOL"
    timeframe = "1h"

    bars = Param(10, 5, 30)
    width = Param(3.0, 1.0, 6.0)

    def on_bar(self, bar):
        side = supertrend(self.bars, self.width).direction.last

        if side > 0:
            self.buy(self.cash)
        if side < 0:
            self.sell(self.cash)
