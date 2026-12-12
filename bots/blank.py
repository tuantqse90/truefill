from truefill import Bot, Param


class MyBot(Bot):
    """Say in one line what this bot does."""

    market = "SOL"
    timeframe = "1h"

    size = Param("100%")

    def on_bar(self, bar):
        # bar is the candle that just closed. Orders fill at the next open.
        # self.buy(self.cash), self.sell(self.cash), self.close()
        pass
