import random

from truefill import Bot, Param


class CoinFlip(Bot):
    """A coin picks the side, a stop and a target close the trade. No idea at all: run Optimise over the coin to see how wide luck is."""

    market = "SOL"
    timeframe = "1h"

    stop = Param("2%")
    take = Param("2%")
    coin = Param(1, 1, 100)

    def on_bar(self, bar):
        if self.position == 0:
            # the same flips on every run: the coin is made from its number and the bar's time
            heads = random.Random(self.coin * 1_000_003 + bar.time).random() < 0.5
            if heads:
                self.buy(self.cash, stop=self.stop, take=self.take)
            else:
                self.sell(self.cash, stop=self.stop, take=self.take)
