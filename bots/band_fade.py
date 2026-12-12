from truefill import Bot, Param, bollinger


class BackToTheMiddle(Bot):
    """Price outside the Bollinger band tends to come back: buy under the low band, sell over the high one, out at the middle."""

    market = "SOL"
    timeframe = "1h"

    bars = Param(20, 10, 60)
    width = Param(2.0, 1.0, 3.5)
    stop = Param("3%")

    def on_bar(self, bar):
        band = bollinger(self.bars, self.width)

        if self.position == 0:
            if bar.close < band.low.last:
                self.buy(self.cash, stop=self.stop)
            if bar.close > band.high.last:
                self.sell(self.cash, stop=self.stop)
        elif self.position > 0 and bar.close >= band.mid.last:
            self.close("Middle")
        elif self.position < 0 and bar.close <= band.mid.last:
            self.close("Middle")
