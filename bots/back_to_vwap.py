from truefill import Bot, Param, vwap_bands


class BackToVwap(Bot):
    """VWAP is the day's average price paid. Buy far below it, sell far above it, close when price is back at VWAP."""

    market = "SOL"
    timeframe = "1h"

    width = Param(2.0, 1.0, 3.5)
    stop = Param("2%")

    def on_bar(self, bar):
        band = vwap_bands("day", self.width)

        if self.position == 0:
            if bar.close < band.low.last:
                self.buy(self.cash, stop=self.stop)
            if bar.close > band.high.last:
                self.sell(self.cash, stop=self.stop)
        elif self.position > 0 and bar.close >= band.mid.last:
            self.close("At VWAP")
        elif self.position < 0 and bar.close <= band.mid.last:
            self.close("At VWAP")
