from truefill import Bot, Param, alligator


class Alligator(Bot):
    """Bill Williams' three lines. Trade while they fan out in order, get out when they tangle."""

    market = "SOL"
    timeframe = "1h"

    jaw = Param(13, 8, 40)
    teeth = Param(8, 5, 25)
    lips = Param(5, 3, 15)

    def on_bar(self, bar):
        lines = alligator(self.jaw, self.teeth, self.lips)
        jaw, teeth, lips = lines.jaw.last, lines.teeth.last, lines.lips.last

        if lips > teeth > jaw:
            self.buy(self.cash)
        elif lips < teeth < jaw:
            self.sell(self.cash)
        else:
            self.close("Sleeping")
