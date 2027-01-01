# truefill

Write a trading bot in Python and test it on past candles, with the same engine as the Truefill app and its indicators:
132 functions. The nine that read an order book are in the app only.

```python
from truefill import Bot, Param, ema, cross_up, cross_down

class MaCross(Bot):
    fast = Param(15, 5, 60)
    slow = Param(140, 40, 260)
    stop = Param("2%")
    take = Param("4%")

    def on_bar(self, bar):
        fast, slow = ema(self.fast), ema(self.slow)
        if cross_up(fast, slow):
            self.close()
            self.buy(self.cash, stop=self.stop, take=self.take)
        if cross_down(fast, slow):
            self.close()
            self.sell(self.cash, stop=self.stop, take=self.take)
```

Truefill is not on PyPI. A package of that name there is not ours: do not install it. Build it from the repository, with
[Rust](https://rustup.rs) and [uv](https://docs.astral.sh/uv/) installed. These lines are for macOS and Linux; on Windows
run them in Git Bash, with `.venv/Scripts` where they say `.venv/bin`:

```
git clone https://github.com/tuantqse90/truefill && cd truefill
uv venv .venv --python 3.13
VIRTUAL_ENV=$PWD/.venv uvx maturin develop --release
.venv/bin/truefill test bots/ma_cross.py --data crates/host/assets/sample_sol_lighter_1h.tfd
```

Once published there is one wheel per system (macOS on Apple silicon or Intel, Linux on x86_64 or aarch64, Windows on
x64) for every Python from 3.10. The command `truefill` of this library (also `python -m truefill`) tests a bot
(`test`), lists a file's bots and their parameters (`describe`), lists every indicator (`indicators`) and prints the
whole library as one page (`docs`), for you or for an AI assistant to read. The app has a command `truefill` too, which
is another one: it reads a CSV of candles and prices trades on an order book. A dataset (`.tfd`) is a market's candles
and funding as the app saves them: the app keeps one for each market you tested, in `cache/` inside its data folder
(`~/Library/Application Support/xyz.truefill.app` on macOS). The repository has one too,
`crates/host/assets/sample_sol_lighter_1h.tfd`, where this bot makes +$5,066.73 in 118 trades: 400 days, of which the
first 300 bars warm it up and 387.5 days are traded, the last 100 with them.

`test` ends with 0 when there is a result, 1 when the bot stopped on a mistake or made no trade (it says why) or when a
file or the class of `--name` is not there, and 2 when an option is wrong. Orders that did nothing because the bot
already held that side are counted in the report (`orders`), and `note` says so where the balance had money for them: a
grid can not be tested here.

Your own candles need no `.tfd`: `s = truefill.Session.from_columns(t, o, h, l, c, v)` takes six lists of one length,
`t` the open time of each bar in milliseconds, UTC. `truefill.test("my_bot.py", s)` then gives the report as a dict
(`net` in dollars, `trades` the list of trades). It takes a fee of 0.028% a side, whatever market the candles are of;
give your venue's with `fee=0.0005`. The first 300 bars only warm up the bot (`i0=300`), so a shorter file gives no
trade, and these candles carry no funding: the sample's own candles, given this way, make +$5,181.41 in the same 118
trades.

The app keeps the last 100 days unseen while you tune a bot: you look at them afterwards, as a fair check. `truefill.test`
and `truefill.optimise` keep no days back by themselves: every bar after the first 300 is in the figures. `unseen_days=100`
splits them the way the app does: the figures are those of the days before, and `unseen` has those of the last days, run
alone. A bot that stops only there keeps its result, and `unseen_stopped` says why. The command says when unseen days are in its figure (`unseen_note` with `--json`), and `--to` leaves them out. Once
you have looked at those days they are no longer unseen: for a fresh check, get newer candles.

A bot decides when a bar has closed and its orders fill at the next open. Fees, funding, stops and takes are counted
the way the app counts them: with the same candles, funding, deposit, fee and leverage the two give the same result to the
cent.

This library is the bar test: candles, funding, indicators, rules. A maker bot (`Maker`, in `DOCS.md`) is written with
it too: the app's Market making runs it on a recorded or live order book through the quoter in this library's
compiled core, which is built on [Monte](https://github.com/monad-xyz/monte), an open-source order book simulator
(Apache 2.0; its licence and a NOTICE are in the wheel). The app's true fill, a test's orders replayed on a recorded
order book, is not in this library.
