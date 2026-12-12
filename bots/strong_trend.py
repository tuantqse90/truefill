from truefill import Bot, Param, adx


class StrongTrend(Bot):
    """Follow the directional lines, but only while ADX says the trend is strong. Out when it weakens."""

    market = "SOL"
    timeframe = "1h"

    bars = Param(14, 7, 40)
    strong = Param(25, 15, 45)

    def on_bar(self, bar):
        lines = adx(self.bars)

        if lines.adx.last < self.strong:
            self.close("Weak trend")
        elif lines.plus.last > lines.minus.last:
            self.buy(self.cash)
        else:
            self.sell(self.cash)
