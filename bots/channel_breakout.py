from truefill import Bot, Param, donchian


class ChannelBreakout(Bot):
    """The turtles' rule: buy a new high of the last 20 bars, sell a new low, get out at the 10 bar low or high."""

    market = "SOL"
    timeframe = "1h"

    enter = Param(20, 10, 100)
    leave = Param(10, 5, 50)

    def on_bar(self, bar):
        # [-2] is the channel as it stood before this bar: a bar is always inside a channel that counts it
        wide = donchian(self.enter)
        tight = donchian(self.leave)

        if bar.close > wide.high[-2]:
            self.buy(self.cash)
        elif bar.close < wide.low[-2]:
            self.sell(self.cash)
        elif self.position > 0 and bar.close < tight.low[-2]:
            self.close("Channel")
        elif self.position < 0 and bar.close > tight.high[-2]:
            self.close("Channel")
