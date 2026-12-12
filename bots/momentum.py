from truefill import Bot, Param, roc


class Momentum(Bot):
    """What went up keeps going up: long after a rise of a few percent over the last bars, short after a fall, flat in between."""

    market = "SOL"
    timeframe = "1h"

    bars = Param(48, 12, 200)
    move = Param(4.0, 1.0, 15.0)

    def on_bar(self, bar):
        change = roc(self.bars).last  # in percent

        if change > self.move:
            self.buy(self.cash)
        elif change < -self.move:
            self.sell(self.cash)
        else:
            self.close("Quiet")
