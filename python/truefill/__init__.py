"""Truefill: write a trading bot in Python and test it on past candles.

A bot decides when a bar has closed; its orders fill at the next open. Everything an indicator returns is "as of
the last closed bar": ``ema(15).last``, ``rsi(14)[-2]``, ``macd(12, 26, 9).signal``.

A maker bot (``Maker``) decides the quotes of paper market making instead: it is shown the order book when it may
act, and answers the bid and ask quotes it wants resting.
"""

from __future__ import annotations

import inspect as _inspect
import re as _re

from . import _core
from ._core import Bar, Book, Lines, Quote, Series, Session

__version__ = _core.__version__

_session: Session | None = None


def _s() -> Session:
    if _session is None:
        raise RuntimeError("no market is open: run the bot with truefill.test(), the app, or `python -m truefill test`")
    return _session


def _use(session: Session | None) -> Session | None:
    """Make `session` the market every indicator and order talks to. Returns the one before."""
    global _session
    before, _session = _session, session
    return before


def _share(v) -> float:
    """"2%" -> 0.02. A number is taken as it is."""
    if isinstance(v, str):
        t = v.strip()
        if t.endswith("%"):
            return float(t[:-1]) / 100.0
        return float(t)
    return v


class _Percent(float):
    """The value of a Param written with a % sign. Handed to `buy` or `sell` as it is, it is that share of the balance, as "50%" is.
    In a sum it is the plain number, so `1000 * self.part` stays dollars and `self.part * self.cash` a share."""

    def __mul__(self, k):
        return float(self) * k


class Param:
    """A number the app can show as a slider and Optimise can search.

    ``Param(15, 5, 60)``: the value, then the range it may take. ``Param("2%")``: a share, read as 0.02;
    ``Param("2%", "1%", "5%")``: a share with a range. A value written whole is searched in whole steps.
    ``min`` and ``max`` are other names for the range, ``step`` is the step of the slider and of the search.
    Without a range Optimise offers half to twice the value, and half of 15 is 7.5: give a whole number its range.
    Inside the bot ``self.fast`` is the plain number.
    """

    def __init__(self, value, lo=None, hi=None, *, min=None, max=None, step=None):
        self.raw = value
        self.percent = isinstance(value, str) and value.strip().endswith("%")
        self.value = _share(value)
        self.lo = _share(lo if lo is not None else min) if (lo is not None or min is not None) else None
        self.hi = _share(hi if hi is not None else max) if (hi is not None or max is not None) else None
        self.step = step
        self.name = None

    def __set_name__(self, owner, name):
        self.name = name
        # `signal = Param(9)` would replace Bot.signal and fail later with "'int' object is not callable"
        for base in owner.__mro__[1:]:
            have = vars(base).get(name)
            if callable(have) or isinstance(have, property):
                raise TypeError(f"a Param can not be called {name}: {base.__name__} already has {name}. Pick another name.")

    def __get__(self, obj, owner=None):
        if obj is None:
            return self
        v = obj.__dict__.get("_p_" + self.name, self.value)
        return _Percent(v) if self.percent else v

    def __set__(self, obj, value):
        obj.__dict__["_p_" + self.name] = _share(value)

    def describe(self) -> dict:
        return {"name": self.name, "value": self.value, "lo": self.lo, "hi": self.hi, "step": self.step, "percent": self.percent,
                "whole": isinstance(self.value, int) and not isinstance(self.value, bool)}


class _WithParams:
    def __init__(self, **params):
        known = {p["name"] for p in self.params()}
        for k, v in params.items():
            if k not in known:
                raise TypeError(f"{type(self).__name__} has no parameter called {k}")
            setattr(self, k, v)

    @classmethod
    def params(cls) -> list[dict]:
        """The Params of the class as the app lists them: name, value, range."""
        out, seen = [], set()
        for c in cls.__mro__:
            for k, v in vars(c).items():
                if isinstance(v, Param) and k not in seen:
                    seen.add(k)
                    out.append(v.describe())
        return out

    def values(self) -> dict:
        """The value of every Param, by name."""
        return {p["name"]: getattr(self, p["name"]) for p in self.params()}


