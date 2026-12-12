from truefill import Bot, Param, price


class DayOfTheWeek(Bot):
    """Hold one day of the week (UTC) and nothing else: 0 is Monday, 6 is Sunday. A test of whether the calendar matters."""

    market = "SOL"
    timeframe = "1h"

    day = Param(0, 0, 6)

    def on_bar(self, bar):
        # orders fill at the open of the next bar: that is the time to look at
        clock = price("time")
        opens = int(clock[-1] + (clock[-1] - clock[-2]))
        weekday = (opens // 86_400_000 + 3) % 7  # 1 January 1970 was a Thursday

        if weekday == self.day:
            self.buy(self.cash)
        else:
            self.close("Day over")
