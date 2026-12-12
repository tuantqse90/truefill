from truefill import Bot, Param, ema, cross_up, cross_down


class MaCross(Bot):
    """Two averages. Buy when the fast one crosses above the slow one, sell when it crosses below."""

    market = "SOL"
    timeframe = "1h"

    fast = Param(15, 5, 60)
    slow = Param(140, 40, 260)
    stop = Param("2%")
    take = Param("4%")

    def on_bar(self, bar):
        fast = ema(self.fast)
        slow = ema(self.slow)

        if cross_up(fast, slow):
            self.close("Cross")
            self.buy(self.cash, stop=self.stop, take=self.take)

        if cross_down(fast, slow):
            self.close("Cross")
            self.sell(self.cash, stop=self.stop, take=self.take)
