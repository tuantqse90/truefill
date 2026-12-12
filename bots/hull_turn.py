from truefill import Bot, Param, hma


class HullTurn(Bot):
    """The Hull average is smooth and quick. Go long when it turns up, short when it turns down."""

    market = "SOL"
    timeframe = "1h"

    bars = Param(55, 20, 200)

    def on_bar(self, bar):
        line = hma(self.bars)
        rising = line[-1] > line[-2]
        was_rising = line[-2] > line[-3]

        if rising and not was_rising:
            self.buy(self.cash)
        if was_rising and not rising:
            self.sell(self.cash)
