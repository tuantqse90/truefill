from truefill import Bot, Param, funding_yearly


class CollectFunding(Bot):
    """Hold the side that gets paid: short while longs pay a lot of funding, long while shorts pay. Out when the pay stops."""

    market = "BTC"
    timeframe = "1h"

    pay = Param(15, 5, 80)
    stop = Param("5%")

    def on_bar(self, bar):
        yearly = funding_yearly(24).last  # the last day's funding as percent a year; above zero longs pay

        if yearly > self.pay:
            self.sell(self.cash, stop=self.stop)
        elif yearly < -self.pay:
            self.buy(self.cash, stop=self.stop)
        elif (self.position < 0 and yearly <= 0) or (self.position > 0 and yearly >= 0):
            self.close("No pay")
