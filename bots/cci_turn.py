from truefill import Bot, Param, cci, cross_down, cross_up


class CciTurn(Bot):
    """CCI beyond 100 is a stretch. Buy when it comes back up through -100, sell when it comes back down through +100, out at zero."""

    market = "SOL"
    timeframe = "1h"

    bars = Param(20, 10, 60)
    edge = Param(100, 60, 200)
    stop = Param("3%")

    def on_bar(self, bar):
        line = cci(self.bars)

        if cross_up(line, -self.edge):
            self.buy(self.cash, stop=self.stop)
        elif cross_down(line, self.edge):
            self.sell(self.cash, stop=self.stop)
        elif self.position > 0 and line.last > 0:
            self.close("Zero")
        elif self.position < 0 and line.last < 0:
            self.close("Zero")
