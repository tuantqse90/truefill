from truefill import Bot, Param, bollinger


class BandBreakout(Bot):
    """A close outside the Bollinger band can start a run: go with it and leave at the middle line."""

    market = "SOL"
    timeframe = "1h"

    bars = Param(20, 10, 60)
    width = Param(2.0, 1.0, 3.5)

    def on_bar(self, bar):
        band = bollinger(self.bars, self.width)

        if bar.close > band.high.last:
            self.buy(self.cash)
        elif bar.close < band.low.last:
            self.sell(self.cash)
        elif self.position > 0 and bar.close < band.mid.last:
            self.close("Middle")
        elif self.position < 0 and bar.close > band.mid.last:
            self.close("Middle")
