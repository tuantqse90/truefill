from truefill import Bot, Param, rsi, sma


class DipInATrend(Bot):
    """Larry Connors' short dip: in an uptrend buy when the 2 bar RSI is very low and sell the first strength. Mirrored in a downtrend."""

    market = "SOL"
    timeframe = "1h"

    trend = Param(200, 50, 200)
    low = Param(10, 2, 25)
    leave = Param(5, 3, 15)
    stop = Param("4%")

    def on_bar(self, bar):
        up = bar.close > sma(self.trend).last
        quick = rsi(2).last
        short_average = sma(self.leave).last

        if self.position == 0:
            if up and quick < self.low:
                self.buy(self.cash, stop=self.stop)
            if not up and quick > 100 - self.low:
                self.sell(self.cash, stop=self.stop)
        elif self.position > 0 and bar.close > short_average:
            self.close("Strength")
        elif self.position < 0 and bar.close < short_average:
            self.close("Weakness")
