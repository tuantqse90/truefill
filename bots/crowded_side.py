from truefill import Bot, Param, ema, funding_yearly


class CrowdedSide(Bot):
    """A crowded trade that starts losing unwinds fast: short when longs pay a lot and price slips under its average, long in the mirror case."""

    market = "BTC"
    timeframe = "1h"

    pay = Param(15, 5, 80)
    bars = Param(50, 20, 200)
    stop = Param("3%")
    take = Param("6%")

    def on_bar(self, bar):
        yearly = funding_yearly(24).last  # above zero longs pay
        average = ema(self.bars).last

        if yearly > self.pay and bar.close < average:
            self.sell(self.cash, stop=self.stop, take=self.take)
        if yearly < -self.pay and bar.close > average:
            self.buy(self.cash, stop=self.stop, take=self.take)
