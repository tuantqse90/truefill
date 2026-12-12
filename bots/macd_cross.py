from truefill import Bot, Param, cross_down, cross_up, macd


class MacdCross(Bot):
    """MACD against its signal line: long when it crosses above, short when it crosses below."""

    market = "SOL"
    timeframe = "1h"

    fast = Param(12, 5, 30)
    slow = Param(26, 15, 80)
    smooth = Param(9, 3, 20)

    def on_bar(self, bar):
        m = macd(self.fast, self.slow, self.smooth)

        if cross_up(m.macd, m.signal):
            self.buy(self.cash)
        if cross_down(m.macd, m.signal):
            self.sell(self.cash)
