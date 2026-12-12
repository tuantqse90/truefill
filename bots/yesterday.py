from truefill import Bot, Param, cross_down, cross_up, prev_day, price


class Yesterday(Bot):
    """Yesterday's high and low are the lines everyone watches: buy the close above the high, sell the close below the low."""

    market = "SOL"
    timeframe = "1h"

    stop = Param("2%")
    take = Param("4%")

    def on_bar(self, bar):
        high, low, _ = prev_day().lines
        close = price("close")

        if cross_up(close, high):
            self.buy(self.cash, stop=self.stop, take=self.take)
        if cross_down(close, low):
            self.sell(self.cash, stop=self.stop, take=self.take)
