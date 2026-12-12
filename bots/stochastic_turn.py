from truefill import Bot, Param, cross_down, cross_up, stochastic


class StochasticTurn(Bot):
    """Stochastic turning inside its extremes: buy when the fast line crosses up under 20, sell when it crosses down over 80."""

    market = "SOL"
    timeframe = "1h"

    bars = Param(14, 5, 40)
    edge = Param(20, 5, 35)
    stop = Param("2%")
    take = Param("3%")

    def on_bar(self, bar):
        s = stochastic(self.bars, 3, 3)

        if cross_up(s.k, s.d) and s.k.last < self.edge:
            self.buy(self.cash, stop=self.stop, take=self.take)
        if cross_down(s.k, s.d) and s.k.last > 100 - self.edge:
            self.sell(self.cash, stop=self.stop, take=self.take)
