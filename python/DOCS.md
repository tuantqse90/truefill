# Truefill bot library 0.1.8

Truefill tests a trading bot on past candles of a perpetual futures market (on Kuru a spot market), then on paper. A bot is one Python file.
A maker bot (section "A maker bot") quotes on a recorded order book instead, and on the live book on paper.
This page is everything a bot may use. If you are an AI assistant asked for a bot: answer with one whole file (the imports, one class
that extends `Bot`, or `Maker` for a maker bot, a one sentence docstring), use only the names on this page, and import each one you use
from `truefill`.

## A bot in one file

A bot is one Python file with one class. The app calls `on_bar` once for every bar, just after it has closed. What the bot orders there fills at the open of the next bar, and pays the venue's fee and funding.

```python
from truefill import Bot, Param, ema, cross_up, cross_down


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
```

- `Param(15, 5, 60)` is a number with a range: the app shows it as a slider and Optimise searches it. `Param("2%")` is a share, read as 0.02, and `Param("2%", "1%", "5%")` a share with a range. Inside the bot it reads as the plain number: `ema(self.fast)`.
- An indicator is a function: `ema(20)`, `rsi(14)`. Each call gives its values up to the bar that has just closed, so a bot can not see the future.
- One position at a time: long, short or flat. `self.buy()` while long does nothing. `self.buy()` while short closes the short and opens the long.
- A test starts after the first 300 bars, so the indicators have history when the bot first runs. With From set to an earlier day they have less.
- Give the class one short sentence as its docstring, so whoever opens the file knows what it does.
- It is an ordinary Python class: helper methods and plain constants are fine, and what the bot remembers between bars it keeps on `self`. An `__init__` of your own runs before the first bar of the test and sees only the bars before that.
- `market = "SOL"` and `timeframe = "1h"` as lines of the class say what the bot was written for. Both are optional: the market is picked in the app.

## Reading an indicator

An indicator gives a series: one number per bar.

```python
fast = ema(20)
fast.last                # the last closed bar, the same as fast[-1]
fast[-2]                 # the bar before
fast > ema(50)           # a comparison reads the last closed bar
fast - ema(50)           # maths gives a new series
fast.shift(3)            # the same series three bars ago
cross_up(fast, ema(50))  # True on the bar it crosses above
```

Some indicators draw several lines, each with a name: `bollinger(20, 2).low`, `macd(12, 26, 9).signal`. Where the indicator has a direction, `.direction` is 1 while it points up, -1 down, 0 neither. Used whole, they stand for the figure the chart shows, which the reference names: `adx(14) > 25` is `adx(14).adx.last > 25`.

A value can be given by its name: `bollinger(bars=20, width=2.5)`. Pass a series first to compute an indicator on it instead of the price: `ema(rsi(14), 5)`.

Before an indicator has the bars it needs its value is not a number and its `.direction` is 0, so `x.direction.last == 1` is False there. A few stand at a fixed value instead: `stochastic` at 100, `mfi` and `rel_vol` at 50, `demarker` and `cmo` at 0. A long setting needs more than the 300 bars a test starts after: `ichimoku(9, 120, 240)` has no cloud until bar 360.

A day is the UTC day and a week starts on Monday, for every indicator that says day or week (`prev_day`, `prev_week`, the pivots, `opening_range`). The levels of `prev_day`, `prev_week` and the pivots are made from the day (or week) before, hold all through the day (or week) after it, and are the same on every timeframe. They are not a number during the first day (or week) of the data.

`opening_range` is made of the day's first candles and has a level only after them. On 1h its 4 hours are the first 4 candles of the day, and where candles are missing it takes longer than 4 hours. On 1d it never has a level.

`atr(14)` is the plain average of the last 14 ranges, as in MetaTrader 5. `natr`, `keltner` and `starc` use Wilder's average, which is `atr(14, "smoothed")`; `keltner` always takes it over 10 bars. On the app's sample market the two averages are 10 % apart on average, and on single bars up to 80 %, so `natr(14)` is not `atr(14)` divided by the close.

`price("close")` is the market's own column as a series (also "open", "high", "low", "volume"). `bar.close` is the one number of the bar that has just closed.

`series[-k]` reaches back as far as there are bars. `series.tolist()` gives the closed bars as plain numbers for Python's own `min`, `max` and `sum`: `min(bollinger_width(20, 2).tolist()[-120:])` is the narrowest of the last 120 bars. A band's `.size` is its `.high` minus its `.low`; MACD's `.hist` is its `.macd` minus its `.signal`.

A comparison (`>`, `<`) with a value that is not a number is False. The exponential averages (`ema` and what is made of them) have a number from the first bar, as in MetaTrader 5: they start at the first close and take a while to forget it. `ema(480)` at bar 300 is still 29 % that close. The ranges in the reference are what the app's sliders offer: a bot may pass a value outside them.

## Orders and the account

```python
self.buy()                                   # all of the balance
self.buy("50%")                              # half of it
self.buy(self.part)                          # the same, with part = Param("50%") on the class
self.buy(2000)                               # 2,000 USD
self.buy(self.cash, stop="2%", take="4%")    # closed 2 % against the entry, or 4 % for it
self.sell("50%")                             # the same, short. While long it closes ALL of the long and opens a short
self.close()                                 # close what is open
self.position                                # 1 long, -1 short, 0 flat
```

- Every order is a market order at the next open. There are no limit orders. An order with no `stop` has no stop, and one with no `take` has no take profit.
- A plain number as the size is USD: `self.buy(0.5)` buys half a dollar. A share is `"50%"`, a part of the cash, or a `Param("50%")` as it is: `self.buy(self.share)`. In a sum such a Param is the plain number 0.5: a quarter of the balance is `self.buy(self.cash * self.share / 2)`, and `self.buy(self.share / 2)` buys 25 cents.
- At a leverage above 1x, which is a setting of the test, every size is that many times larger: at 3x `self.buy(2000)` opens 6,000 USD.
- `self.sell()` is not the way out of a long, `self.close()` is: `self.sell()` closes the long and opens a short. No order sells a part of a position.
- Several orders placed on one bar all fill at the next open, in the order they were called: `self.close("Out")` then `self.buy()` while long closes the long and opens a new one; `self.buy()` then `self.sell()` opens a long and turns it short at the same price, for two fees more.
- `stop` and `take` are distances from the entry price, as a share above 0 and under 100%: `"2%"`, `"1.5%"` or 0.02. The test closes the position when price reaches one. A bar that reaches both is closed at the stop. A bar that opens beyond the stop closes it at that open, which is worse; one that opens beyond the take still closes it at the take's own price, never better.
- An order placed at one bar is filled before `on_bar` runs for the next, so `self.position` already shows it there. Closing a position ends its stop and take.
- A position still open on the last candle of a test is closed at that candle's close, and pays the fee for it.
- A loss that reaches the whole balance ends the account: the trade is `Liquidated`, and nothing opens after it. An order whose two fees, in and out, the balance can not pay is not opened. So no account ends below zero.
- A liquidation comes at the price that leaves nothing. A real venue closes the position earlier, at its maintenance margin.
- The worst drop is measured at the closes of the bars. Inside a bar the account can have been lower.
- The Sharpe ratio is the mean of the account's daily changes over their deviation, times the square root of 365. A day is 24 hours by the clock, counted from the first bar of the test, on every timeframe; a day without candles counts as a day the account did not move.
- A stop or a take reached inside a bar has closed the position before `on_bar` runs for that bar: `self.position` is 0 there and the bot may order again. A stop can be reached on the very bar whose open filled the order.
- `self.cash` is the balance, `self.equity` adds what the open position has made or lost, `self.entry` is the entry price. `self.bars_held` is how long it has been held: 1 on the bar whose open filled the order, and 1 again on the bar that filled a turn to the other side.
- `self.funding` is the funding of each bar as a share (0.0001 is 0.01 %): every charge the venue made during the bar, added up, so a 4h bar on a venue that charges hourly holds four. Above zero, longs pay it and shorts receive it; below zero, longs are paid. The indicators count it in percent: `funding_paid(24)` is the sum of what a long paid over the last 24 hours, `funding_yearly(24)` the same rate held for a year. Lighter and Hyperliquid charge every hour, the others every 1 to 8 hours, and a bar without a charge holds 0. Kuru has no funding: `funding()` is not a number there. A value an indicator calls hours is hours on every timeframe, rounded to whole bars, one bar at least.
- `self.bar_minutes` is how long a bar of the market it is running on lasts: 60 on 1h, 240 on 4h. A count of bars is a time only through it: five days are `5 * 24 * 60 / self.bar_minutes` bars.
- On the app's sample market (SOL on Lighter, 1h) a long paid 0.008 % over a middling 24 hours, more than 0.029 % over one in ten and 0.134 % over the worst.
- `self.log("text", value)` keeps a line for the report.

