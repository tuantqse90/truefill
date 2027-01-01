"""What the library offers, described so an editor, a docs page or an AI assistant can use it.

``api()`` is read off the library itself: signatures, docstrings, and one run of every indicator on made-up bars
to see what it gives back. So it can not promise something the library does not do. ``docs()`` is the same as one
Markdown page, written so that an assistant who has read nothing else can write a bot that runs.
"""

from __future__ import annotations

import inspect
import math

#: The groups of the indicators, in the order the app lists them.
GROUPS = [("avg", "Averages"), ("trend", "Trend"), ("mom", "Momentum"), ("vol", "Volatility"), ("flow", "Volume"), ("lev", "Levels"),
          ("perp", "Perps"), ("mt5", "MT5")]

# What each member gives back. Its description is its own docstring; `_NOTES` holds those of plain attributes.
_TYPES = {
    "Bot": [("on_bar", None), ("signal", "int"), ("buy", None), ("sell", None), ("close", None), ("position", "int"), ("cash", "Cash"),
            ("equity", "float"), ("entry", "float"), ("bars_held", "int"), ("bar_minutes", "float"), ("funding", "Series"), ("log", None), ("market", "str"),
            ("timeframe", "str"), ("stop", None), ("take", None), ("exit_when_rules_stop", "bool"), ("params", "list"), ("values", "dict")],
    "Bar": [("open", "float"), ("high", "float"), ("low", "float"), ("close", "float"), ("volume", "float"), ("time", "int"), ("index", "int")],
    "Series": [("last", "float"), ("shift", "Series"), ("crossed_over", "Series"), ("crossed_under", "Series"), ("tolist", "list")],
    "Lines": [("value", "Series"), ("last", "float"), ("direction", "Series"), ("lines", "list"), ("names", "list")],
    "Cash": [("share", "float")],
    "Indicator": [("compute", "Series"), ("mark", "Series"), ("pane", "bool"), ("lines", "tuple"), ("params", "list"), ("values", "dict")],
    "Maker": [("on_book", "list"), ("bid", "Quote"), ("ask", "Quote"), ("held", "float"), ("cash", "float"), ("pnl", "float"), ("fills", "int"), ("quotes", "list"),
              ("refresh_ms", "int"), ("look_on_fill", "bool"), ("look_on_touch", "bool"), ("market", "str"), ("params", "list"), ("values", "dict")],
    "Book": [("t", "int"), ("bid", "float"), ("ask", "float"), ("bid_size", "float"), ("ask_size", "float"), ("mid", "float"), ("spread_bps", "float"), ("tick", "float"),
             ("bids", "list"), ("asks", "list"), ("trades", "list"), ("why", "str")],
    "Quote": [("side", "int"), ("price", "float"), ("coins", "float"), ("resting", "bool")],
}
_ABOUT = {
    "Bot": "Your bot is a class that extends it. Inside the class, `self` is the bot.",
    "Bar": "The bar that has just closed: what `on_bar(self, bar)` is handed.",
    "Series": "One number per bar, up to the bar that has just closed. What an indicator gives, and what maths on one gives: `ema(20) - ema(50)`. `series[-1]` is the last closed bar, `series[-2]` the one before; a comparison reads the last closed bar: `rsi(14) > 70`.",
    "Lines": "What an indicator with several lines gives. Each line is a series with a name: `bollinger(20, 2).low`.",
    "Cash": "What `self.cash` gives: the balance, as a number. Times a number it is that share of the balance: `self.buy(self.cash * 0.5)`.",
    "Indicator": "An indicator of your own for the chart: a class that extends it and writes `compute`.",
    "Maker": "A maker bot is a class that extends it and writes `on_book`. Inside the class, `self` is the bot.",
    "Book": "The order book when a maker bot is asked: what `on_book(self, book)` is handed. It is the venue's book as recorded: the bot's own quotes are not in it.",
    "Quote": "A quote: an order that only rests on the book. `self.bid(price, coins)` and `self.ask(price, coins)` make one, `self.quotes` lists those working.",
}
_NOTES = {
    ("Bot", "market"): 'Optional: the line `market = "SOL"` in the class says which market it was written for. It is the venue\'s own symbol ("SOL", "ETH" on Lighter). A new bot is tested on it when the app holds it on the chart\'s venue, on the timeframe the class names or else the chart\'s. If not, it is tested on the chart\'s market.',
    ("Bot", "timeframe"): 'Optional: the line `timeframe = "1h"` in the class says which timeframe it was written for: "1m", "5m", "15m", "1h", "4h" or "1d". The app has no others and passes over any other word.',
    ("Bot", "stop"): 'For a bot made of rules: the stop of its orders, a distance from the entry: "2%", 0.02 or a Param. Left out, its orders have no stop. In a bot with on_bar it is a name like any other, often a Param.',
    ("Bot", "take"): 'For a bot made of rules: the take profit of its orders, a distance from the entry: "4%", 0.04 or a Param. Left out, its orders have no take profit.',
    ("Bot", "exit_when_rules_stop"): "Set it to True and a bot made of rules also closes on the bar its `signal` stops giving the side it holds (0, or the other side). Without it a position is left only by its stop, its take, or a signal for the other side.",
    ("Cash", "share"): "The share of the balance it stands for: 1 for all of it, 0.5 after `self.cash * 0.5`.",
    ("Indicator", "pane"): "Set it to True to draw the indicator in its own pane under the price.",
    ("Indicator", "lines"): "Levels drawn across its pane, for example (30, 70).",
    ("Maker", "market"): 'Optional: the line `market = "MON"` in the class says which market it was written for, the venue\'s own symbol.',
    ("Maker", "refresh_ms"): "How often the bot is asked, in milliseconds of the stream's time: `refresh_ms = 500`. 1000 unless set; 0 asks it at every moment of the stream.",
    ("Maker", "look_on_fill"): "True unless set: the bot is also asked at a moment one of its quotes filled (`book.why` is \"fill\").",
    ("Maker", "look_on_touch"): "True unless set: the bot is also asked at a moment the best bid or ask price moved (`book.why` is \"touch\"). A busy book moves many times a second: set it to False to be asked only on time and fills.",
}
#: Members the person writes, with the line the editor starts them with.
_WRITE = {("Bot", "on_bar"): "def on_bar(self, bar):", ("Bot", "signal"): "def signal(self):", ("Indicator", "compute"): "def compute(self, price):",
          ("Indicator", "mark"): "def mark(self, out):", ("Maker", "on_book"): "def on_book(self, book):"}
