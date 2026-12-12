from truefill import Bot, awesome, cross_down, cross_up


class AwesomeZero(Bot):
    """The Awesome oscillator crossing its zero line: long above zero, short below."""

    market = "SOL"
    timeframe = "1h"

    def on_bar(self, bar):
        line = awesome()

        if cross_up(line, 0):
            self.buy(self.cash)
        if cross_down(line, 0):
            self.sell(self.cash)