class Cash(float):
    """The balance. Passed to ``buy`` or ``sell`` it means "this share of the balance when the order fills"."""

    share = 1.0

    def _scaled(self, k) -> "Cash":
        c = Cash(float(self) * k)
        c.share = self.share * k
        return c

    def __mul__(self, k):
        return self._scaled(k) if isinstance(k, (int, float)) and not isinstance(k, Cash) else float(self) * k

    __rmul__ = __mul__

    def __truediv__(self, k):
        return self._scaled(1.0 / k) if isinstance(k, (int, float)) and not isinstance(k, Cash) else float(self) / k


class Bot(_WithParams):
    """Subclass it and write ``on_bar`` (or ``signal`` for a bot made of rules)."""

    market: str | None = None
    timeframe: str | None = None
    stop = None
    take = None
    #: A bot made of rules also closes when its rules stop agreeing with the position.
    exit_when_rules_stop = False

    # ---- the account
    @property
    def cash(self) -> Cash:
        """The balance in USD. ``self.buy(self.cash)`` puts all of it in, ``self.cash * 0.5`` half."""
        return Cash(_s().cash)

    @property
    def equity(self) -> float:
        """The balance plus what the open position has made or lost so far."""
        return _s().equity

    @property
    def position(self) -> int:
        """1 long, -1 short, 0 flat."""
        return _s().position

    @property
    def entry(self) -> float:
        """The price the open position was entered at. When flat it is still that of the last one."""
        return _s().entry

    @property
    def bars_held(self) -> int:
        """How many bars the open position has been held: 1 on the bar whose open filled the order, 0 when flat."""
        return _s().bars_held

    @property
    def bar_minutes(self) -> float:
        """How long one bar of the market it is running on lasts, in minutes: 60 on 1h, 240 on 4h, 15 on 15m.

        A day is ``24 * 60 / self.bar_minutes`` bars: ``self.bars_held >= 5 * 24 * 60 / self.bar_minutes`` is five days.
        """
        m = _s().bar_minutes
        return int(m) if m == int(m) else m

    @property
    def funding(self) -> Series:
        """Funding charged at each bar as a share (0.0001 is 0.01 %). Longs pay it when it is above zero. The indicator ``funding()`` is the same series in percent."""
        return _s().column("funding")

    # ---- orders: they fill at the next open
    def _order(self, side, size, stop, take):
        if size is None:
            kind, amount = "share", 1.0
        elif isinstance(size, Cash):
            kind, amount = "share", size.share
        elif isinstance(size, _Percent):
            kind, amount = "share", float(size)
        elif isinstance(size, str) and size.strip().endswith("%"):
            kind, amount = "share", _share(size)
        else:
            kind, amount = "usd", float(_share(size))
        _s().order(side, kind, amount, None if stop is None else float(_share(stop)), None if take is None else float(_share(take)))

    def buy(self, size=None, stop=None, take=None):
        """Go long at the next open. ``size`` is USD, ``"50%"`` of the balance (or a ``Param("50%")``), or ``self.cash`` for all of it (the default), times the leverage of the test.

        ``stop`` and ``take`` are distances from the entry: ``"2%"`` or 0.02. A short is closed first.
        """
        self._order(1, size, stop, take)

    def sell(self, size=None, stop=None, take=None):
        """Go short at the next open. ``size``, ``stop`` and ``take`` as for ``buy``. A long is closed first."""
        self._order(-1, size, stop, take)

    def close(self, why=None):
        """Close the position at the next open, if there is one; its stop and take end with it. ``why`` is the reason the report shows; "Stop" and "Take" are the engine's own words, so yours show as "Own stop" and "Own take"."""
        _s().close(why)

    def log(self, *text):
        """Keep a line for the report: the values joined by a space (the last 1,000 lines are kept)."""
        lines = self.__dict__.setdefault("_log", [])
        lines.append([_s().column("time").last, " ".join(str(t) for t in text)])
        if len(lines) > 1000:
            del lines[0]

    # ---- a bot made of rules writes signal() and nothing else
    def signal(self) -> int:
        """Write this instead of ``on_bar`` for a bot made of rules: return 1 to be long, -1 short, 0 neither.

        It is handed no bar: ``price("close").last`` is the close of the bar that has just closed.
        """
        return 0

    def _prime(self):
        if type(self).signal is not Bot.signal:
            self.__dict__["_sig"] = self._asked()

    def _asked(self) -> int:
        s = self.signal()
        try:
            return int(s)
        except (TypeError, ValueError):
            from ._run import _at
            raise _at(TypeError(f"signal returned {s!r}. Return 1 for long, -1 for short, 0 for neither."), type(self).signal) from None

    def on_bar(self, bar: Bar):
        """Write this: it is called once for every bar, just after it closed. Orders placed here fill at the next open."""
        s = self._asked()
        before = self.__dict__.get("_sig", 0)
        self.__dict__["_sig"] = s
        pos = _s().position
        if self.exit_when_rules_stop and pos and s != pos:
            self.close("Rules")
        if s and s != before and s != pos:
            (self.buy if s > 0 else self.sell)(self.cash, stop=self.stop, take=self.take)