#: What a long paid in 24 hours on the app's sample market: the middle day, the day one in ten is above, the worst.
#: `python/tests/test_api.py` measures them again: packing the sample again = write the new figures here.
SCALE = ("0.008", "0.029", "0.134")
_RULES = ["direction", "above", "below", "at_least", "at_most", "busy", "agree", "most"]
#: What "up" means for an indicator whose direction is a rule of its own (the rule lives in `crates/core/src/ind`).
#: Every one is listed (a test holds it): a new indicator with a rule of its own needs its words here.
_OWN_SIDE = {"macd": "its line is above its signal line", "supertrend": "its line is under the price", "cross": "the fast average is above the slow one",
             "adx": "`.plus` is above `.minus`", "adx_wilder": "`.plus` is above `.minus`", "vortex": "`.plus` is above `.minus`",
             "rwi": "`.high` is above `.low`", "aroon": "`.up` is above `.down`",
             "heikin_ashi": "the Heikin Ashi bar closes above its open",
             **{n: "the close is above its middle line" for n in ("vwap_bands", "bollinger", "envelopes", "keltner", "donchian", "starc")},
             **{n: "it is above its own 20 bar exponential average" for n in ("obv", "acc_dist", "pvt", "cvd")},
             "ichimoku": "the close is above the cloud, down while it is below it, neither inside it. The cloud's two edges are the middle of `.turn` and `.base` and the middle of the highest high and the lowest low of `span` bars, both as they were `base` bars earlier",
             "alligator": "`.lips` is above `.teeth` and `.teeth` above `.jaw`, down in the opposite order, neither when they are tangled",
             "chandelier": "its stop is under the price",
             "chande_kroll": "the close is above both of its stops, `.long` and `.short`, down while it is under both, neither between them",
             "impulse": "the exponential average of `bars` bars and the histogram of `macd(12, 26, 9, \"exponential\")` are both higher than a bar before, down while both are lower, neither when they disagree",
             "rvi": "its line is above its signal line", "ppo": "its line is above its signal line",
             "nvi": "it is above its own average", "pvi": "it is above its own average",
             **{n: "the close is above `.pivot`" for n in ("pivots", "pivots_fib", "pivots_camarilla", "pivots_woodie")},
             "prev_day": "the close is above `.high`, the high of the day before, down while it is under `.low`, neither between them",
             "prev_week": "the close is above `.high`, the high of the week before, down while it is under `.low`, neither between them",
             "opening_range": "the close is above the range (`.up`), down while it is under it (`.down`), neither inside it"}
#: What the reference adds for one indicator: `above()` and `below()` read the first line drawn, which is not always its figure, and two draw nothing on long bars.
_ALSO = {"ppo": "Both read `.hist`, not `.ppo`.", "opening_range": "On 1d it never has a level.", "sessions": "Drawn on candles of 1h and shorter."}
_WAY = {"over": "above()", "dip": "below()", "gate": "at_least()", "cap": "at_most()"}
_FUNCS = ["price", "cross_up", "cross_down"]

