from truefill import Bot, Param, rsi


class StrongRsi(Bot):
    """RSI read as strength, not as a stretch: long from above 60 until it falls under 50, short from below 40 until it climbs over 50."""

    market = "SOL"
    timeframe = "1h"

    bars = Param(14, 7, 40)
    high = Param(60, 52, 75)

    def on_bar(self, bar):
        r = rsi(self.bars).last

        if r > self.high:
            self.buy(self.cash)
        elif r < 100 - self.high:
            self.sell(self.cash)
        elif (self.position > 0 and r < 50) or (self.position < 0 and r > 50):
            self.close("Middle")
