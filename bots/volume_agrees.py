from truefill import Bot, Param, ema, obv


class VolumeAgrees(Bot):
    """Trust a trend only when volume backs it: long while price and on balance volume are both over their averages, short while both are under."""

    market = "SOL"
    timeframe = "1h"

    bars = Param(50, 20, 200)

    def on_bar(self, bar):
        flow = obv()
        price_up = bar.close > ema(self.bars).last
        flow_up = flow.last > ema(flow, self.bars).last

        if price_up and flow_up:
            self.buy(self.cash)
        elif not price_up and not flow_up:
            self.sell(self.cash)
        else:
            self.close("They disagree")