_START = '''from truefill import Bot, Param, ema, cross_up, cross_down


class MaCross(Bot):
    """Two averages. Buy when the fast one crosses above the slow one, sell when it crosses below."""

    fast = Param(15, 5, 60)
    slow = Param(140, 40, 260)
    stop = Param("2%")
    take = Param("4%")

    def on_bar(self, bar):
        fast = ema(self.fast)
        slow = ema(self.slow)

        if cross_up(fast, slow):
            self.buy(self.cash, stop=self.stop, take=self.take)

        if cross_down(fast, slow):
            self.sell(self.cash, stop=self.stop, take=self.take)
'''
_SERIES = '''fast = ema(20)
fast.last                # the last closed bar, the same as fast[-1]
fast[-2]                 # the bar before
fast > ema(50)           # a comparison reads the last closed bar
fast - ema(50)           # maths gives a new series
fast.shift(3)            # the same series three bars ago
cross_up(fast, ema(50))  # True on the bar it crosses above
'''
_ORDERS = '''self.buy()                                   # all of the balance
self.buy("50%")                              # half of it
self.buy(self.part)                          # the same, with part = Param("50%") on the class
self.buy(2000)                               # 2,000 USD
self.buy(self.cash, stop="2%", take="4%")    # closed 2 % against the entry, or 4 % for it
self.sell("50%")                             # the same, short. While long it closes ALL of the long and opens a short
self.close()                                 # close what is open
self.position                                # 1 long, -1 short, 0 flat
'''
_RULEBOT = '''from truefill import Bot, agree, direction, above, busy, supertrend, rsi


class SupertrendConfirmed(Bot):
    """Trade with Supertrend, only when momentum and volume agree."""

    stop = "2%"
    take = "4%"

    def signal(self):
        return agree(
            direction(supertrend(10, 3)),
            above(rsi(14), 50),
            busy(1.5),
        )
'''
_DIP = '''from truefill import Bot, Param, bollinger, rsi, sma


class BuyTheDip(Bot):
    """Buy a close under the lower band while the long trend is up, leave at the middle band."""

    bars = Param(20, 10, 60)
    width = Param(2, 1, 3)
    trend = Param(200, 100, 300)
    stop = Param("3%")

    def on_bar(self, bar):
        band = bollinger(self.bars, self.width)

        if self.position == 0:
            if bar.close < band.low.last and bar.close > sma(self.trend).last and rsi(14) < 35:
                self.buy(self.cash, stop=self.stop)
        elif bar.close > band.mid.last or self.bars_held > 48:
            self.close("Middle")
'''
_MAKER = '''from truefill import Maker, Param


class LeanQuoter(Maker):
    """Quote a few ticks outside the best prices, and stop adding to what is held at a limit."""

    ticks = Param(2, 1, 20)
    usd = Param(200, 50, 2000)
    most = Param(1000, 200, 10000)

    def on_book(self, book):
        coins = self.usd / book.mid
        held = self.held * book.mid
        quotes = []
        if held < self.most:
            quotes.append(self.bid(book.bid - self.ticks * book.tick, coins))
        if held > -self.most:
            quotes.append(self.ask(book.ask + self.ticks * book.tick, coins))
        return quotes
'''
_FLOW = '''from truefill import Maker, Param


class FollowTheFlow(Maker):
    """Join the best prices, and step back on the side the last trades were taking."""

    usd = Param(300, 50, 2000)
    refresh_ms = 500
    look_on_touch = False

    def on_book(self, book):
        bought = sum(coins for t, price, coins, side in book.trades if side == 1)
        sold = sum(coins for t, price, coins, side in book.trades if side == -1)
        coins = self.usd / book.mid
        bid, ask = book.bid, book.ask
        if bought > 2 * sold:
            ask += 2 * book.tick
        if sold > 2 * bought:
            bid -= 2 * book.tick
        if book.why == "fill" and abs(self.held) * book.mid > 4 * self.usd:
            return [self.ask(ask, coins)] if self.held > 0 else [self.bid(bid, coins)]
        return [self.bid(bid, coins), self.ask(ask, coins)]
'''


_PORTED = '''\
from truefill import Bot, Param, cross_down, cross_up, sma


class SmaCross(Bot):
    """The quick start of backtesting.py: long when the short average crosses above, short when it crosses below."""

    n1 = Param(10, 5, 60)
    n2 = Param(20, 10, 200)

    def on_bar(self, bar):
        fast, slow = sma(self.n1), sma(self.n2)
        if cross_up(fast, slow):
            self.buy()
        elif cross_down(fast, slow):
            self.sell()
'''


