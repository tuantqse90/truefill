from truefill import Bot, Param, price, sma


class ThreeBarsDown(Bot):
    """Three lower closes in a row inside an uptrend: buy the next open and hold a few bars. Three higher closes in a downtrend: sell."""

    market = "SOL"
    timeframe = "1h"

    trend = Param(100, 50, 200)
    hold = Param(5, 2, 24)
    stop = Param("3%")

    def on_bar(self, bar):
        c = price("close")
        fell = c[-1] < c[-2] < c[-3] < c[-4]
        rose = c[-1] > c[-2] > c[-3] > c[-4]
        up = bar.close > sma(self.trend).last

        if self.position == 0:
            if fell and up:
                self.buy(self.cash, stop=self.stop)
            if rose and not up:
                self.sell(self.cash, stop=self.stop)
        elif self.bars_held >= self.hold:
            self.close("Time")
