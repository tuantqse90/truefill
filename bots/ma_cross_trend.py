from truefill import Bot, Param, ema, cross_up, cross_down


class MaCrossTrend(Bot):
    """MaCross that only trades with a slow trend line."""

    market = "SOL"
    timeframe = "1h"

    fast = Param(15, 5, 60)
    slow = Param(140, 40, 260)
    stop = Param("2%")
    take = Param("4%")
    trend = Param(480, 240, 960)

    def on_bar(self, bar):
        fast = ema(self.fast)
        slow = ema(self.slow)
        up = bar.close > ema(self.trend).last

        if cross_up(fast, slow):
            self.close("Cross")
            if up:
                self.buy(self.cash, stop=self.stop, take=self.take)

        if cross_down(fast, slow):
            self.close("Cross")
            if not up:
                self.sell(self.cash, stop=self.stop, take=self.take)