def _guide(refused: list[str], blind: list[str]) -> list[dict]:
    """The pages a person reads first. A block is a paragraph `p`, a list `list`, or code (`run` marks a whole bot)."""
    from . import Bot, Maker
    # what `Param.__set_name__` refuses: the methods and the properties of Bot, and of Maker
    def _taken(c):
        return [n for n, v in vars(c).items() if not n.startswith("_") and (callable(v) or isinstance(v, property))]
    taken, taken_m = _taken(Bot), _taken(Maker)
    return [
        {"id": "start", "title": "A bot in one file", "blocks": [
            {"p": "A bot is one Python file with one class. The app calls `on_bar` once for every bar, just after it has closed. What the bot orders there fills at the open of the next bar, and pays the venue's fee and funding."},
            {"code": _START, "run": True},
            {"list": [
                "`Param(15, 5, 60)` is a number with a range: the app shows it as a slider and Optimise searches it. `Param(\"2%\")` is a share, read as 0.02, and `Param(\"2%\", \"1%\", \"5%\")` a share with a range. Inside the bot it reads as the plain number: `ema(self.fast)`.",
                "An indicator is a function: `ema(20)`, `rsi(14)`. Each call gives its values up to the bar that has just closed, so a bot can not see the future.",
                "One position at a time: long, short or flat. `self.buy()` while long does nothing. `self.buy()` while short closes the short and opens the long.",
                "A test starts after the first 300 bars, so the indicators have history when the bot first runs. With From set to an earlier day they have less.",
                "Give the class one short sentence as its docstring, so whoever opens the file knows what it does.",
                "It is an ordinary Python class: helper methods and plain constants are fine, and what the bot remembers between bars it keeps on `self`. An `__init__` of your own runs before the first bar of the test and sees only the bars before that.",
                "`market = \"SOL\"` and `timeframe = \"1h\"` as lines of the class say what the bot was written for. Both are optional: the market is picked in the app.",
            ]},
        ]},
        {"id": "series", "title": "Reading an indicator", "blocks": [
            {"p": "An indicator gives a series: one number per bar."},
            {"code": _SERIES},
            {"p": "Some indicators draw several lines, each with a name: `bollinger(20, 2).low`, `macd(12, 26, 9).signal`. Where the indicator has a direction, `.direction` is 1 while it points up, -1 down, 0 neither. Used whole, they stand for the figure the chart shows, which the reference names: `adx(14) > 25` is `adx(14).adx.last > 25`."},
            {"p": "A value can be given by its name: `bollinger(bars=20, width=2.5)`. Pass a series first to compute an indicator on it instead of the price: `ema(rsi(14), 5)`."},
            {"p": "Before an indicator has the bars it needs its value is not a number and its `.direction` is 0, so `x.direction.last == 1` is False there. A few stand at a fixed value instead: `stochastic` at 100, `mfi` and `rel_vol` at 50, `demarker` and `cmo` at 0. A long setting needs more than the 300 bars a test starts after: `ichimoku(9, 120, 240)` has no cloud until bar 360."},
            {"p": "A day is the UTC day and a week starts on Monday, for every indicator that says day or week (`prev_day`, `prev_week`, the pivots, `opening_range`). The levels of `prev_day`, `prev_week` and the pivots are made from the day (or week) before, hold all through the day (or week) after it, and are the same on every timeframe. They are not a number during the first day (or week) of the data."},
            {"p": "`opening_range` is made of the day's first candles and has a level only after them. On 1h its 4 hours are the first 4 candles of the day, and where candles are missing it takes longer than 4 hours. On 1d it never has a level."},
            {"p": "`atr(14)` is the plain average of the last 14 ranges, as in MetaTrader 5. `natr`, `keltner` and `starc` use Wilder's average, which is `atr(14, \"smoothed\")`; `keltner` always takes it over 10 bars. On the app's sample market the two averages are 10 % apart on average, and on single bars up to 80 %, so `natr(14)` is not `atr(14)` divided by the close."},
            {"p": "`price(\"close\")` is the market's own column as a series (also \"open\", \"high\", \"low\", \"volume\"). `bar.close` is the one number of the bar that has just closed."},
            {"p": "`series[-k]` reaches back as far as there are bars. `series.tolist()` gives the closed bars as plain numbers for Python's own `min`, `max` and `sum`: `min(bollinger_width(20, 2).tolist()[-120:])` is the narrowest of the last 120 bars. A band's `.size` is its `.high` minus its `.low`; MACD's `.hist` is its `.macd` minus its `.signal`."},
            {"p": "A comparison (`>`, `<`) with a value that is not a number is False. The exponential averages (`ema` and what is made of them) have a number from the first bar, as in MetaTrader 5: they start at the first close and take a while to forget it. `ema(480)` at bar 300 is still 29 % that close. The ranges in the reference are what the app's sliders offer: a bot may pass a value outside them."},
        ]},
        {"id": "orders", "title": "Orders and the account", "blocks": [
            {"code": _ORDERS},
            {"list": [
                "Every order is a market order at the next open. There are no limit orders. An order with no `stop` has no stop, and one with no `take` has no take profit.",
                "A plain number as the size is USD: `self.buy(0.5)` buys half a dollar. A share is `\"50%\"`, a part of the cash, or a `Param(\"50%\")` as it is: `self.buy(self.share)`. In a sum such a Param is the plain number 0.5: a quarter of the balance is `self.buy(self.cash * self.share / 2)`, and `self.buy(self.share / 2)` buys 25 cents.",
                "At a leverage above 1x, which is a setting of the test, every size is that many times larger: at 3x `self.buy(2000)` opens 6,000 USD.",
                "`self.sell()` is not the way out of a long, `self.close()` is: `self.sell()` closes the long and opens a short. No order sells a part of a position.",
                "Several orders placed on one bar all fill at the next open, in the order they were called: `self.close(\"Out\")` then `self.buy()` while long closes the long and opens a new one; `self.buy()` then `self.sell()` opens a long and turns it short at the same price, for two fees more.",
                "`stop` and `take` are distances from the entry price, as a share above 0 and under 100%: `\"2%\"`, `\"1.5%\"` or 0.02. The test closes the position when price reaches one. A bar that reaches both is closed at the stop. A bar that opens beyond the stop closes it at that open, which is worse; one that opens beyond the take still closes it at the take's own price, never better.",
                "An order placed at one bar is filled before `on_bar` runs for the next, so `self.position` already shows it there. Closing a position ends its stop and take.",
                "A position still open on the last candle of a test is closed at that candle's close, and pays the fee for it.",
                "A loss that reaches the whole balance ends the account: the trade is `Liquidated`, and nothing opens after it. An order whose two fees, in and out, the balance can not pay is not opened. So no account ends below zero.",
                "A liquidation comes at the price that leaves nothing. A real venue closes the position earlier, at its maintenance margin.",
                "The worst drop is measured at the closes of the bars. Inside a bar the account can have been lower.",
                "The Sharpe ratio is the mean of the account's daily changes over their deviation, times the square root of 365. A day is 24 hours by the clock, counted from the first bar of the test, on every timeframe; a day without candles counts as a day the account did not move.",
                "A stop or a take reached inside a bar has closed the position before `on_bar` runs for that bar: `self.position` is 0 there and the bot may order again. A stop can be reached on the very bar whose open filled the order.",
                "`self.cash` is the balance, `self.equity` adds what the open position has made or lost, `self.entry` is the entry price. `self.bars_held` is how long it has been held: 1 on the bar whose open filled the order, and 1 again on the bar that filled a turn to the other side.",
                "`self.funding` is the funding of each bar as a share (0.0001 is 0.01 %): every charge the venue made during the bar, added up, so a 4h bar on a venue that charges hourly holds four. Above zero, longs pay it and shorts receive it; below zero, longs are paid. The indicators count it in percent: `funding_paid(24)` is the sum of what a long paid over the last 24 hours, `funding_yearly(24)` the same rate held for a year. Lighter and Hyperliquid charge every hour, the others every 1 to 8 hours, and a bar without a charge holds 0. Kuru has no funding: `funding()` is not a number there. A value an indicator calls hours is hours on every timeframe, rounded to whole bars, one bar at least.",
                "`self.bar_minutes` is how long a bar of the market it is running on lasts: 60 on 1h, 240 on 4h. A count of bars is a time only through it: five days are `5 * 24 * 60 / self.bar_minutes` bars.",
                "On the app's sample market (SOL on Lighter, 1h) a long paid " + SCALE[0] + " % over a middling 24 hours, more than " + SCALE[1] + " % over one in ten and " + SCALE[2] + " % over the worst.",
                "`self.log(\"text\", value)` keeps a line for the report.",
            ]},
            {"code": _DIP, "run": True},
        ]},
        {"id": "rules", "title": "A bot made of rules", "blocks": [
            {"p": "Instead of `on_bar`, write `signal`: return 1 to be long, -1 to be short, 0 for neither. The bot enters when the signal turns to a side, with the `stop` and `take` of the class. Set `exit_when_rules_stop = True` and it also leaves when the rules stop agreeing."},
            {"code": _RULEBOT, "run": True},
            {"list": [
                "`direction(x)` is the indicator's own direction. For a line on the price (an average, a band) up means the close is above it, so price above an average is `direction(ema(100))`. For one in its own pane, that it is above its middle. Some have a rule of their own. The reference says which, for each.",
                "`above(x, level)` and `below(x, level)` pick a side from a level, and the other side from the mirrored level: `above(rsi(14), 60)` is up over 60 and down under 40. An average has no middle, so no down side: for one average above another write `direction(cross(50, 200))`.",
                "`at_least(x, level)`, `at_most(x, level)` and `busy(times, bars=20)` are filters: they pick no side, they only let trades through.",
                "`agree(...)` needs every rule on one side, `most(...)` more than half of them. Both need every filter to pass: a filter that stops passing makes them 0.",
                "A rule's answer is a number, so `direction(x) == 1` works in `on_bar` too.",
                "The bot enters on the bar its signal changes to a side. After a stop or a take it waits for the signal to leave that side and come back.",
                "Long only: `return 1 if agree(...) == 1 else 0`. Such a bot never gets a signal for the other side, so give it `exit_when_rules_stop = True` or it leaves only by its stop or take.",
                "`signal` is handed no bar: `price(\"close\").last` is the close of the bar that has just closed. A `Param` reads there as in `on_bar`, and `stop` and `take` may be one.",
            ]},
        ]},
        {"id": "maker", "title": "A maker bot", "blocks": [
            {"p": "A maker bot keeps quotes on the order book instead of trading on candles: Market making runs it on a recorded book, and on the live book on paper. It is a class that extends `Maker` and writes `on_book`, which is called when the bot may act: every `refresh_ms` of the stream's time, at a moment one of its quotes filled, and at a moment the best bid or ask price moved. It returns the quotes it wants resting."},
            {"code": _MAKER, "maker": True},
            {"list": [
                "`book.bid` and `book.ask` are the best prices, `book.mid` is halfway between them, `book.tick` is the price step. `book.bids(5)` and `book.asks(5)` are the best levels as `(price, coins)` pairs. It is the venue's book as recorded: the bot's own quotes are not in it.",
                "`on_book` returns a list of `self.bid(price, coins)` and `self.ask(price, coins)`, up to 20 a side; `None` leaves the quotes as they are and `[]` takes them all off. Sizes are coins: dollars are `usd / book.mid`.",
                "A quote only rests. One that would trade at once when it reaches the book is refused (`self.ask(book.bid, …)` is). A bid's price is rounded down onto the step and an ask's up (a sum like `book.bid - 2 * book.tick` that lands a hair off the step is read as on it), so `self.bid(book.bid, coins)` joins the queue of the best bid, behind what rests there. Two quotes at one price are one quote of both sizes.",
                "A quote at a price it already has keeps its place in the queue, and what is left of its size: the new size is not used. Any other is cancelled and a new one sent, which joins the back of its price; a cancel takes time, and the quote can fill until it lands. To change the size at the same price, take the quote off first.",
                "`self.held` is the coins held (below zero, short), `self.cash` the USD of every fill after fees, `self.pnl` the profit marked to the mid (to the last price while the book's two sides stand more than 2% apart), `self.fills` how many fills; all start at 0. `self.quotes` is what is working, each with `.side`, `.price` (as rounded onto the step), `.coins` left and `.resting`.",
                "`book.trades` are the public trades since the bot was last asked, oldest first, as `(time, price, coins, side)`; side 1 is a buyer who took an ask. `book.why` says why it is asked: `\"fill\"`, `\"touch\"` or `\"time\"`; when a fill and a move come at the same moment it is `\"fill\"`. What the bot remembers between calls it keeps on `self`, with a starting value as a plain line of the class (`quiet_until = 0`).",
                "The fee on a resting fill is a setting of the run (the Market making screen), not of the bot. The delays are the venue's, and that screen shows them. Nothing is sent anywhere: the quotes rest on a simulated venue fed the recorded book.",
                "A maker bot is not tested on candles and a candle bot does not quote. `Param` works the same in both.",
            ]},
            {"code": _FLOW, "maker": True},
        ]},
        {"id": "port", "title": "A bot from another tester", "blocks": [
            {"p": "A bot written for backtesting.py, Freqtrade, Pine or MQL5 has to be written again as a class with `on_bar`. An assistant can do it from this page and your file. Then test both on the same candles and compare the two lists of trades: Export report writes ours, one line a trade. In that file the side is the order that opened the trade: Buy is a long, Sell is a short."},
            {"code": _PORTED, "run": True},
            {"list": [
                "Sizes: a plain number is dollars here. `buy(size=0.5)` of backtesting.py is half the balance: `self.buy(\"50%\")`. A size in coins (`qty` in Pine, a whole number in backtesting.py) is `self.buy(coins * bar.close)`.",
                "Stops: `stop` and `take` are distances, not prices. `sl=` and `tp=` of backtesting.py, `stop=` and `limit=` of Pine's `strategy.exit` and MetaTrader's SL and TP are prices: a long's stop at `level` is `stop=(bar.close - level) / bar.close`. Freqtrade's `stoploss = -0.10` is `stop=\"10%\"`.",
                "Indicators of one name are not always one formula. Ours follow MetaTrader 5. For the figures of Pine and TA-Lib (Freqtrade) write `atr(14, \"smoothed\")`, `adx_wilder(14)` and `macd(12, 26, 9, \"exponential\")`. `rsi`, `ema`, `sma` and `bollinger` are the same in all of them. `momentum` is not: ours is the price now as a percent of the price then, theirs is the difference, `price(\"close\") - price(\"close\").shift(10)`. Nor is `stochastic`.",
                "The bar that has just closed is `[-1]` here, `iloc[-1]` in Freqtrade, `[0]` in Pine and `[1]` in MQL5.",
                "Names: `next` of backtesting.py is `on_bar`, its `crossover` and Pine's `ta.crossover` are `cross_up(a, b)`, `ta.crossunder` is `cross_down(a, b)`, `self.position.close()` and `strategy.close` are `self.close()`. A row with `enter_long` in Freqtrade is a `self.buy()`, one with `exit_long` a `self.close()`.",
                "A trailing stop is kept by hand and looked at once a bar: remember the best close on `self`, and call `self.close(\"Trail\")` when the close has fallen far enough from it.",
                "These have no counterpart: limit orders, adding to a position, several markets in one bot, an order inside a bar. A bot that lives on one of them gives another result here, not the same one.",
            ]},
        ]},
        {"id": "unseen", "title": "The unseen days", "blocks": [
            {"p": "A test in the app keeps its last days apart: 100 unless Settings says otherwise, and never more than half the range. You tune the bot on the days before and look at the unseen days afterwards, as a fair check. Once you have looked at them they are no longer unseen: for a fresh check, get newer candles."},
            {"p": "A script or a notebook runs the same tests with `truefill.test` and `truefill.optimise` (not from inside a bot). They take a fee of 0.028 % a side on every market unless you give your venue's, for example `fee=0.0005`. They leave no days out by themselves: every bar after the first 300 (`i0=300`) is in the figures, the last days too. `unseen_days` keeps those apart the way the app does:"},
            {"list": [
                "`truefill.test(\"my_bot.py\", data, unseen_days=100)` gives the report of the days before, with three more keys: `unseen`, the figures of the last days run alone, `unseen_days`, how many days they are, and `unseen_stopped` (below).",
                "`truefill.optimise(\"my_bot.py\", data, {\"fast\": [10, 15, 20]}, unseen_days=100)` gives a row for each value. Its figures are those of the days before, to choose by, and its `unseen` those of the last days.",
                "A bot that stops only in the last days keeps its result: `unseen` is None there, and `unseen_stopped` says why.",
                "`data` is a dataset file of the app (`.tfd`), or your own candles: `truefill.Session.from_columns(t, o, h, l, c, v)`. Those carry no funding, so none is paid.",
            ]},
        ]},
        {"id": "limits", "title": "What a bot can not do", "blocks": [
            {"list": [
                "On Kuru, a spot market, a short, a leverage above 1x, or a quote to sell coins you do not hold can not be made. A test counts them all the same.",
                "It can not read a bar that has not closed. These indicators redraw old bars or read ahead, so a bot is refused them: " + ", ".join(f"`{n}`" for n in refused) + ".",
                "These are drawings for the chart and give a bot neither a figure nor a direction: " + ", ".join(f"`{n}`" for n in blind) + ".",
                "It can not add to a position: an order on the side already held is ignored, so a grid or buying more on the way down can not be tested. The report counts such orders (`orders`) and says so where there was money for them (`note`).",
                "A `Param` can not take the name of something a bot does or reads: " + ", ".join(f"`{n}`" for n in taken) + "; in a maker bot, " + ", ".join(f"`{n}`" for n in taken_m) + "; in both, `values` and `params`. The class is refused with a sentence that says so; only `params` ends in an error that does not name it. `stop` and `take` may be Params.",
                "Only Python's standard library without its windows (`tkinter`), `truefill` and the `.py` files beside your bot are there to import.",
            ]},
        ]},
        {"id": "mistakes", "title": "Mistakes that cost a test", "blocks": [
            {"list": [
                "A channel's high already holds the bar that has just closed, so the close is never above it. For a breakout compare with the bar before: `bar.close > donchian(20).high[-2]`.",
                "Every trade pays the fee twice, in and out. A bot that trades on most bars loses to fees whatever its signal.",
                "`bar.time` is the bar's open time in milliseconds, UTC.",
                "A line of several is read by its name, then as a series: `bollinger(20, 2).low.last`, not `bollinger(20, 2)[1]`.",
                "`supertrend(10, 3).up` is a number only while the trend is up, `.down` only while it is down. Read `supertrend(10, 3).direction.last`, or its line whichever way with `.last`.",
            ]},
        ]},
    ]


