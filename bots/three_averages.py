from truefill import Bot, Param, ema


class ThreeAverages(Bot):
    """Three averages in a row. Long while fast is over middle is over slow, short the other way round, out when they tangle."""

    market = "SOL"
    timeframe = "1h"

    fast = Param(10, 5, 30)
    middle = Param(30, 20, 80)
    slow = Param(100, 60, 300)

    def on_bar(self, bar):
        fast = ema(self.fast).last
        middle = ema(self.middle).last
        slow = ema(self.slow).last

        if fast > middle > slow:
            self.buy(self.cash)
        elif fast < middle < slow:
            self.sell(self.cash)
        else:
            self.close("Tangled")