class Maker(_WithParams):
    """A maker bot: it decides the quotes of paper market making. Subclass it and write ``on_book``."""

    market: str | None = None
    #: How often the bot is asked, in milliseconds of the stream's time.
    refresh_ms = 1000
    #: Also ask the bot at a moment one of its quotes filled.
    look_on_fill = True
    #: Also ask the bot at a moment the best bid or ask price moved.
    look_on_touch = True
    _book = None

    def on_book(self, book: Book):
        """Write this: it is called when the bot may act, with the book as it is now. Return the quotes it wants resting, or None to leave them as they are.

        A list of ``self.bid(price, coins)`` and ``self.ask(price, coins)``, any number a side up to 20. A quote
        already resting at a price in the list keeps its place in the queue; every other quote is cancelled, and a
        quote is sent for each new price. ``[]`` takes every quote off.
        """
        return None

    def bid(self, price, coins) -> Quote:
        """A quote that buys ``coins`` at ``price``, to put in the list ``on_book`` returns. Its price is rounded down onto the book's step."""
        return Quote(1, float(price), float(coins))

    def ask(self, price, coins) -> Quote:
        """A quote that sells ``coins`` at ``price``. Its price is rounded up onto the book's step."""
        return Quote(-1, float(price), float(coins))

    @property
    def held(self) -> float:
        """Coins held now: above zero long, below zero short. It starts at 0."""
        return self._book._held if self._book is not None else 0.0

    @property
    def cash(self) -> float:
        """USD from every fill so far, after fees: it starts at 0, a buy takes from it and a sale adds to it."""
        return self._book._cash if self._book is not None else 0.0

    @property
    def pnl(self) -> float:
        """The profit so far in USD, what is held valued at the mid: ``self.cash + self.held * book.mid``. While the book's two sides stand more than 2%
        apart the mid is no price, and the last one counts: the last mid before that, or a public trade since."""
        return self._book._pnl if self._book is not None else 0.0

    @property
    def fills(self) -> int:
        """How many fills the bot's quotes have had."""
        return self._book._fills if self._book is not None else 0

    @property
    def quotes(self) -> list:
        """The bot's quotes working now, bids first: a list of ``Quote`` the venue may still fill."""
        return self._book._quotes if self._book is not None else []


class Indicator(_WithParams):
    """An indicator of your own: write ``compute(self, price)`` and return a series (or several)."""

    #: Draw it in its own pane under the price.
    pane = False
    #: Levels drawn across the pane, for example (30, 70).
    lines = None

    def compute(self, price: Series):
        """Write this: return a series, or several as a dict of name and series. ``price`` is the close."""
        raise NotImplementedError("write compute(self, price)")

    def mark(self, out):
        """Return a series that is 1 on the bars to mark with an arrow. ``out`` is what ``compute`` returned, the first of several."""
        return None