def _sig(f, name: str | None = None) -> str:
    """`name(a, b=1)`: how it is called, without `self` and without type hints."""
    try:
        ps = list(inspect.signature(f).parameters.values())
    except (TypeError, ValueError):
        return (name or getattr(f, "__name__", "")) + "()"
    out, star = [], False
    for p in ps:
        if p.name in ("self", "cls"):
            continue
        if p.kind is p.VAR_POSITIONAL:
            out.append("*" + p.name)
            star = True
        elif p.kind is p.VAR_KEYWORD:
            out.append("**" + p.name)
        else:
            if p.kind is p.KEYWORD_ONLY and not star:
                out.append("*")
                star = True
            d = p.default
            out.append(p.name if d is p.empty else f"{p.name}={d!r}".replace("'", '"'))
    return f"{name or f.__name__}({', '.join(out)})"


def _doc(o) -> tuple[str, str]:
    """The first paragraph of a docstring on one line, and the rest."""
    d = (inspect.getdoc(o) or "").strip().replace("``", "`")
    first, _, rest = d.partition("\n\n")
    return " ".join(first.split()), rest.strip()


def _member(cls, tname: str, name: str, gives: str | None) -> dict:
    raw = inspect.getattr_static(cls, name)
    if isinstance(raw, (classmethod, staticmethod)):
        raw = raw.__func__
    m = {"name": name, "returns": gives}
    if (tname, name) in _NOTES:
        return {**m, "kind": "attribute", "doc": _NOTES[(tname, name)]}
    doc, more = _doc(raw)
    if isinstance(raw, property) or type(raw).__name__ == "getset_descriptor":
        m.update(kind="property", doc=doc)
    else:
        m.update(kind="method", sig=_sig(raw, name), doc=doc)
    if more:
        m["more"] = more
    if (tname, name) in _WRITE:
        m["write"] = _WRITE[(tname, name)]
    return m


