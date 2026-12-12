from truefill import Bot, Param, ichimoku


class Cloud(Bot):
    """Ichimoku's cloud: long above it, short below it, out while price is inside."""

    market = "SOL"
    timeframe = "1h"

    turn = Param(9, 3, 30)
    base = Param(26, 10, 80)
    span = Param(52, 20, 160)

    def on_bar(self, bar):
        side = ichimoku(self.turn, self.base, self.span).direction.last

        if side > 0:
            self.buy(self.cash)
        elif side < 0:
            self.sell(self.cash)
        else:
            self.close("In the cloud")