```python
from truefill import Bot, Param, bollinger, rsi, sma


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
```

## A bot made of rules

Instead of `on_bar`, write `signal`: return 1 to be long, -1 to be short, 0 for neither. The bot enters when the signal turns to a side, with the `stop` and `take` of the class. Set `exit_when_rules_stop = True` and it also leaves when the rules stop agreeing.

```python
from truefill import Bot, agree, direction, above, busy, supertrend, rsi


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
```

- `direction(x)` is the indicator's own direction. For a line on the price (an average, a band) up means the close is above it, so price above an average is `direction(ema(100))`. For one in its own pane, that it is above its middle. Some have a rule of their own. The reference says which, for each.
- `above(x, level)` and `below(x, level)` pick a side from a level, and the other side from the mirrored level: `above(rsi(14), 60)` is up over 60 and down under 40. An average has no middle, so no down side: for one average above another write `direction(cross(50, 200))`.
- `at_least(x, level)`, `at_most(x, level)` and `busy(times, bars=20)` are filters: they pick no side, they only let trades through.
- `agree(...)` needs every rule on one side, `most(...)` more than half of them. Both need every filter to pass: a filter that stops passing makes them 0.
- A rule's answer is a number, so `direction(x) == 1` works in `on_bar` too.
- The bot enters on the bar its signal changes to a side. After a stop or a take it waits for the signal to leave that side and come back.
- Long only: `return 1 if agree(...) == 1 else 0`. Such a bot never gets a signal for the other side, so give it `exit_when_rules_stop = True` or it leaves only by its stop or take.
- `signal` is handed no bar: `price("close").last` is the close of the bar that has just closed. A `Param` reads there as in `on_bar`, and `stop` and `take` may be one.

## A maker bot

A maker bot keeps quotes on the order book instead of trading on candles: Market making runs it on a recorded book, and on the live book on paper. It is a class that extends `Maker` and writes `on_book`, which is called when the bot may act: every `refresh_ms` of the stream's time, at a moment one of its quotes filled, and at a moment the best bid or ask price moved. It returns the quotes it wants resting.

```python
from truefill import Maker, Param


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
```