def _num(v: float) -> str:
    return str(int(v)) if float(v) == int(v) else repr(float(v))


def _notes(x: dict, seen: dict) -> list[str]:
    """What the reference adds under an indicator: which line is its figure, how `direction()` reads it, where its rules start."""
    out = []
    if seen["figure_line"] and len(seen["lines"]) > 1:
        out.append(f"Used whole it stands for `.{seen['figure_line']}`.")
    elif x["figure"] and len(seen["lines"]) > 1:
        out.append("Used whole it stands for whichever of the two is there.")
    side = x["side"]
    if x["lookahead"]:
        return out
    if x["source"]:
        out.append(f"Figures of {x['source']}{', the last 30 days, not on 1m candles' if x['thirty_days'] else ''}: a test stops where the market has none, and a paper bot can not use it.")
    if side == "price":
        out.append("Direction: up while the close is above it.")
    elif side == "middle":
        out.append(f"Direction: up while it is above {_num(x['mid'])}.")
    elif side == "own":
        out.append(f"Direction: up while {_OWN_SIDE[x['py']]}." if x["py"] in _OWN_SIDE else "Direction: a rule of its own.")
    else:
        out.append("No direction.")
    lv = [f"`{_WAY[w]}` from {_num(v)}" for w, v in x["levels"].items() if w in _WAY]
    if lv:
        out.append("Rules without a level start " + ", ".join(lv) + ".")
    if x["py"] in _ALSO:
        out.append(_ALSO[x["py"]])
    return out


