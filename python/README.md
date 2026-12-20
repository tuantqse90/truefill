# truefill

Write a trading bot in Python and test it on past candles, with the same engine and the same 140 indicators as the
Truefill app.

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

```
pip install truefill
truefill test ma_cross.py --data SOL-1h.tfd
```

One wheel per system (macOS on Apple silicon or Intel, Linux on x86_64 or aarch64, Windows on x64) for every Python
from 3.10. The command `truefill` (also `python -m truefill`) tests a bot (`test`), lists a file's bots and their
parameters (`describe`), lists every indicator (`indicators`) and prints the whole library as one page (`docs`), for
you or for an AI assistant to read. A dataset (`.tfd`) is a market's candles and funding as the app saves them; the
repository has one, `crates/host/assets/sample_sol_lighter_1h.tfd`, where this bot makes +$5,066.73 in 118 trades.

A bot decides when a bar has closed and its orders fill at the next open. Fees, funding, stops and takes are counted
the way the app counts them: the two give the same result to the cent.

This library is the bar test: candles, funding, indicators, rules. A maker bot (`Maker`, in `DOCS.md`) is written with
it too: the app's Market making runs it on a recorded or live order book through the quoter in this library's
compiled core, which is built on [Monte](https://github.com/monad-xyz/monte), an open-source order book simulator
(Apache 2.0; its licence and a NOTICE are in the wheel). The app's true fill, a test's orders replayed on a recorded
order book, is not in this library.
