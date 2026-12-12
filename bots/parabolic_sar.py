from truefill import Bot, Param, psar


class ParabolicSar(Bot):
    """Follow the dots: long while they trail under price, short once they flip over it."""

    market = "SOL"
    timeframe = "1h"

    step = Param(0.02, 0.005, 0.1)
    most = Param(0.2, 0.05, 0.5)

    def on_bar(self, bar):
        dot = psar(self.step, self.most).last

        if bar.close > dot:
            self.buy(self.cash)
        if bar.close < dot:
            self.sell(self.cash)