def _probe() -> dict:
    """What each indicator gives back, seen by running it once on made-up bars: a series, or lines and their names."""
    import truefill as tf

    n, c, seed = 700, [100.0], 7
    for _ in range(1, n):
        seed = (seed * 1103515245 + 12345) % 2147483648
        c.append(max(1.0, c[-1] * (1 + (seed / 2147483648 - 0.5) * 0.03)))
    o = [c[0]] + c[:-1]
    s = tf.Session.from_columns([1_700_000_000_000 + i * 3_600_000 for i in range(n)], o, [max(a, b) * 1.003 for a, b in zip(o, c)],
                                [min(a, b) * 0.997 for a, b in zip(o, c)], c, [1000 + 500 * math.sin(i / 5) for i in range(n)],
                                {k: [0.0001 * math.sin(i / 30) for i in range(n)] for k in ("f", "f2", "c2", "oi", "ls", "top", "buy", "sell", "pr")})
    s.seek(n)
    before, out = tf._use(s), {}
    try:
        for x in tf.INDICATORS:
            r = getattr(tf, x["py"])()
            if isinstance(r, tf.Lines):
                try:
                    r.direction
                    way = True
                except ValueError:
                    way = False
                # the line that is its figure: the one equal to `.value` on every bar (none when the figure is its own)
                same = lambda a, b: len(a) == len(b) and all(p == q or (p != p and q != q) for p, q in zip(a, b))
                fig = r.value.tolist() if x["figure"] else None
                figure = next((n for n in r.names if fig is not None and same(getattr(r, n).tolist(), fig)), None)
                out[x["py"]] = {"returns": "Lines", "lines": list(r.names), "direction": way, "figure_line": figure}
            else:
                out[x["py"]] = {"returns": "Series", "lines": [], "direction": False, "figure_line": None}
    finally:
        tf._use(before)
    return out


_cache: dict | None = None


