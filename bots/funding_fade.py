from truefill import Bot, Param


class FundingFade(Bot):
    """When longs pay a lot of funding, go short for a few hours; when shorts pay, go long."""

    market = "BTC"
    timeframe = "1h"

    limit = Param("0.01%")
    hold = Param(8, 1, 48)

    def on_bar(self, bar):
        rate = self.funding.last

        if rate > self.limit:
            self.sell(self.cash, stop="3%")

        if rate < -self.limit:
            self.buy(self.cash, stop="3%")

        if self.bars_held >= self.hold:
            self.close("Time")