- `book.bid` and `book.ask` are the best prices, `book.mid` is halfway between them, `book.tick` is the price step. `book.bids(5)` and `book.asks(5)` are the best levels as `(price, coins)` pairs. It is the venue's book as recorded: the bot's own quotes are not in it.
- `on_book` returns a list of `self.bid(price, coins)` and `self.ask(price, coins)`, up to 20 a side; `None` leaves the quotes as they are and `[]` takes them all off. Sizes are coins: dollars are `usd / book.mid`.
- A quote only rests. One that would trade at once when it reaches the book is refused (`self.ask(book.bid, …)` is). A bid's price is rounded down onto the step and an ask's up (a sum like `book.bid - 2 * book.tick` that lands a hair off the step is read as on it), so `self.bid(book.bid, coins)` joins the queue of the best bid, behind what rests there. Two quotes at one price are one quote of both sizes.
- A quote at a price it already has keeps its place in the queue, and what is left of its size: the new size is not used. Any other is cancelled and a new one sent, which joins the back of its price; a cancel takes time, and the quote can fill until it lands. To change the size at the same price, take the quote off first.
- `self.held` is the coins held (below zero, short), `self.cash` the USD of every fill after fees, `self.pnl` the profit marked to the mid (to the last price while the book's two sides stand more than 2% apart), `self.fills` how many fills; all start at 0. `self.quotes` is what is working, each with `.side`, `.price` (as rounded onto the step), `.coins` left and `.resting`.
- `book.trades` are the public trades since the bot was last asked, oldest first, as `(time, price, coins, side)`; side 1 is a buyer who took an ask. `book.why` says why it is asked: `"fill"`, `"touch"` or `"time"`; when a fill and a move come at the same moment it is `"fill"`. What the bot remembers between calls it keeps on `self`, with a starting value as a plain line of the class (`quiet_until = 0`).
- The fee on a resting fill is a setting of the run (the Market making screen), not of the bot. The delays are the venue's, and that screen shows them. Nothing is sent anywhere: the quotes rest on a simulated venue fed the recorded book.
- A maker bot is not tested on candles and a candle bot does not quote. `Param` works the same in both.

```python
from truefill import Maker, Param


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
```

## A bot from another tester

A bot written for backtesting.py, Freqtrade, Pine or MQL5 has to be written again as a class with `on_bar`. An assistant can do it from this page and your file. Then test both on the same candles and compare the two lists of trades: Export report writes ours, one line a trade. In that file the side is the order that opened the trade: Buy is a long, Sell is a short.

```python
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
```

- Sizes: a plain number is dollars here. `buy(size=0.5)` of backtesting.py is half the balance: `self.buy("50%")`. A size in coins (`qty` in Pine, a whole number in backtesting.py) is `self.buy(coins * bar.close)`.
- Stops: `stop` and `take` are distances, not prices. `sl=` and `tp=` of backtesting.py, `stop=` and `limit=` of Pine's `strategy.exit` and MetaTrader's SL and TP are prices: a long's stop at `level` is `stop=(bar.close - level) / bar.close`. Freqtrade's `stoploss = -0.10` is `stop="10%"`.
- Indicators of one name are not always one formula. Ours follow MetaTrader 5. For the figures of Pine and TA-Lib (Freqtrade) write `atr(14, "smoothed")`, `adx_wilder(14)` and `macd(12, 26, 9, "exponential")`. `rsi`, `ema`, `sma` and `bollinger` are the same in all of them. `momentum` is not: ours is the price now as a percent of the price then, theirs is the difference, `price("close") - price("close").shift(10)`. Nor is `stochastic`.
- The bar that has just closed is `[-1]` here, `iloc[-1]` in Freqtrade, `[0]` in Pine and `[1]` in MQL5.
- Names: `next` of backtesting.py is `on_bar`, its `crossover` and Pine's `ta.crossover` are `cross_up(a, b)`, `ta.crossunder` is `cross_down(a, b)`, `self.position.close()` and `strategy.close` are `self.close()`. A row with `enter_long` in Freqtrade is a `self.buy()`, one with `exit_long` a `self.close()`.
- A trailing stop is kept by hand and looked at once a bar: remember the best close on `self`, and call `self.close("Trail")` when the close has fallen far enough from it.
- These have no counterpart: limit orders, adding to a position, several markets in one bot, an order inside a bar. A bot that lives on one of them gives another result here, not the same one.

## The unseen days

A test in the app keeps its last days apart: 100 unless Settings says otherwise, and never more than half the range. You tune the bot on the days before and look at the unseen days afterwards, as a fair check. Once you have looked at them they are no longer unseen: for a fresh check, get newer candles.

A script or a notebook runs the same tests with `truefill.test` and `truefill.optimise` (not from inside a bot). They take a fee of 0.028 % a side on every market unless you give your venue's, for example `fee=0.0005`. They leave no days out by themselves: every bar after the first 300 (`i0=300`) is in the figures, the last days too. `unseen_days` keeps those apart the way the app does:

- `truefill.test("my_bot.py", data, unseen_days=100)` gives the report of the days before, with three more keys: `unseen`, the figures of the last days run alone, `unseen_days`, how many days they are, and `unseen_stopped` (below).
- `truefill.optimise("my_bot.py", data, {"fast": [10, 15, 20]}, unseen_days=100)` gives a row for each value. Its figures are those of the days before, to choose by, and its `unseen` those of the last days.
- A bot that stops only in the last days keeps its result: `unseen` is None there, and `unseen_stopped` says why.
- `data` is a dataset file of the app (`.tfd`), or your own candles: `truefill.Session.from_columns(t, o, h, l, c, v)`. Those carry no funding, so none is paid.

## What a bot can not do

- On Kuru, a spot market, a short, a leverage above 1x, or a quote to sell coins you do not hold can not be made. A test counts them all the same.
- It can not read a bar that has not closed. These indicators redraw old bars or read ahead, so a bot is refused them: `reg_channel`, `vwap_from`, `volume_profile`, `fractals`, `zigzag`, `fibonacci`, `support_resistance`.
- These are drawings for the chart and give a bot neither a figure nor a direction: `sessions`, `fair_value_gaps`, `candle_patterns`, `round_numbers`.
- It can not add to a position: an order on the side already held is ignored, so a grid or buying more on the way down can not be tested. The report counts such orders (`orders`) and says so where there was money for them (`note`).
- A `Param` can not take the name of something a bot does or reads: `cash`, `equity`, `position`, `entry`, `bars_held`, `bar_minutes`, `funding`, `buy`, `sell`, `close`, `log`, `signal`, `on_bar`; in a maker bot, `on_book`, `bid`, `ask`, `held`, `cash`, `pnl`, `fills`, `quotes`; in both, `values` and `params`. The class is refused with a sentence that says so; only `params` ends in an error that does not name it. `stop` and `take` may be Params.
- Only Python's standard library without its windows (`tkinter`), `truefill` and the `.py` files beside your bot are there to import.

## Mistakes that cost a test

- A channel's high already holds the bar that has just closed, so the close is never above it. For a breakout compare with the bar before: `bar.close > donchian(20).high[-2]`.
- Every trade pays the fee twice, in and out. A bot that trades on most bars loses to fees whatever its signal.
- `bar.time` is the bar's open time in milliseconds, UTC.
- A line of several is read by its name, then as a series: `bollinger(20, 2).low.last`, not `bollinger(20, 2)[1]`.
- `supertrend(10, 3).up` is a number only while the trend is up, `.down` only while it is down. Read `supertrend(10, 3).direction.last`, or its line whichever way with `.last`.

## Reference

### Bot: what `self` has

Your bot is a class that extends it. Inside the class, `self` is the bot.

- `on_bar(bar)`: Write this: it is called once for every bar, just after it closed. Orders placed here fill at the next open.
- `signal()` -> int: Write this instead of `on_bar` for a bot made of rules: return 1 to be long, -1 short, 0 neither. It is handed no bar: `price("close").last` is the close of the bar that has just closed.
- `buy(size=None, stop=None, take=None)`: Go long at the next open. `size` is USD, `"50%"` of the balance (or a `Param("50%")`), or `self.cash` for all of it (the default), times the leverage of the test. `stop` and `take` are distances from the entry: `"2%"` or 0.02. A short is closed first.
- `sell(size=None, stop=None, take=None)`: Go short at the next open. `size`, `stop` and `take` as for `buy`. A long is closed first.
- `close(why=None)`: Close the position at the next open, if there is one; its stop and take end with it. `why` is the reason the report shows; "Stop" and "Take" are the engine's own words, so yours show as "Own stop" and "Own take".
- `position` -> int: 1 long, -1 short, 0 flat.
- `cash` -> Cash: The balance in USD. `self.buy(self.cash)` puts all of it in, `self.cash * 0.5` half.
- `equity` -> float: The balance plus what the open position has made or lost so far.
- `entry` -> float: The price the open position was entered at. When flat it is still that of the last one.
- `bars_held` -> int: How many bars the open position has been held: 1 on the bar whose open filled the order, 0 when flat.
- `bar_minutes` -> float: How long one bar of the market it is running on lasts, in minutes: 60 on 1h, 240 on 4h, 15 on 15m. A day is `24 * 60 / self.bar_minutes` bars: `self.bars_held >= 5 * 24 * 60 / self.bar_minutes` is five days.
- `funding` -> Series: Funding charged at each bar as a share (0.0001 is 0.01 %). Longs pay it when it is above zero. The indicator `funding()` is the same series in percent.
- `log(*text)`: Keep a line for the report: the values joined by a space (the last 1,000 lines are kept).
- `market` -> str: Optional: the line `market = "SOL"` in the class says which market it was written for. It is the venue's own symbol ("SOL", "ETH" on Lighter). A new bot is tested on it when the app holds it on the chart's venue, on the timeframe the class names or else the chart's. If not, it is tested on the chart's market.
- `timeframe` -> str: Optional: the line `timeframe = "1h"` in the class says which timeframe it was written for: "1m", "5m", "15m", "1h", "4h" or "1d". The app has no others and passes over any other word.
- `stop`: For a bot made of rules: the stop of its orders, a distance from the entry: "2%", 0.02 or a Param. Left out, its orders have no stop. In a bot with on_bar it is a name like any other, often a Param.
- `take`: For a bot made of rules: the take profit of its orders, a distance from the entry: "4%", 0.04 or a Param. Left out, its orders have no take profit.
- `exit_when_rules_stop` -> bool: Set it to True and a bot made of rules also closes on the bar its `signal` stops giving the side it holds (0, or the other side). Without it a position is left only by its stop, its take, or a signal for the other side.
- `params()` -> list: The Params of the class as the app lists them: name, value, range.
- `values()` -> dict: The value of every Param, by name.

### Bar: what `bar` has

The bar that has just closed: what `on_bar(self, bar)` is handed.

- `open` -> float: The price it opened at.
- `high` -> float: Its highest price.
- `low` -> float: Its lowest price.
- `close` -> float: The price it closed at.
- `volume` -> float: What traded during it, in coins.
- `time` -> int: Open time in milliseconds since 1970, UTC.
- `index` -> int: Its number in the data, from 0.

### Series

One number per bar, up to the bar that has just closed. What an indicator gives, and what maths on one gives: `ema(20) - ema(50)`. `series[-1]` is the last closed bar, `series[-2]` the one before; a comparison reads the last closed bar: `rsi(14) > 70`.

- `last` -> float: The value at the last closed bar.
- `shift(bars)` -> Series: The same series `bars` bars ago.
- `crossed_over(level)` -> Series: 1 on the bar the series goes from at or under `level` to over it, else 0.
- `crossed_under(level)` -> Series: 1 on the bar the series goes from at or over `level` to under it, else 0.
- `tolist()` -> list: Every closed bar as a list of plain numbers, oldest first; a value that is not a number yet is `nan`. For Python's own `min`, `max` and `sum`: `min(x.tolist()[-120:])`.

### Lines

What an indicator with several lines gives. Each line is a series with a name: `bollinger(20, 2).low`.

- `value` -> Series: The figure the chart shows for it, as a series: its first line unless the reference names another. The lines themselves stand for it in a comparison: `adx(14) > 25`.
- `last` -> float: Its figure at the last closed bar: `adx(14).last` is `adx(14).adx.last`.
- `direction` -> Series: 1 where it points up, -1 down, 0 nowhere.
- `lines` -> list: Every line it draws, in order.
- `names` -> list: The name of each line, in order: `macd(12, 26, 9).names` is `["macd", "signal", "hist"]`.

### Cash

What `self.cash` gives: the balance, as a number. Times a number it is that share of the balance: `self.buy(self.cash * 0.5)`.

- `share` -> float: The share of the balance it stands for: 1 for all of it, 0.5 after `self.cash * 0.5`.

### Indicator: an indicator of your own

An indicator of your own for the chart: a class that extends it and writes `compute`.

- `compute(price)` -> Series: Write this: return a series, or several as a dict of name and series. `price` is the close.
- `mark(out)` -> Series: Return a series that is 1 on the bars to mark with an arrow. `out` is what `compute` returned, the first of several.
- `pane` -> bool: Set it to True to draw the indicator in its own pane under the price.
- `lines` -> tuple: Levels drawn across its pane, for example (30, 70).
- `params()` -> list: The Params of the class as the app lists them: name, value, range.
- `values()` -> dict: The value of every Param, by name.

### Maker: what `self` has in a maker bot

A maker bot is a class that extends it and writes `on_book`. Inside the class, `self` is the bot.

- `on_book(book)` -> list: Write this: it is called when the bot may act, with the book as it is now. Return the quotes it wants resting, or None to leave them as they are. A list of `self.bid(price, coins)` and `self.ask(price, coins)`, any number a side up to 20. A quote already resting at a price in the list keeps its place in the queue; every other quote is cancelled, and a quote is sent for each new price. `[]` takes every quote off.
- `bid(price, coins)` -> Quote: A quote that buys `coins` at `price`, to put in the list `on_book` returns. Its price is rounded down onto the book's step.
- `ask(price, coins)` -> Quote: A quote that sells `coins` at `price`. Its price is rounded up onto the book's step.
- `held` -> float: Coins held now: above zero long, below zero short. It starts at 0.
- `cash` -> float: USD from every fill so far, after fees: it starts at 0, a buy takes from it and a sale adds to it.
- `pnl` -> float: The profit so far in USD, what is held valued at the mid: `self.cash + self.held * book.mid`. While the book's two sides stand more than 2% apart the mid is no price, and the last one counts: the last mid before that, or a public trade since.
- `fills` -> int: How many fills the bot's quotes have had.
- `quotes` -> list: The bot's quotes working now, bids first: a list of `Quote` the venue may still fill.
- `refresh_ms` -> int: How often the bot is asked, in milliseconds of the stream's time: `refresh_ms = 500`. 1000 unless set; 0 asks it at every moment of the stream.
- `look_on_fill` -> bool: True unless set: the bot is also asked at a moment one of its quotes filled (`book.why` is "fill").
- `look_on_touch` -> bool: True unless set: the bot is also asked at a moment the best bid or ask price moved (`book.why` is "touch"). A busy book moves many times a second: set it to False to be asked only on time and fills.
- `market` -> str: Optional: the line `market = "MON"` in the class says which market it was written for, the venue's own symbol.
- `params()` -> list: The Params of the class as the app lists them: name, value, range.
- `values()` -> dict: The value of every Param, by name.

### Book: what `book` has

The order book when a maker bot is asked: what `on_book(self, book)` is handed. It is the venue's book as recorded: the bot's own quotes are not in it.

- `t` -> int: The stream's time now, in milliseconds since 1970, UTC.
- `bid` -> float: The best bid's price.
- `ask` -> float: The best ask's price.
- `bid_size` -> float: The coins others rest at the best bid.
- `ask_size` -> float: The coins others rest at the best ask.
- `mid` -> float: Halfway between the best bid and the best ask.
- `spread_bps` -> float: The best ask less the best bid, in bps of the mid.
- `tick` -> float: The book's price step. A quote is put on it: a bid's price rounded down, an ask's up.
- `bids(n=10)` -> list: The best `n` bid levels, best first, as `(price, coins)` pairs (at most 50).
- `asks(n=10)` -> list: The best `n` ask levels, best first, as `(price, coins)` pairs (at most 50).
- `trades` -> list: The public trades since your bot was last asked, oldest first, as `(time, price, coins, side)` tuples (the newest 1,000). `side` is the taker's: 1 a buyer who took an ask, -1 a seller who hit a bid.
- `why` -> str: Why your bot is asked now: `"fill"` (one of its quotes filled at this moment), `"touch"` (the best bid or ask price moved since it was last asked) or `"time"`.

### Quote

A quote: an order that only rests on the book. `self.bid(price, coins)` and `self.ask(price, coins)` make one, `self.quotes` lists those working.

- `side` -> int: 1 a bid (it buys), -1 an ask (it sells).
- `price` -> float: Its price.
- `coins` -> float: The coins it buys or sells; of a quote working, what is left of it.
- `resting` -> bool: True once the venue said it rests on the book; False while it is on its way.

### Classes

- `class MyBot(Bot)`: Subclass it and write `on_bar` (or `signal` for a bot made of rules).
- `Param(value, lo=None, hi=None, *, min=None, max=None, step=None)`: A number the app can show as a slider and Optimise can search. `Param(15, 5, 60)`: the value, then the range it may take. `Param("2%")`: a share, read as 0.02; `Param("2%", "1%", "5%")`: a share with a range. A value written whole is searched in whole steps. `min` and `max` are other names for the range, `step` is the step of the slider and of the search. Without a range Optimise offers half to twice the value, and half of 15 is 7.5: give a whole number its range. Inside the bot `self.fast` is the plain number.
- `class MyIndicator(Indicator)`: An indicator of your own: write `compute(self, price)` and return a series (or several).
- `class MyMaker(Maker)`: A maker bot: it decides the quotes of paper market making. Subclass it and write `on_book`.

### Functions

- `price(column="close")` -> Series: A column of the market: open, high, low, close, volume.
- `cross_up(a, b)` -> bool: True on the bar `a` goes from at or under `b` to over it. `b` is a series or a plain number: `cross_up(rsi(14), 30)`. Both are read at the last closed bar and at the one before: `a[-1] > b[-1] and a[-2] <= b[-2]`. When `b` is a level that jumps (a pivot on the first bar of a day), the jump itself can be the cross.
- `cross_down(a, b)` -> bool: True on the bar `a` goes from at or over `b` to under it. `b` is a series or a plain number.

### Rules

- `direction(x)` -> Vote: The indicator's own direction: 1 up, -1 down, 0 neither. A line drawn on the price (an average, a band) points up while the close is above it, so price above an average is `direction(ema(100))`. One in its own pane points up while it is above its middle (RSI above 50). Some have a rule of their own (MACD: its line above its signal line). The reference says which, for each indicator. The answer is a number, so `direction(x) == 1` works in `on_bar` too.
- `above(x, level=None)` -> Vote: Up while it is above the level, down while it is below the mirrored level. The mirrored level is as far on the other side of the indicator's middle: `above(rsi(14), 60)` is down under 40. Only an indicator with a middle has a down side: those the reference calls up "while it is above" a number, and `macd`, `ppo`, `rvi`, `funding` and `funding_yearly`. All others, averages and `adx` too, say up or nothing. For one average above another write `direction(cross(50, 200))`. Without a level the indicator's usual one is used (50 for RSI; the reference names it, and where it names none it is 0). The level is a number, or a series read at the last closed bar; a plain series such as `price("close")` needs one. Of a band, a cloud, Supertrend or another indicator with an area, give one line: `above(bollinger(20, 2).mid, 100)`. Given whole they answer 0.
- `below(x, level=None)` -> Vote: Up while it is below the level (buy the fall), down while it is above the mirrored level. The level and its mirror as for `above`: `below(rsi(14), 30)` is up under 30 and down over 70.
- `at_least(x, level=None)` -> Vote: A filter: lets both sides through while it is above the level (equal to it does not pass). Without a level the indicator's usual one is used (25 for ADX). Of a band give one line, as in `above`.
- `at_most(x, level=None)` -> Vote: A filter: lets both sides through while it is below the level. Without a level the indicator's usual one is used.
- `busy(times=1.5, bars=20)` -> Vote: A filter: volume is more than `times` its average over `bars` bars (2 to 200).
- `agree(*votes)` -> int: 1 or -1 when every rule says that side and every filter passes, else 0. A rule that says 0 makes it 0.
- `most(*votes)` -> int: 1 or -1 when more than half of the rules say that side and every filter passes, else 0. A rule that says 0 counts among them, a filter does not.

### Indicators (132)

Each is a function. It gives a series unless lines are named; after each value comes its range. "Direction" is what `direction(x)` reads; an indicator with no direction gives 0 there. One with named lines and a direction has it as a series too: `supertrend(10, 3).direction`. The number of `heikin_ashi()` and of `impulse()` is a price: read those two with `direction(x)`.

#### Averages

- `sma(bars=20)`: Simple average. The plain average of the last closes. Values: bars 2 to 200. Direction: up while the close is above it.
- `ema(bars=20)`: Exponential average. Newer closes count more, so it turns sooner. Values: bars 2 to 200. Direction: up while the close is above it.
- `smma(bars=20)`: Smoothed average. A slow average that never fully drops old closes. Values: bars 2 to 200. Direction: up while the close is above it.
- `lwma(bars=20)`: Weighted average. The last close counts most, the oldest counts least. Values: bars 2 to 200. Direction: up while the close is above it.
- `dema(bars=20)`: Double exponential. Two averages combined to remove most of the delay. Values: bars 2 to 200. Direction: up while the close is above it.
- `tema(bars=20)`: Triple exponential. Three averages combined, faster again than the double. Values: bars 2 to 200. Direction: up while the close is above it.
- `ama(bars=9, fast=2, slow=30)`: Adaptive average. Runs with a trend, sits still when price goes nowhere. Values: bars 2 to 200, fast 2 to 30, slow 10 to 100. Direction: up while the close is above it.
- `frama(bars=14)`: Fractal adaptive. Uses how jagged price is to set its own speed. Values: bars 4 to 100. Direction: up while the close is above it.
- `vidya(momentum_bars=9, average_bars=12)`: Variable index. Speeds up when momentum is strong. Values: momentum_bars 2 to 200, average_bars 2 to 200. Direction: up while the close is above it.
- `hma(bars=20)`: Hull average. Very smooth and very quick, can overshoot turns. Values: bars 2 to 200. Direction: up while the close is above it.
- `zlema(bars=20)`: Zero lag average. Adds back the move the average missed. Values: bars 2 to 200. Direction: up while the close is above it.
- `t3(bars=10, volume_factor=0.7)`: T3. Six passes of smoothing with little delay. Values: bars 2 to 200, volume_factor 0 to 1. Direction: up while the close is above it.
- `alma(bars=20, offset=0.85, sigma=6)`: Arnaud Legoux. A bell curve decides which closes count. Values: bars 2 to 200, offset 0 to 1, sigma 1 to 12. Direction: up while the close is above it.
- `vwma(bars=20)`: Volume weighted average. Busy hours count more than quiet ones. Values: bars 2 to 200. Direction: up while the close is above it.
- `lsma(bars=25)`: Least squares average. Where the best straight line ends right now. Values: bars 2 to 200. Direction: up while the close is above it.
- `mcginley(bars=14)`: McGinley. Follows falls faster than rises. Values: bars 2 to 200. Direction: up while the close is above it.
- `trima(bars=20)`: Triangular average. An average of an average, smoothest of all. Values: bars 2 to 200. Direction: up while the close is above it.
- `median(bars=20)`: Moving median. The middle close, so one spike changes nothing. Values: bars 2 to 200. Direction: up while the close is above it.
- `ribbon(first=10, step=10)`: Ribbon of averages. Eight averages. Spread means trend, knots mean none. Values: first 3 to 30, step 2 to 30. Lines: .line0, .line1, .line2, .line3, .line4, .line5, .line6, .line7. Used whole it stands for `.line0`. Direction: up while the close is above it.
- `cross(fast=15, slow=140)`: Two averages. Buy where the fast one crosses above the slow one. Values: fast 2 to 100, slow 10 to 300. Lines: .fast, .slow. Used whole it stands for `.fast`. Direction: up while the fast average is above the slow one.

#### Trend

- `adx(bars=14)`: Average directional. Yellow over 25 means a real trend. The higher colour leads it. Values: bars 2 to 200. Lines: .adx, .plus, .minus. Used whole it stands for `.adx`. Direction: up while `.plus` is above `.minus`. Rules without a level start `at_least()` from 25, `at_most()` from 20.
- `adx_wilder(bars=14)`: Directional, Wilder. The original, slower version of the same idea. Values: bars 2 to 200. Lines: .adx, .plus, .minus. Used whole it stands for `.adx`. Direction: up while `.plus` is above `.minus`. Rules without a level start `at_least()` from 25, `at_most()` from 25.
- `psar(step=0.02, most=0.2)`: Parabolic SAR. Dots that trail price. They flip when the trend breaks. Values: step 0.005 to 0.1, most 0.05 to 0.5. Direction: up while the close is above it.
- `ichimoku(turn=9, base=26, span=52)`: Ichimoku. Above the cloud is up, below is down, inside is neither. Values: turn 3 to 60, base 10 to 120, span 20 to 240. Lines: .turn, .base. Used whole it stands for `.turn`. Direction: up while the close is above the cloud, down while it is below it, neither inside it. The cloud's two edges are the middle of `.turn` and `.base` and the middle of the highest high and the lowest low of `span` bars, both as they were `base` bars earlier.
- `supertrend(bars=10, width=3)`: Supertrend. One line under an up trend, over a down trend. Values: bars 2 to 200, width 1 to 8. Lines: .up, .down. Used whole it stands for whichever of the two is there. Direction: up while its line is under the price.
- `alligator(jaw=13, teeth=8, lips=5)`: Alligator. Three lines. Apart it is feeding, tangled it sleeps. Values: jaw 5 to 60, teeth 3 to 40, lips 2 to 30. Lines: .jaw, .teeth, .lips. Used whole it stands for `.jaw`. Direction: up while `.lips` is above `.teeth` and `.teeth` above `.jaw`, down in the opposite order, neither when they are tangled.
- `gator(jaw=13, teeth=8, lips=5)`: Gator. Bars grow on both sides while the trend widens. Values: jaw 5 to 60, teeth 3 to 40, lips 2 to 30. Lines: .upper, .lower. Used whole it stands for `.upper`. No direction.
- `aroon(bars=25)`: Aroon. How long since the last high and the last low. Values: bars 2 to 200. Lines: .up, .down. Used whole it stands for `.up`. Direction: up while `.up` is above `.down`. Rules without a level start `above()` from 0, `below()` from 0.
- `aroon_osc(bars=25)`: Aroon oscillator. Both Aroon lines as one. Over zero, highs are newer. Values: bars 2 to 200. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `vortex(bars=14)`: Vortex. Two lines swap places when the trend turns. Values: bars 2 to 200. Lines: .plus, .minus. Used whole it stands for `.plus`. Direction: up while `.plus` is above `.minus`.
- `reg_channel(bars=100, width=2)`: Regression channel. The best straight line and how far price strays from it. Values: bars 20 to 400, width 0.5 to 4. Lines: .mid, .high, .low. Refused in a bot. Used whole it stands for `.mid`.
- `slope(bars=14)`: Regression slope. How steep the best line is, in price per bar. Values: bars 2 to 200. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `chandelier(bars=22, width=3)`: Chandelier exit. A stop that hangs from the highest high. Values: bars 2 to 200, width 1 to 8. Lines: .up, .down. Used whole it stands for whichever of the two is there. Direction: up while its stop is under the price.
- `chande_kroll(bars=10, width=1, smooth=9)`: Chande Kroll stop. Two stops. Price above both is a clean up trend. Values: bars 2 to 200, width 0.5 to 5, smooth 2 to 40. Lines: .long, .short. Used whole it stands for `.long`. Direction: up while the close is above both of its stops, `.long` and `.short`, down while it is under both, neither between them.
- `choppiness(bars=14)`: Choppiness. Over 61.8 goes nowhere, under 38.2 is trending. Values: bars 2 to 200. No direction. Rules without a level start `at_least()` from 50, `at_most()` from 50.
- `vhf(bars=28)`: Horizontal filter. High when price travels straight, low when it wanders. Values: bars 2 to 200. No direction. Rules without a level start `at_least()` from 0, `at_most()` from 0.
- `stc(fast=23, slow=50, cycle=10)`: Schaff cycle. A faster MACD that swings between 0 and 100. Values: fast 5 to 60, slow 20 to 200, cycle 3 to 40. Direction: up while it is above 50. Rules without a level start `above()` from 50, `below()` from 50.
- `rwi(bars=14)`: Random walk. Over 1 means the move beats pure chance. Values: bars 3 to 40. Lines: .high, .low. Used whole it stands for `.high`. Direction: up while `.high` is above `.low`.
- `heikin_ashi()`: Heikin Ashi. Averaged candles. Long runs of one colour are the trend. Direction: up while the Heikin Ashi bar closes above its open.
- `impulse(bars=13)`: Elder impulse. Blue when trend and momentum both rise, orange when both fall. Values: bars 2 to 200. Direction: up while the exponential average of `bars` bars and the histogram of `macd(12, 26, 9, "exponential")` are both higher than a bar before, down while both are lower, neither when they disagree.

#### Momentum

- `rsi(bars=14)`: RSI. Over 70 ran up fast, under 30 fell fast. Values: bars 2 to 200. Direction: up while it is above 50. Rules without a level start `above()` from 50, `below()` from 40.
- `stochastic(bars=5, slow=3, signal=3)`: Stochastic. Where the close sits between the recent low and high. Values: bars 2 to 100, slow 1 to 20, signal 1 to 20. Lines: .k, .d. Used whole it stands for `.k`. Direction: up while it is above 50. Rules without a level start `above()` from 50, `below()` from 20.
- `stoch_rsi(bars=14, slow=3)`: Stochastic RSI. The stochastic of RSI. Its second line always averages 3 bars. Values: bars 2 to 200, slow 1 to 20. Lines: .k, .d. Used whole it stands for `.k`. Direction: up while it is above 50. Rules without a level start `above()` from 50, `below()` from 20.
- `macd(fast=12, slow=26, signal=9, signal_line="simple")`: MACD. The gap between two averages, and its own average. Values: fast 2 to 100, slow 5 to 200, signal 2 to 50, signal_line "simple" or "exponential". Lines: .macd, .signal, .hist. Used whole it stands for `.macd`. Direction: up while its line is above its signal line. Rules without a level start `above()` from 0, `below()` from 0.
- `osma(fast=12, slow=26, signal=9, signal_line="simple")`: MACD histogram. MACD minus its signal. Crosses zero when MACD crosses its signal. Values: fast 2 to 100, slow 5 to 200, signal 2 to 50, signal_line "simple" or "exponential". Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `cci(bars=14)`: Commodity channel. How far price is from its usual spread. Values: bars 2 to 200. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from -100.
- `momentum(bars=14)`: Momentum. Price now as a percent of price then. Values: bars 2 to 200. Direction: up while it is above 100. Rules without a level start `above()` from 100, `below()` from 100.
- `roc(bars=12)`: Rate of change. Percent gained or lost over the last bars. Values: bars 2 to 200. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `williams_r(bars=14)`: Williams %R. The stochastic read from the top down. Values: bars 2 to 200. Direction: up while it is above -50. Rules without a level start `above()` from -50, `below()` from -80.
- `demarker(bars=14)`: DeMarker. Compares new highs with new lows. Values: bars 2 to 200. Direction: up while it is above 0.5. Rules without a level start `above()` from 0.5, `below()` from 0.3.
- `trix(bars=14)`: TRIX. Speed of a triple average, with the noise gone. Values: bars 2 to 200. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `rvi(bars=10)`: Relative vigor. Do bars close stronger than they open? Values: bars 2 to 200. Lines: .line, .signal. Used whole it stands for `.line`. Direction: up while its line is above its signal line. Rules without a level start `above()` from 0, `below()` from 0.
- `bulls(bars=13)`: Bulls power. How far buyers push over the average. Values: bars 2 to 200. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `bears(bars=13)`: Bears power. How far sellers push under the average. Values: bars 2 to 200. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `awesome()`: Awesome. Fast minus slow average of the middle price. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `accelerator()`: Accelerator. Speed of the awesome oscillator. Turns first. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `ultimate(short=7, middle=14, long=28)`: Ultimate. Three speeds in one line, fewer false turns. Values: short 2 to 50, middle 5 to 100, long 10 to 200. Direction: up while it is above 50. Rules without a level start `above()` from 50, `below()` from 50.
- `tsi(long=25, short=13)`: True strength. Momentum smoothed twice. Its signal always averages 13 bars. Values: long 5 to 100, short 2 to 50. Lines: .line, .signal. Used whole it stands for `.line`. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `cmo(bars=14)`: Chande momentum. Gains minus losses, from -100 to 100. Values: bars 2 to 200. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `ppo(fast=12, slow=26, signal=9)`: Percent price. MACD in percent, so you can compare two coins. Values: fast 2 to 100, slow 5 to 200, signal 2 to 50. Lines: .hist, .ppo, .signal. Used whole it stands for `.ppo`. Direction: up while its line is above its signal line. Rules without a level start `above()` from 0, `below()` from 0. Both read `.hist`, not `.ppo`.
- `kst(signal=9)`: Know sure thing. Four speeds of change added together. Values: signal 2 to 40. Lines: .line, .signal. Used whole it stands for `.line`. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `fisher(bars=9)`: Fisher transform. Makes turning points sharp and easy to see. Values: bars 2 to 200. Lines: .line, .signal. Used whole it stands for `.line`. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `connors_rsi(rsi=3, streak=2, rank=100)`: Connors RSI. Built for quick dips. Under 10 is very stretched. Values: rsi 2 to 20, streak 2 to 20, rank 20 to 300. Direction: up while it is above 50. Rules without a level start `above()` from 50, `below()` from 50.
- `coppock(smooth=10)`: Coppock. A slow curve made to find long bottoms. Values: smooth 2 to 40. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.

#### Volatility

- `bollinger(bars=20, width=2)`: Bollinger bands. Wide when price is wild, tight before a move. Values: bars 2 to 200, width 0.5 to 5. Lines: .high, .low, .mid, .size. Used whole it stands for `.mid`. Direction: up while the close is above its middle line.
- `bollinger_b(bars=20, width=2)`: Bollinger %B. Where price sits inside the bands. 1 is the top. Values: bars 2 to 200, width 0.5 to 5. Direction: up while it is above 0.5. Rules without a level start `above()` from 0.05, `below()` from 0.05.
- `bollinger_width(bars=20, width=2)`: Bollinger width. Lowest point often comes right before a big move. Values: bars 2 to 200, width 0.5 to 5. No direction. Rules without a level start `at_least()` from 4, `at_most()` from 4.
- `envelopes(bars=14, distance=1.5)`: Envelopes. A fixed distance above and below an average. Values: bars 2 to 200, distance 0.1 to 10. Lines: .high, .low, .mid, .size. Used whole it stands for `.mid`. Direction: up while the close is above its middle line.
- `keltner(bars=20, width=2)`: Keltner channel. Like Bollinger, but the range is always averaged over 10 bars. Values: bars 2 to 200, width 0.5 to 5. Lines: .high, .low, .mid, .size. Used whole it stands for `.mid`. Direction: up while the close is above its middle line.
- `donchian(bars=20)`: Donchian channel. The highest high and lowest low. Breaks start trends. Values: bars 2 to 200. Lines: .high, .low, .mid, .size. Used whole it stands for `.mid`. Direction: up while the close is above its middle line.
- `starc(average=6, range=15, width=2)`: Starc bands. A short average with range around it. Values: average 2 to 60, range 2 to 60, width 0.5 to 5. Lines: .high, .low, .mid, .size. Used whole it stands for `.mid`. Direction: up while the close is above its middle line.
- `atr(bars=14, average="simple")`: Average true range. How far one bar usually travels. Good for stops. Values: bars 2 to 200, average "simple" or "smoothed". No direction. Rules without a level start `at_least()` from 0, `at_most()` from 0.
- `natr(bars=14)`: Range in percent. How far a bar travels, in percent of price. Smoothed average. Values: bars 2 to 200. No direction. Rules without a level start `at_least()` from 1.2, `at_most()` from 1.2.
- `true_range()`: True range. The full travel of each bar, gaps included. No direction.
- `stdev(bars=20)`: Standard deviation. How spread out the last closes are. Values: bars 2 to 200. No direction.
- `hist_vol(bars=20)`: Historical volatility. Yearly volatility from closes. Values: bars 2 to 200. No direction. Rules without a level start `at_least()` from 60, `at_most()` from 60.
- `parkinson(bars=20)`: Parkinson. Yearly volatility from highs and lows. Values: bars 2 to 200. No direction.
- `garman_klass(bars=20)`: Garman Klass. Yearly volatility from all four prices. Values: bars 2 to 200. No direction.
- `yang_zhang(bars=20)`: Yang Zhang. The steadiest yearly estimate, counts gaps too. Values: bars 2 to 200. No direction.
- `chaikin_vol(bars=10, change=10)`: Chaikin volatility. Is the range growing or shrinking? Values: bars 2 to 200, change 2 to 60. No direction.
- `squeeze(bars=20, width=2, channel=1.5)`: Squeeze. Yellow dots are the squeeze. The bars show which way it breaks. Values: bars 2 to 200, width 0.5 to 5, channel 0.5 to 4. Lines: .momentum, .zero, .on. Used whole it stands for `.momentum`. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `mass(average=9, sum=25)`: Mass index. Over 27 and back under 26.5 warns of a turn. Values: average 2 to 40, sum 5 to 100. No direction.
- `ulcer(bars=14)`: Ulcer index. Only counts the pain, the depth of drops. Values: bars 2 to 200. No direction.
- `rel_vol(bars=14, deviation=10)`: Relative volatility. RSI, but counting volatility instead of price. Values: bars 2 to 200, deviation 2 to 60. Direction: up while it is above 50. Rules without a level start `above()` from 50, `below()` from 50.

#### Volume

- `volume(average=20)`: Volume. Blue bars closed up, orange bars closed down. Values: average 2 to 200. Lines: .volume, .average. Used whole it stands for `.volume`. No direction.
- `obv()`: On balance volume. Adds volume on up bars, takes it off on down bars. Direction: up while it is above its own 20 bar exponential average.
- `acc_dist()`: Accumulation. Counts where in its range each bar closed. Direction: up while it is above its own 20 bar exponential average.
- `chaikin_osc(fast=3, slow=10)`: Chaikin oscillator. Speed of accumulation. Values: fast 2 to 30, slow 5 to 60. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `mfi(bars=14)`: Money flow. RSI with volume. Over 80 is crowded. Values: bars 2 to 200. Direction: up while it is above 50. Rules without a level start `above()` from 50, `below()` from 30.
- `force(bars=13)`: Force index. Size of the move times the volume behind it. Values: bars 2 to 200. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `bw_mfi()`: Market facilitation. How far price moves for each million units traded. No direction.
- `cmf(bars=20)`: Chaikin money flow. Over zero, buyers close the bars. Values: bars 2 to 200. Direction: up while it is above 0. Rules without a level start `above()` from 0.1, `below()` from 0.1.
- `vwap(starts_each="day")`: VWAP. The average price everyone paid since the start. Values: starts_each "day" or "week". Direction: up while the close is above it.
- `vwap_bands(starts_each="day", width=2)`: VWAP bands. VWAP and how far price usually strays from it. Values: starts_each "day" or "week", width 0.5 to 5. Lines: .high, .low, .mid, .size. Used whole it stands for `.mid`. Direction: up while the close is above its middle line.
- `vwap_from(bars_back=140)`: Anchored VWAP. VWAP over the last bars you set. The start moves with each bar. Values: bars_back 10 to 600. Lines: .high, .low, .mid, .size. Refused in a bot. Used whole it stands for `.mid`.
- `volume_profile(bars=160, rows=40)`: Volume profile. Volume at each price. Yellow is the busiest price. Values: bars 20 to 800, rows 12 to 80. Refused in a bot.
- `pvt()`: Price volume trend. Volume counted by the size of each move. Direction: up while it is above its own 20 bar exponential average.
- `emv(bars=14)`: Ease of movement. High when price rises on little volume, low when it falls on little. Values: bars 2 to 200. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `nvi(average=100)`: Negative volume. Only counts quiet bars, where patient money trades. Values: average 10 to 255. Lines: .line, .signal. Used whole it stands for `.line`. Direction: up while it is above its own average.
- `pvi(average=100)`: Positive volume. Only counts busy bars, where the crowd trades. Values: average 10 to 255. Lines: .line, .signal. Used whole it stands for `.line`. Direction: up while it is above its own average.
- `klinger(fast=34, slow=55, signal=13)`: Klinger. Long money flow against short money flow. Values: fast 5 to 100, slow 10 to 200, signal 2 to 50. Lines: .line, .signal. Used whole it stands for `.line`. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `volume_osc(fast=5, slow=10)`: Volume oscillator. Is volume picking up or drying up? Values: fast 2 to 50, slow 5 to 100. No direction.
- `delta()`: Volume delta. Market buys minus market sells in each bar. Figures of Binance: a test stops where the market has none, and a paper bot can not use it. Direction: up while it is above 0. Rules without a level start `above()` from 0, `below()` from 0.
- `cvd()`: Cumulative delta. Delta added up. Price up while it falls is weak. Figures of Binance: a test stops where the market has none, and a paper bot can not use it. Direction: up while it is above its own 20 bar exponential average.

#### Levels

- `pivots(from_each="day")`: Classic pivots. Yesterday turned into levels for today. Values: from_each "day" or "week". Lines: .pivot, .r1, .s1, .r2, .s2, .r3, .s3. Used whole it stands for `.pivot`. Direction: up while the close is above `.pivot`.
- `pivots_fib(from_each="day")`: Fibonacci pivots. Pivots spaced by 38.2, 61.8 and 100 percent. Values: from_each "day" or "week". Lines: .pivot, .r1, .s1, .r2, .s2, .r3, .s3. Used whole it stands for `.pivot`. Direction: up while the close is above `.pivot`.
- `pivots_camarilla(from_each="day")`: Camarilla pivots. Tight levels for trading inside the day. Values: from_each "day" or "week". Lines: .pivot, .r1, .s1, .r2, .s2, .r3, .s3, .r4, .s4. Used whole it stands for `.pivot`. Direction: up while the close is above `.pivot`.
- `pivots_woodie(from_each="day")`: Woodie pivots. Pivots that lean on today's open. Values: from_each "day" or "week". Lines: .pivot, .r1, .s1, .r2, .s2. Used whole it stands for `.pivot`. Direction: up while the close is above `.pivot`.
- `fractals(each_side=2)`: Fractals. Marks highs with lower neighbours and lows with higher ones. Values: each_side 1 to 10. Refused in a bot.
- `zigzag(turn=4)`: ZigZag. Joins the big turns and hides the rest. Values: turn 0.5 to 15. Refused in a bot.
- `fibonacci(bars=160)`: Fibonacci. Splits the last big swing. 61.8 is the one people watch. Values: bars 20 to 600. Refused in a bot.
- `support_resistance(bars=400, touches=3)`: Support and resistance. Prices that stopped the market more than once. Values: bars 60 to 1000, touches 2 to 8. Refused in a bot.
- `prev_day()`: Yesterday. High, low and close of the day before. Lines: .high, .low, .close. Used whole it stands for `.high`. Direction: up while the close is above `.high`, the high of the day before, down while it is under `.low`, neither between them.
- `prev_week()`: Last week. High, low and close of the week before. Lines: .high, .low, .close. Used whole it stands for `.high`. Direction: up while the close is above `.high`, the high of the week before, down while it is under `.low`, neither between them.
- `opening_range(hours=4)`: Opening range. The first hours set a box. Trade the break. Values: hours 1 to 12. Lines: .up, .down. Used whole it stands for `.up`. Direction: up while the close is above the range (`.up`), down while it is under it (`.down`), neither inside it. On 1d it never has a level.
- `sessions()`: Sessions. Asia, Europe and the US, each in its own box. For the chart only: no figure in a bot. No direction. Drawn on candles of 1h and shorter.
- `fair_value_gaps(smallest=0.3)`: Fair value gaps. Prices the market jumped over, until it comes back. Values: smallest 0.05 to 3. For the chart only: no figure in a bot. No direction.
- `candle_patterns(show="all")`: Candle patterns. Finds engulfing bars, hammers and shooting stars. Values: show "all" or "engulfing" or "hammer" or "star". For the chart only: no figure in a bot. No direction.
- `round_numbers(every=5)`: Round numbers. Where people like to place orders. Values: every 1 to 25. For the chart only: no figure in a bot. No direction.

#### Perps

- `funding()`: Funding rate. Over zero, longs pay shorts, every 1 to 8 hours by venue. No direction. Rules without a level start `above()` from 0, `below()` from 0.
- `funding_paid(hours=168)`: Funding paid. What a long paid over the hours you set, in percent. Values: hours 24 to 720. No direction.
- `funding_yearly(hours=24)`: Funding, yearly. The same rate held for a year. Values: hours 1 to 168. No direction. Rules without a level start `above()` from -5, `below()` from -5.
- `funding_gap(hours=8)`: Funding gap. Against the funding of Hyperliquid, as a yearly rate. Values: hours 1 to 72. Figures of Hyperliquid: a test stops where the market has none, and a paper bot can not use it. No direction.
- `open_interest()`: Open interest. How many contracts are still open. Figures of Binance, the last 30 days, not on 1m candles: a test stops where the market has none, and a paper bot can not use it. No direction.
- `oi_change(hours=24)`: Interest change. Growing means new money is coming in. Values: hours 1 to 168. Figures of Binance, the last 30 days, not on 1m candles: a test stops where the market has none, and a paper bot can not use it. No direction.
- `oi_price(hours=12)`: Price and interest. Colours each bar by who is entering and who is leaving. Values: hours 1 to 72. Figures of Binance, the last 30 days, not on 1m candles: a test stops where the market has none, and a paper bot can not use it. No direction.
- `accounts_long()`: Accounts long. Percent of accounts that are long. Figures of Binance, the last 30 days, not on 1m candles: a test stops where the market has none, and a paper bot can not use it. No direction.
- `top_long()`: Top traders long. The same for the biggest accounts, by size. Figures of Binance, the last 30 days, not on 1m candles: a test stops where the market has none, and a paper bot can not use it. No direction.
- `taker_ratio(hours=6)`: Buyers against sellers. Over 1, market buyers are the bigger side. Values: hours 1 to 72. Figures of Binance: a test stops where the market has none, and a paper bot can not use it. Direction: up while it is above 1. Rules without a level start `above()` from 1, `below()` from 1.
- `premium(hours=4)`: Premium. Perp price against the spot index. Values: hours 1 to 72. Figures of Binance: a test stops where the market has none, and a paper bot can not use it. No direction.
- `venue_gap()`: Gap between venues. Against the price on Hyperliquid, in hundredths of a percent. Figures of Hyperliquid: a test stops where the market has none, and a paper bot can not use it. No direction.

#### MT5

- `ma(bars=14, method="simple")`: Moving average. One average, four ways to count it. Values: bars 2 to 200, method "simple" or "exponential" or "smoothed" or "weighted". Direction: up while the close is above it.