def api() -> dict:
    """Everything a bot may type: `{version, guide, names, types, order}`. `names` is what `from truefill import …` can
    name (classes, functions, rules, every indicator), `types` what follows a dot (`self.`, `bar.`, a series, lines)."""
    global _cache
    if _cache is not None:
        return _cache
    import truefill as tf

    names: list[dict] = []
    for cls, sig in ((tf.Bot, "class MyBot(Bot)"), (tf.Param, _sig(tf.Param.__init__, "Param")), (tf.Indicator, "class MyIndicator(Indicator)"), (tf.Maker, "class MyMaker(Maker)")):
        doc, more = _doc(cls)
        names.append({"name": cls.__name__, "kind": "class", "group": "Classes", "sig": sig, "doc": doc, "more": more, "returns": cls.__name__ if cls is not tf.Param else "float", "bot": True})
    for group, kind, fs in (("Functions", "function", _FUNCS), ("Rules", "rule", _RULES)):
        for n in fs:
            f = getattr(tf, n)
            doc, more = _doc(f)
            gives = inspect.signature(f).return_annotation
            names.append({"name": n, "kind": kind, "group": group, "sig": _sig(f), "doc": doc, "more": more, "returns": gives if isinstance(gives, str) else None, "bot": True})
    seen, title = _probe(), dict(GROUPS)
    for code, _ in GROUPS:
        for x in tf.INDICATORS:
            if x["group"] != code:
                continue
            ps = [{"name": tf._kw(p["label"]), "label": p["label"], "default": tf._show(p["default"]),
                   **({"choices": [f'"{c}"' for c in p["choices"]]} if "choices" in p else {"min": tf._show(p["min"]), "max": tf._show(p["max"])})} for p in x["params"]]
            names.append({"name": x["py"], "kind": "indicator", "group": title[code], "title": x["name"], "doc": x["about"],
                          "sig": f'{x["py"]}({", ".join(p["name"] + "=" + p["default"] for p in ps)})', "params": ps,
                          "bot": not x["lookahead"], "figure": bool(x["figure"]), **seen[x["py"]], "notes": _notes(x, seen[x["py"]])})
    assert len([e for e in names if e["kind"] == "indicator"]) == len(tf.INDICATORS), "an indicator is in a group this file does not list"
    types = {t: {"doc": _ABOUT[t], "members": [_member(getattr(tf, t), t, n, g) for n, g in ms]} for t, ms in _TYPES.items()}
    refused = [e["name"] for e in names if e["kind"] == "indicator" and not e["bot"]]
    blind = [e["name"] for e in names if e["kind"] == "indicator" and e["bot"] and not e["figure"]]
    # `order`: the types as they are best read (a JSON object keeps no order on the way to the screens)
    _cache = {"version": tf.__version__, "guide": _guide(refused, blind), "names": names, "types": types, "order": list(_TYPES)}
    return _cache


def docs() -> str:
    """The whole library as one Markdown page: the guide, then every name. Written for a person and for an AI
    assistant alike: after reading it alone, either can write a bot that runs."""
    a = api()
    out = [f"# Truefill bot library {a['version']}", "",
           "Truefill tests a trading bot on past candles of a perpetual futures market (on Kuru a spot market), then on paper. A bot is one Python file.",
           "A maker bot (section \"A maker bot\") quotes on a recorded order book instead, and on the live book on paper.",
           "This page is everything a bot may use. If you are an AI assistant asked for a bot: answer with one whole file (the imports, one class",
           "that extends `Bot`, or `Maker` for a maker bot, a one sentence docstring), use only the names on this page, and import each one you use",
           "from `truefill`.", ""]
    for sec in a["guide"]:
        out += [f"## {sec['title']}", ""]
        for b in sec["blocks"]:
            if "p" in b:
                out += [b["p"], ""]
            elif "list" in b:
                out += [f"- {x}" for x in b["list"]] + [""]
            else:
                out += ["```python", b["code"].rstrip("\n"), "```", ""]
    out += ["## Reference", ""]
    flat = lambda t: " " + " ".join(t.split()) if t else ""
    gives = lambda x: f" -> {x['returns']}" if x.get("returns") else ""
    head = {"Bot": "Bot: what `self` has", "Bar": "Bar: what `bar` has", "Series": "Series", "Lines": "Lines", "Cash": "Cash", "Indicator": "Indicator: an indicator of your own",
            "Maker": "Maker: what `self` has in a maker bot", "Book": "Book: what `book` has", "Quote": "Quote"}
    for t, x in ((t, a["types"][t]) for t in a["order"]):
        out += [f"### {head[t]}", "", x["doc"], ""]
        out += [f"- `{m.get('sig', m['name'])}`{gives(m)}: {m['doc']}{flat(m.get('more'))}" for m in x["members"]] + [""]
    for group in ("Classes", "Functions", "Rules"):
        out += [f"### {group}", ""]
        out += [f"- `{e['sig']}`{gives(e) if group != 'Classes' else ''}: {e['doc']}{flat(e.get('more'))}" for e in a["names"] if e["group"] == group] + [""]
    inds = [e for e in a["names"] if e["kind"] == "indicator"]
    out += [f"### Indicators ({len(inds)})", "", "Each is a function. It gives a series unless lines are named; after each value comes its range. "
            "\"Direction\" is what `direction(x)` reads; an indicator with no direction gives 0 there. One with named lines and a direction has it as a series "
            "too: `supertrend(10, 3).direction`. The number of `heikin_ashi()` and of `impulse()` is a price: read those two with `direction(x)`.", ""]
    for _, group in GROUPS:
        out += [f"#### {group}", ""]
        for e in (e for e in inds if e["group"] == group):
            bits = [f"{e['title']}. {e['doc']}"]
            rng = [f"{p['name']} {' or '.join(p['choices']) if 'choices' in p else p['min'] + ' to ' + p['max']}" for p in e["params"]]
            if rng:
                bits.append("Values: " + ", ".join(rng) + ".")
            if e["lines"]:
                bits.append("Lines: " + ", ".join("." + n for n in e["lines"]) + ".")
            if not e["bot"]:
                bits.append("Refused in a bot.")
            elif not e["figure"]:
                bits.append("For the chart only: no figure in a bot.")
            bits += e["notes"]
            out.append(f"- `{e['sig']}`: " + " ".join(bits))
        out.append("")
    return "\n".join(out).rstrip("\n") + "\n"