# ---- every indicator of the app, by its name
INDICATORS = _core.indicators()


def _kw(label: str) -> str:
    """A value's keyword: its label on the settings sheet in lower case, words joined by ``_`` ("Signal line" is ``signal_line``)."""
    return _re.sub(r"[^a-z0-9]+", "_", label.lower()).strip("_")


def _show(v) -> str:
    """A default as it is typed: 20, 0.5, "simple"."""
    if isinstance(v, str):
        return '"' + v + '"'
    return str(int(v)) if float(v) == int(v) else repr(float(v))


def _make(x: dict):
    py, names, defaults = x["py"], [_kw(p["label"]) for p in x["params"]], [p["default"] for p in x["params"]]

    def f(*args, **values):
        if values:
            # values by keyword are put in their places: `bollinger(width=2.5)` is `bollinger(20, 2.5)`
            lead = 1 if args and isinstance(args[0], (Series, Lines)) else 0
            given = list(args[lead:])
            if len(given) > len(names):
                raise TypeError(f"{py}() takes {len(names)} values: {', '.join(names)}")
            got = dict(zip(names, given))
            for k, v in values.items():
                if k not in names:
                    raise TypeError(f"{py}() has no value called {k}. It takes: {', '.join(names) or 'nothing'}")
                if k in got:
                    raise TypeError(f"{py}() got {k} twice")
                got[k] = v
            last = max(names.index(k) for k in got)
            args = (*args[:lead], *(got.get(n, d) for n, d in zip(names[: last + 1], defaults)))
        return _s().ind(py, *args)

    sig = ", ".join(f"{n}={_show(d)}" for n, d in zip(names, defaults))
    lines = [f'{x["name"]}. {x["about"]}', "", f"{py}({sig})"]
    for n, p in zip(names, x["params"]):
        lines.append(f"    {n}: " + (" or ".join(f'"{c}"' for c in p["choices"]) if "choices" in p else f'{_show(p["min"])} to {_show(p["max"])}'))
    lines += ["", f"Pass a series first to compute it on that instead of the price: {py}(series" + (", …)" if names else ")") + "."]
    if x["lookahead"]:
        lines.append("A bot can not use it: it reads bars that have not closed yet or redraws old ones.")
    elif not x["figure"]:
        lines.append("It is a drawing for the chart: in a bot it has neither a figure nor a direction.")
    f.__name__ = f.__qualname__ = py
    f.__doc__ = "\n".join(lines)
    f.__signature__ = _inspect.Signature([_inspect.Parameter(n, _inspect.Parameter.POSITIONAL_OR_KEYWORD, default=(d if isinstance(d, str) else (int(d) if float(d) == int(d) else float(d)))) for n, d in zip(names, defaults)])
    return f


for _x in INDICATORS:
    globals()[_x["py"]] = _make(_x)
del _x


def price(column: str = "close") -> Series:
    """A column of the market: open, high, low, close, volume."""
    return _s().column(column)


def cross_up(a, b) -> bool:
    """True on the bar `a` goes from at or under `b` to over it. `b` is a series or a plain number: ``cross_up(rsi(14), 30)``.

    Both are read at the last closed bar and at the one before: ``a[-1] > b[-1] and a[-2] <= b[-2]``. When `b` is a
    level that jumps (a pivot on the first bar of a day), the jump itself can be the cross.
    """
    return a[-1] > _at(b, -1) and a[-2] <= _at(b, -2)


def cross_down(a, b) -> bool:
    """True on the bar `a` goes from at or over `b` to under it. `b` is a series or a plain number."""
    return a[-1] < _at(b, -1) and a[-2] >= _at(b, -2)


def _at(x, k):
    return x[k] if hasattr(x, "__getitem__") else x


