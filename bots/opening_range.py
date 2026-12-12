from truefill import Bot, Param, opening_range, price


class OpeningRange(Bot):
    """The first hours of the day (UTC) set a box. Trade the first close outside it, once a day, and be flat by midnight."""

    market = "SOL"
    timeframe = "1h"

    hours = Param(4, 1, 8)
    stop = Param("2%")
    traded = None

    def on_bar(self, bar):
        box = opening_range(self.hours)
        day = bar.time // 86_400_000
        # orders fill at the open of the next bar: when that bar starts a new day, this one was the day's last
        clock = price("time")
        next_open = int(clock[-1] + (clock[-1] - clock[-2]))

        if next_open // 86_400_000 != day:
            self.close("End of day")
        elif self.position == 0 and self.traded != day:
            # while the box is still forming it has no lines, and nothing is above or below nothing
            if bar.close > box.up.last:
                self.buy(self.cash, stop=self.stop)
                self.traded = day
            elif bar.close < box.down.last:
                self.sell(self.cash, stop=self.stop)
                self.traded = day
