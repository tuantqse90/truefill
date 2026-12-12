from truefill import Bot, Param, cross_down, cross_up, rsi


class RsiBounce(Bot):
    """Buy when RSI climbs back out of the low zone, sell when it drops back out of the high zone. Out at 50."""

    market = "SOL"
    timeframe = "1h"

    bars = Param(14, 5, 30)
    low = Param(30, 10, 40)
    high = Param(70, 60, 90)
    stop = Param("3%")

    def on_bar(self, bar):
        r = rsi(self.bars)

        if cross_up(r, self.low):
            self.buy(self.cash, stop=self.stop)
        elif cross_down(r, self.high):
            self.sell(self.cash, stop=self.stop)
        elif self.position > 0 and r.last > 50:
            self.close("Middle")
        elif self.position < 0 and r.last < 50:
            self.close("Middle")
