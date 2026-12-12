from truefill import Bot, Param, sma


class AboveTheAverage(Bot):
    """The oldest trend rule: hold while price is above its long average, stand aside while it is below. Never short."""

    market = "SOL"
    timeframe = "1h"

    bars = Param(200, 50, 200)

    def on_bar(self, bar):
        if bar.close > sma(self.bars).last:
            self.buy(self.cash)
        else:
            self.close("Under the average")
