from truefill import Bot, Param, atr, price


class BigBar(Bot):
    """A bar much bigger than usual often starts a run: go the way it closed and hold for a few bars."""

    market = "SOL"
    timeframe = "1h"

    size = Param(2.0, 1.2, 4.0)
    hold = Param(12, 3, 48)
    stop = Param("3%")

    def on_bar(self, bar):
        move = bar.close - price("close")[-2]
        usual = atr(14)[-2]

        if self.position == 0:
            if move > self.size * usual:
                self.buy(self.cash, stop=self.stop)
            if move < -self.size * usual:
                self.sell(self.cash, stop=self.stop)
        elif self.bars_held >= self.hold:
            self.close("Time")
