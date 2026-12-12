from truefill import Bot, Param, squeeze


class Squeeze(Bot):
    """Wait for the bands to tighten. When the squeeze lets go, trade the side momentum points to until it turns."""

    market = "SOL"
    timeframe = "1h"

    bars = Param(20, 10, 50)
    stop = Param("3%")

    def on_bar(self, bar):
        s = squeeze(self.bars, 2, 1.5)
        push = s.momentum.last
        let_go = s.on[-2] == 1 and s.on[-1] == 0

        if let_go and push > 0:
            self.buy(self.cash, stop=self.stop)
        elif let_go and push < 0:
            self.sell(self.cash, stop=self.stop)
        elif self.position * push < 0:
            self.close("Momentum turned")
