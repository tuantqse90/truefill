from truefill import Bot, Param, price


class InsideBar(Bot):
    """A bar that stays inside the one before is a pause. Trade the close beyond the bigger bar, with a stop and a target."""

    market = "SOL"
    timeframe = "1h"

    stop = Param("1.5%")
    take = Param("3%")

    def on_bar(self, bar):
        high, low = price("high"), price("low")
        # the bar before this one stayed inside the one before it (the mother bar)
        paused = high[-2] < high[-3] and low[-2] > low[-3]

        if paused and self.position == 0:
            if bar.close > high[-3]:
                self.buy(self.cash, stop=self.stop, take=self.take)
            if bar.close < low[-3]:
                self.sell(self.cash, stop=self.stop, take=self.take)