# ---- rules: what an indicator says on the last closed bar
class Vote(int):
    """1 up, -1 down, 0 nothing. A filter (`at_least`, `at_most`, `busy`) is 2 when it lets trades through."""

    gate = False

    def __new__(cls, v, gate=False):
        o = int.__new__(cls, v)
        o.gate = gate
        return o


def direction(x) -> Vote:
    """The indicator's own direction: 1 up, -1 down, 0 neither.

    A line drawn on the price (an average, a band) points up while the close is above it, so price above an average
    is ``direction(ema(100))``. One in its own pane points up while it is above its middle (RSI above 50). Some have
    a rule of their own (MACD: its line above its signal line). The reference says which, for each indicator.
    The answer is a number, so ``direction(x) == 1`` works in ``on_bar`` too.
    """
    return Vote(_s().rule("side", x))


def above(x, level=None) -> Vote:
    """Up while it is above the level, down while it is below the mirrored level.

    The mirrored level is as far on the other side of the indicator's middle: ``above(rsi(14), 60)`` is down under
    40. Only an indicator with a middle has a down side: those the reference calls up "while it is above" a number, and
    ``macd``, ``ppo``, ``rvi``, ``funding`` and ``funding_yearly``. All others, averages and ``adx`` too, say up or nothing. For one
    average above another write ``direction(cross(50, 200))``. Without a level the indicator's usual one is used (50 for
    RSI; the reference names it, and where it names none it is 0). The level is a number, or a series read at the last
    closed bar; a plain series such as ``price("close")`` needs one. Of a band, a cloud, Supertrend or another
    indicator with an area, give one line: ``above(bollinger(20, 2).mid, 100)``. Given whole they answer 0.
    """
    return Vote(_s().rule("over", x, level))


def below(x, level=None) -> Vote:
    """Up while it is below the level (buy the fall), down while it is above the mirrored level.

    The level and its mirror as for ``above``: ``below(rsi(14), 30)`` is up under 30 and down over 70.
    """
    return Vote(_s().rule("dip", x, level))


def at_least(x, level=None) -> Vote:
    """A filter: lets both sides through while it is above the level (equal to it does not pass). Without a level the indicator's usual one is used (25 for ADX). Of a band give one line, as in ``above``."""
    return Vote(_s().rule("gate", x, level), gate=True)


def at_most(x, level=None) -> Vote:
    """A filter: lets both sides through while it is below the level. Without a level the indicator's usual one is used."""
    return Vote(_s().rule("cap", x, level), gate=True)


def busy(times: float = 1.5, bars: int = 20) -> Vote:
    """A filter: volume is more than `times` its average over `bars` bars (2 to 200)."""
    return Vote(_s().rule("busy", None, times, bars), gate=True)


def _join(votes, need_all: bool) -> int:
    up = down = sides = 0
    for v in votes:
        if getattr(v, "gate", False) or v == 2:
            if not v:
                return 0
            continue
        sides += 1
        if v > 0:
            up += 1
        elif v < 0:
            down += 1
    if not sides:
        return 0
    need = sides if need_all else sides // 2 + 1
    return 1 if up >= need and up > down else -1 if down >= need and down > up else 0


def agree(*votes) -> int:
    """1 or -1 when every rule says that side and every filter passes, else 0. A rule that says 0 makes it 0."""
    return _join(votes, True)


def most(*votes) -> int:
    """1 or -1 when more than half of the rules say that side and every filter passes, else 0. A rule that says 0 counts among them, a filter does not."""
    return _join(votes, False)


from ._run import describe, draw, load, optimise, test  # noqa: E402
from ._api import api, docs  # noqa: E402

__all__ = ["Bot", "Param", "Indicator", "Maker", "Series", "Lines", "Bar", "Book", "Quote", "Session", "Cash", "Vote", "price", "cross_up", "cross_down",
           "direction", "above", "below", "at_least", "at_most", "busy", "agree", "most", "test", "optimise", "describe", "draw", "load",
           "api", "docs", "INDICATORS"] + [x["py"] for x in INDICATORS]
