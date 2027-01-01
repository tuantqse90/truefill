from truefill import Bot, Param, price


class TimeOfDay(Bot):
    """Buy at one hour of the day (UTC) and sell a few hours later, every day, on candles of 1h or shorter. A test of whether the clock matters."""

    market = "SOL"
    timeframe = "1h"

    hour = Param(12, 0, 23)
    hold = Param(4, 1, 12)

    def on_bar(self, bar):
        # orders fill at the open of the next bar: that is the time to look at
        clock = price("time")
        opens = int(clock[-1] + (clock[-1] - clock[-2]))
        on_the_hour = opens % 3_600_000 == 0
        hour = opens // 3_600_000 % 24

        if on_the_hour and hour == self.hour:
            self.buy(self.cash)
        if on_the_hour and hour == (self.hour + self.hold) % 24:
            self.close("Time")
