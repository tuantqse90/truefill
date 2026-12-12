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
python -m truefill test ma_cross.py --data SOL-1h.tfd
```

A bot decides when a bar has closed and its orders fill at the next open. Fees, funding, stops and takes are counted
the way the app counts them: the two give the same result to the cent.

This library is the bar test: candles, funding, indicators, rules. The Truefill app also replays a test's orders on a
recorded order book ("true fill"); that part is built on [Monte](https://github.com/monad-xyz/monte), an open-source
order book simulator, and is not in this library.
