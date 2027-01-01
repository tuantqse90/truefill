"""Loading a bot file, running it, and saying what went wrong in words the Code screen can show."""

from __future__ import annotations

import ast
import base64
import collections
import copy
import difflib
import importlib.machinery
import importlib.util
import inspect
import json
import os
import sys
import traceback
import types

from . import _core
from ._core import Series, Session


_place: int | None = None  # where the first of the person's folders went


def importable(folder: str) -> None:
    """Let a bot import the files beside it. The folder goes behind Python's own modules: in front of them, a bot saved
    as `token.py` or `types.py` took the place of Python's and every bot in the folder stopped. It goes in front of the
    folders added before it: a copy of a bot reads the helper files copied with it, not the ones in the bots folder."""
    global _place
    if folder in sys.path:
        return
    if _place is None:
        _place = next((i for i, p in enumerate(sys.path) if p.rstrip("/\\").endswith(("site-packages", "dist-packages"))), len(sys.path))
    sys.path.insert(_place, folder)


def _tree(path: str):
    try:
        with open(path, encoding="utf-8") as f:
            return ast.parse(f.read())
    except (OSError, SyntaxError, ValueError):
        return None


def _imported(tree) -> list[str]:
    """The modules a file asks for by name, at the top of it or inside a function."""
    out = []
    for n in ast.walk(tree):
        if isinstance(n, ast.Import):
            out += [a.name.split(".")[0] for a in n.names]
        elif isinstance(n, ast.ImportFrom) and n.level == 0 and n.module:
            out.append(n.module.split(".")[0])
    return out


def _is_bot(tree) -> bool:
    """Whether a file is a bot, a maker bot or an indicator, not a helper for one."""
    base = lambda b: getattr(b, "id", getattr(b, "attr", ""))
    return any(isinstance(n, ast.ClassDef) and any(base(b) in ("Bot", "Maker", "Indicator") for b in n.bases) for n in tree.body)


def _helpers(path: str, seen: set | None = None) -> None:
    """A helper file may have the name of one of Python's modules: `import signal` with a `signal.py` beside the bot means
    the person's. It is read in place of Python's for this run only (a process runs one bot), and only where the bot or
    one of its helpers asks for it. Where Python needs its own already (`token`, `json`, `math`), Python's stays, and where
    the file beside is a bot itself, Python's is what was meant."""
    seen = set() if seen is None else seen
    tree, folder = _tree(path), os.path.dirname(path)
    for name in _imported(tree) if tree else []:
        file = os.path.join(folder, name + ".py")
        if name in seen or not os.path.isfile(file):
            continue
        seen.add(name)
        _helpers(file, seen)
        theirs = _tree(file)
        if name not in sys.stdlib_module_names or name in sys.modules or name in sys.builtin_module_names or (theirs and _is_bot(theirs)):
            continue
        spec = importlib.util.spec_from_file_location(name, file)
        mod = sys.modules[name] = importlib.util.module_from_spec(spec)
        try:
            spec.loader.exec_module(mod)
        except BaseException:
            sys.modules.pop(name, None)
            raise


_read: dict[str, tuple] = {}


def _changed(path: str) -> None:
    """A helper file that was saved again after this process read it is read again, and the bot's other helpers with it: Python keeps
    a module for the life of the process, so in a notebook the second test ran the old helper."""
    files, todo = {}, [path]
    while todo:
        tree = _tree(todo.pop())
        for name in _imported(tree) if tree else []:
            file = os.path.join(os.path.dirname(path), name + ".py")
            if name not in files and os.path.isfile(file):
                files[name] = file
                todo.append(file)
    now = {f: (os.stat(f).st_mtime_ns, os.stat(f).st_size) for f in files.values()}
    if any(_read.get(f, v) != v for f, v in now.items()):
        for name, file in files.items():
            if getattr(sys.modules.get(name), "__file__", None) == file:
                del sys.modules[name]
    _read.update(now)


class _Fresh(importlib.machinery.SourceFileLoader):
    """Reads a bot from its own lines, never from Python's compiled copy. Python takes that copy for the file as long as the size and
    the second of the save are the same, so a bot saved twice in one second ran its old lines."""

    def get_code(self, fullname):
        path = self.get_filename(fullname)
        self.code = self.source_to_code(self.get_data(path), path)
        return self.code


def load(path: str):
    """Run a bot file and return its module."""
    path = os.path.abspath(path)
    name = "truefill_user_" + os.path.splitext(os.path.basename(path))[0]
    spec = importlib.util.spec_from_file_location(name, path, loader=_Fresh(name, path))
    if spec is None or spec.loader is None:
        raise FileNotFoundError(path)
    mod = importlib.util.module_from_spec(spec)
    sys.modules[name] = mod
    importable(os.path.dirname(path))
    _changed(path)
    # no compiled copy of a helper file beside the bot either, for the same reason
    kept, sys.dont_write_bytecode = sys.dont_write_bytecode, True
    try:
        _helpers(path)
        spec.loader.exec_module(mod)
    finally:
        sys.dont_write_bytecode = kept
    return mod


def _again(mod):
    """A loaded bot file run once more, from the lines that were read: what one run left in a list of the file or of a class is
    not there for the next."""
    new = types.ModuleType(mod.__name__, mod.__doc__)
    new.__file__, new.__spec__, new.__loader__, new.__package__ = mod.__file__, mod.__spec__, mod.__loader__, mod.__package__
    sys.modules[mod.__name__] = new
    exec(mod.__loader__.code, new.__dict__)
    return new


def _made(cls, params: dict):
    """A bot of the class, with lists, dicts and sets of its own. `seen = []` as a line of the class is one list for every bot
    made from it, so what one test put there was still there in the next. A bot file is run again for every test: a list in it is new
    already, and a copy would part `Mine.seen` from `self.seen`."""
    from . import Bot

    bot, done = cls.__new__(cls), set()
    for c in cls.__mro__[: cls.__mro__.index(Bot)]:
        for k, v in vars(c).items():
            if k not in done and not c.__module__.startswith("truefill_user_") and isinstance(v, (list, dict, set, bytearray, collections.deque)) and not k.startswith("__"):
                bot.__dict__[k] = copy.deepcopy(v)
            done.add(k)
    bot.__init__(**params)
    return bot


def _classes(mod, base):
    return [c for c in vars(mod).values() if inspect.isclass(c) and issubclass(c, base) and c is not base and c.__module__ == mod.__name__]


def _bots(mod) -> list:
    """The bots of a file. A class that only helps the ones below it (`class Mine(Base)`) is not one."""
    from . import Bot

    cs = _classes(mod, Bot)
    return [c for c in cs if _writes(c, "on_bar") or _writes(c, "signal") or not any(issubclass(x, c) for x in cs if x is not c)]


def _places(path: str) -> dict:
    """Where each `Param(...)` number sits in the source, so the editor can make it draggable."""
    out: dict = {}
    try:
        tree = ast.parse(open(path, encoding="utf-8").read())
    except (OSError, SyntaxError):
        return out
    for cls in [n for n in ast.walk(tree) if isinstance(n, ast.ClassDef)]:
        for st in cls.body:
            if isinstance(st, ast.Assign) and len(st.targets) == 1 and isinstance(st.targets[0], ast.Name) and isinstance(st.value, ast.Call) \
                    and getattr(st.value.func, "id", getattr(st.value.func, "attr", "")) == "Param" and st.value.args:
                a = st.value.args[0]
                out[(cls.name, st.targets[0].id)] = {"line": a.lineno, "col": a.col_offset, "end": a.end_col_offset}
    return out


def describe(path: str) -> dict:
    """The bots, maker bots and indicators a file defines, with their parameters."""
    from . import INDICATORS, Bot, Indicator, Maker

    mod = load(path)
    places = _places(path)

    def one(c, kind):
        ps = c.params()
        for p in ps:
            p.update(places.get((c.__name__, p["name"]), {}))
        d = {"name": c.__name__, "kind": kind, "params": ps, "line": inspect.getsourcelines(c)[1], "doc": (c.__doc__ or "").strip()}
        if kind == "bot":
            # `figures`: the calls in it that read figures of another venue
            d.update(market=c.market, timeframe=c.timeframe, rules=c.signal is not Bot.signal, figures=[x["py"] for x in INDICATORS if x.get("source") and _reads(c, x["py"])])
        if kind == "maker":
            d.update(market=c.market, refresh_ms=c.refresh_ms, look_on_fill=bool(c.look_on_fill), look_on_touch=bool(c.look_on_touch))
        return d

    return {"bots": [one(c, "bot") for c in _bots(mod)], "indicators": [one(c, "indicator") for c in _classes(mod, Indicator)],
            "makers": [one(c, "maker") for c in _classes(mod, Maker)]}


def _pick(mod, base, name):
    from . import Bot, Maker
    cs = _classes(mod, base)
    if not cs:
        makers = _classes(mod, Maker) if base is Bot else []
        if makers:
            raise LookupError(f"{makers[0].__name__} is a maker bot: it quotes on an order book, and Market making tests it")
        plain = [c.__name__ for c in vars(mod).values() if inspect.isclass(c) and c.__module__ == mod.__name__ and any(n in vars(c) for n in ("on_bar", "signal"))]
        if base is Bot and plain:
            raise LookupError(f"{plain[0]} does not extend Bot. Write class {plain[0]}(Bot):")
        raise LookupError(f"this file has no {base.__name__} class")
    if name:
        for c in cs:
            if c.__name__ == name:
                return c
        raise LookupError(f"this file has no class called {name}")
    return (_bots(mod) if base is Bot else cs)[0]


def _writes(cls, name: str) -> bool:
    """Whether a bot has its own `on_bar`, `signal`, …, not the library's."""
    from . import Bot

    return getattr(cls, name) is not getattr(Bot, name)


def _reads(cls, name: str) -> bool:
    """Whether a method of the bot asks for `self.name`, also from a function inside it."""
    from . import Bot

    def names(code):
        return name in code.co_names or name in code.co_consts or any(names(c) for c in code.co_consts if inspect.iscode(c))

    return any(names(getattr(f, "__func__", getattr(f, "fget", f)).__code__) for c in cls.__mro__[: cls.__mro__.index(Bot)] for f in vars(c).values()
               if inspect.isfunction(getattr(f, "__func__", getattr(f, "fget", f))))


def _unrun(bot) -> tuple[str, object] | None:
    """Why Python would not run the lines of `on_bar` or `signal`, and which of the two: a `yield` or an `async` in it makes a call
    that does nothing, and one name too few or too many ends in an error that names no line."""
    cls = type(bot)
    for n, args, right in (("on_bar", (None,), "def on_bar(self, bar):"), ("signal", (), "def signal(self):")):
        if n in vars(bot) or not _writes(cls, n):
            continue
        f, call = getattr(cls, n), getattr(bot, n)
        if not callable(call):
            continue
        if inspect.iscoroutinefunction(f) or inspect.isasyncgenfunction(f):
            return f"{n} is async, so its lines would never run. Write {right}", f
        if inspect.isgeneratorfunction(f):
            return f"{n} has a yield in it, so its lines would never run. Take the yield out.", f
        try:
            inspect.signature(call).bind(*args)
        except TypeError:
            return f"{n} is written {right}", f
        except ValueError:
            pass
    return None


def _idle(bot, others: list[str]) -> str | None:
    """Why a bot would run to the end and never trade: it has neither `on_bar` nor `signal`. One letter is enough
    (`on_bars`), and the result was a clean +$0.00."""
    from . import Bot

    cls = type(bot)
    if any(n in vars(bot) or _writes(cls, n) for n in ("on_bar", "signal")):
        return None
    mine: dict = {}
    for c in cls.__mro__[: cls.__mro__.index(Bot)]:
        for n, f in vars(c).items():
            if inspect.isfunction(f) and not n.startswith("_"):
                mine.setdefault(n.lower(), n)
    said = f"{cls.__name__} has no on_bar and no signal, so it would never trade."
    for want in ("on_bar", "signal"):
        near = difflib.get_close_matches(want, mine, 1, 0.7)
        if near:
            return f"{said} It has {mine[near[0]]}: did you mean {want}?"
    theirs = next((n for k, n in mine.items() if k in ("next", "on_data", "on_candle", "on_tick", "handle_data")), None)
    if theirs:
        return f"{said} It has {theirs}: here it is called on_bar."
    return said + (f" This file also has {' and '.join(others)}." if others else " Write on_bar(self, bar): it is called once for every bar.")


def _count(n: int, one: str) -> str:
    return f"{n:,} {one if n == 1 else one + 's'}"


#: What a class may say in a line of its own.
_LINES = ("stop", "take", "market", "timeframe", "exit_when_rules_stop")


def _day(ms: float) -> str:
    from datetime import datetime, timezone

    return datetime.fromtimestamp(ms / 1000, timezone.utc).strftime("%Y-%m-%d")


def _note(rep: dict, bars: int, bot) -> str | None:
    """What a report has to say beside its figures: why there is no trade in it, orders that did nothing and may have been meant to
    add to the position (`Orders` in the engine), a line of the class that was never read, an account that was lost. The command
    and the app show these sentences as they are."""
    from . import Bot

    cls, o, i0, run = type(bot), rep["orders"], rep["i0"], rep["i1"] - rep["i0"]
    if rep["n"] == 0:
        if run <= 0:
            return f"No bar was tested: the test starts at bar {i0:,}, and there are {_count(bars, 'bar')}."
        few = f" The first {i0:,} of {_count(bars, 'bar')} only warm its indicators up." if run < i0 else ""
        if not o["asked"] and not _writes(cls, "on_bar") and bot.__dict__.get("_sig"):
            return f"signal said {bot.__dict__['_sig']} on every bar. A bot made of rules enters on the bar its signal turns to a side, and this one never turned."
        if not o["asked"] and _writes(cls, "on_bar") and not _reads(cls, "buy") and not _reads(cls, "sell"):
            return f"{rep['bot']} has no self.buy() or self.sell(), so it asked for no order. Answering 1, -1 or 0 is for signal, not on_bar."
        if not o["asked"]:
            return f"{rep['bot']} asked for no order in the {_count(run, 'bar')} it was shown.{few} A print() in {'on_bar' if _writes(cls, 'on_bar') else 'signal'} shows what it saw."
        return f"{rep['bot']} asked for {_count(o['asked'], 'order')} and none was filled: a balance of ${rep['cap']:,.2f} can not pay the fees."
    said = []
    for c in cls.__mro__[: cls.__mro__.index(Bot)]:
        for k, v in vars(c).items():
            near = [] if k.startswith("_") or callable(v) or hasattr(v, "__get__") or hasattr(Bot, k) else difflib.get_close_matches(k, _LINES, 1, 0.85)
            if near and not _reads(cls, k):
                said.append(f"The line {k} was never read: did you mean {near[0]}?")
    if o["room"]:
        said.append(f"{o['held']:,} of {_count(o['asked'], 'order')} did nothing: the bot already held that side. Truefill holds one position and never adds to it, "
                    "so a grid or buying more on the way down can not be tested here.")
    if _writes(cls, "on_bar"):
        dead = [k for k in ("stop", "take") if getattr(cls, k) is not None and not _reads(cls, k) and not any(t[k] is not None for t in rep["trades"])]
        if dead:
            said.append(f"The {' and '.join(dead)} on the class {'was' if len(dead) == 1 else 'were'} never used: in on_bar {'it goes' if len(dead) == 1 else 'they go'} with the order, "
                        f"self.buy({', '.join(f'{k}=self.{k}' for k in dead)}).")
        if _writes(cls, "signal") and not _reads(cls, "signal"):
            said.append("signal was never asked: this bot has an on_bar, and that decides.")
    lost = rep["trades"][-1]
    if lost["why"] == "Liquidated":
        said.append(f"The account was gone on {_day(lost['t_out'])}: a loss reached the whole balance." + (f" {_count(o['unpaid'], 'order')} did nothing after that." if o["unpaid"] else ""))
    elif o["unpaid"]:
        said.append(f"{o['unpaid']:,} of {_count(o['asked'], 'order')} did nothing: what was left of the balance could not pay the fees.")
    return " ".join(said) or None


def _session(data) -> Session:
    return data if isinstance(data, Session) else Session.load(str(data))


def _late(s: Session, rep: dict) -> str | None:
    """Which figures of other venues do not reach over the whole test: outside their days an indicator says nothing, so a bot
    that waits for it does nothing there. The last day does not count: they come a little later than the bars."""
    if not s.figures_seen:
        return None
    t = s.column("time").tolist()
    t0, t1 = t[rep["i0"] - 1], t[rep["i1"] - 1]
    spans: dict[tuple, list] = {}
    for name, a, b in s.figures_seen:
        ends = (["before " + _day(a)] if a > t0 else []) + (["after " + _day(b)] if b < t1 - 86_400_000 else [])
        if ends:
            spans.setdefault(tuple(ends), []).append(f"{name}()")
    return " ".join(f"{' and '.join([', '.join(names[:-1]), names[-1]] if names[1:] else names)} had no figures {' or '.join(ends)}." for ends, names in spans.items()) or None


def _unseen(s: Session, i0: int, i1: int | None, days: float) -> tuple[int, int, float]:
    """The first bar of the unseen days, the bar after their last, and how many days that is, by the app's rule (`Setup::on` in
    `crates/host/src/cmd/test.rs`): the days in bars, never more than half the range, none on a range under 40 bars."""
    end, a_day = s.bars if i1 is None else min(i1, s.bars), 1440 / (s.bar_minutes or 60)
    bars = 0 if end - i0 < 40 else int(min(days * a_day + 0.5, (end - i0) // 2))
    return end - bars, end, bars / a_day


def _figures(rep: dict | None) -> dict | None:
    """What is told of the unseen days: the figures of their run, or None where there was none."""
    return rep and {k: rep[k] for k in ("net", "n", "dd", "win", "pf", "sharpe")}


def _why(e: BaseException, bot) -> str:
    """Why a bot stopped, in the words the app has for it: "ValueError: no such day". Its first 300 characters: a search keeps one for each row."""
    x = explain(e, None if inspect.isclass(bot) else str(bot))
    said = f"{x['type']}: {x['message']}" if x["message"] else x["type"]
    return said if len(said) <= 300 else said[:299].rstrip() + "…"


def test(bot, data, params: dict | None = None, i0: int = 300, i1: int | None = None, cap: float = 10_000.0, fee: float = 0.00028, name: str | None = None, on_progress=None,
         lev: float = 1.0, funding: bool = True, hands: list | None = None, live: bool = False, unseen_days: float = 0) -> dict:
    """Run a bot (a class, or the path of its file) on a dataset and return the report.

    `data` is a `Session` or the path of a dataset file. The report has net, trades, equity, worst drop, Sharpe, fees.
    `fee` is the taker fee of one side as a share of the order. Without it that is 0.00028, on every market: the app takes the fee
    of the market's venue from Settings instead. The report names the one it used (`fee`).
    Every bar from `i0` to the end (or to `i1`) is in it. The app keeps the last 100 days unseen while you tune a bot; this
    function leaves none out by itself. With `unseen_days=100` the report is that of the days before, as if the range ended
    there. `unseen` then has the figures of the last days run alone (net, n, dd, win, pf, sharpe), or None when there are too few
    bars, and `unseen_days` how many days they are: at most half the range, and 0 on a range under 40 bars. A bot that stops
    only there keeps its report: `unseen` is None and `unseen_stopped` says why (None when it did not stop).
    `lev` multiplies every order the bot places; `funding=False` leaves the venue's funding out. Candles given as columns carry
    no funding, so none is paid on them.
    `hands` is what a person did to a paper bot by hand: `(open time of a bar, "pause" | "resume" | "close")`. `live` is a paper
    bot: an indicator whose figures come later than the bar is refused.
    `orders` counts what became of every order, `note` is the sentence that goes with the figures or None, `others` are the
    file's other bots.
    """
    import truefill as tf

    if unseen_days > 0:
        s = _session(data)
        split, end, kept = _unseen(s, i0, i1, unseen_days)
        part = lambda a, b, told: test(bot, s, params, a, b, cap, fee, name, told, lev, funding, hands, live)
        rep = part(i0, split, on_progress)
        # one bar alone is not run, as in the app; the progress of the second run counts on from the first
        late, why, mine = None, None, []

        def told(done, *x):
            try:
                on_progress(split - i0 + done, *x)
            except BaseException as e:
                mine.append(e)
                raise
        if end > split + 1:
            try:
                late = part(split, end, on_progress and told)
            except (Exception, SystemExit) as e:
                if mine:  # not the bot: whoever listens to the progress wants to stop
                    raise
                why = _why(e, bot)
        return {**rep, "unseen": _figures(late), "unseen_stopped": why, "unseen_days": kept}
    cls = bot if inspect.isclass(bot) else _pick(load(str(bot)), tf.Bot, name)
    others = [c.__name__ for c in _bots(sys.modules[cls.__module__]) if c is not cls] if cls.__module__.startswith("truefill_user_") else []
    s = _session(data)
    s.configure(cap, fee, lev, funding)
    s.live = live
    before = tf._use(s)
    # the bot sees no later bar in its `__init__` either
    s.guard(max(i0 - 1, 0))
    try:
        b = _made(cls, params or {})
        idle, unrun = _idle(b, others), _unrun(b)
        if idle:
            raise _at(LookupError(idle), cls)
        if unrun:
            raise _at(TypeError(unrun[0]), unrun[1])
        every = max(1, ((i1 if i1 is not None else s.bars) - i0) // 50) if on_progress else 0
        rep = json.loads(s.run(b, i0, i1, on_progress, every, [(int(t), str(w)) for t, w in hands] if hands else None))
        rep["params"] = b.values()
        rep["log"] = b.__dict__.get("_log", [])
        rep["bot"] = cls.__name__
        rep["others"] = others
        rep["fee"] = fee
        rep["note"] = " ".join(w for w in (_note(rep, s.bars, b), _late(s, rep)) if w) or None
        return rep
    finally:
        s.guard()
        tf._use(before)


def optimise(bot, data, grid: dict, i0: int = 300, i1: int | None = None, cap: float = 10_000.0, fee: float = 0.00028, name: str | None = None, fixed: dict | None = None, on_progress=None,
             lev: float = 1.0, funding: bool = True, unseen_days: float = 0) -> list[dict]:
    """Run every combination of `grid` (`{"fast": [5, 10, …], "slow": […]}`): one row of figures per combination.

    The figures are of every bar from `i0` to the end (or to `i1`), the last days with them: the app searches without its last
    100 days, this function leaves none out by itself. With `unseen_days=100` the figures of a row are those of the days before,
    to choose by, and its `unseen` has those of the last days run alone, as in `test()`. Where a combination stops only in those
    days its `unseen` is None and `unseen_stopped` says why (None when it did not stop). `fee` is 0.00028 on every market
    unless given, as in `test()`.
    """
    if unseen_days > 0:
        s, grid = _session(data), {k: list(v) for k, v in grid.items()}
        split, end, _ = _unseen(s, i0, i1, unseen_days)
        # the whole grid on the one part, then on the other, as the app does: the bot's file is read again in between
        part = lambda a, b, base, soft: _grid(bot, s, grid, a, b, cap, fee, name, fixed, on_progress and (lambda pc: on_progress(base + pc // 2)), lev, funding, soft)
        rows = part(i0, split, 0, False)
        late = part(split, end, 50, True) if end > split + 1 else [None] * len(rows)
        return [{**r, "unseen": None if u and "stopped" in u else _figures(u), "unseen_stopped": u and u.get("stopped")} for r, u in zip(rows, late)]
    return _grid(bot, data, grid, i0, i1, cap, fee, name, fixed, on_progress, lev, funding)


def _grid(bot, data, grid: dict, i0: int, i1: int | None, cap: float, fee: float, name: str | None, fixed: dict | None, on_progress, lev: float, funding: bool, soft: bool = False) -> list[dict]:
    """Every combination on one stretch of the bars. `soft` is the run on the unseen days: a combination that stops there is a
    row with `stopped`, the reason, and the others go on. Before them a bot that stops is an error, as in a test."""
    import itertools
    import truefill as tf

    mod = None if inspect.isclass(bot) else load(str(bot))
    cls = bot if mod is None else _pick(mod, tf.Bot, name)
    s = _session(data)
    keys = list(grid)
    rows = []
    combos = list(itertools.product(*(grid[k] for k in keys)))
    for k, combo in enumerate(combos):
        if on_progress and k % max(1, len(combos) // 100) == 0:
            on_progress(k * 100 // len(combos))
        p = dict(fixed or {}, **dict(zip(keys, combo)))
        try:
            # a test reads its file anew, and so does each combination
            if k and mod is not None:
                cls = _pick(_again(mod), tf.Bot, name)
            r = test(cls, s, p, i0, i1, cap, fee, lev=lev, funding=funding)
        except (Exception, SystemExit) as e:
            if not soft:
                raise
            rows.append({"params": p, "stopped": _why(e, bot)})
            continue
        rows.append({"params": p, "net": r["net"], "n": r["n"], "dd": r["dd"], "sharpe": r["sharpe"], "win": r["win"], "pf": r["pf"]})
    return rows


def draw(path: str, data, params: dict | None = None, name: str | None = None) -> dict:
    """Compute an indicator of the user's own on a dataset: its lines, marks and how to draw it."""
    import truefill as tf

    cls = _pick(load(path), tf.Indicator, name)
    s = _session(data)
    before = tf._use(s)
    try:
        s.seek(s.bars)
        ind = cls(**(params or {}))
        out = ind.compute(s.column("close"))
        first = out
        if isinstance(out, dict):
            lines = [{"name": str(k), "y": _values(v)} for k, v in out.items()]
            first = next(iter(out.values()), None)
        elif isinstance(out, (tuple, list)):
            lines = [{"name": f"line{j}", "y": _values(v)} for j, v in enumerate(out)]
            first = out[0] if out else None
        else:
            lines = [{"name": cls.__name__, "y": _values(out)}]
        marks = ind.mark(first) if first is not None else None
        m = [i for i, v in enumerate(_values(marks)) if v] if marks is not None else []
        return {"name": cls.__name__, "pane": bool(cls.pane), "levels": list(cls.lines) if cls.lines else [], "lines": lines, "marks": m, "params": ind.values()}
    finally:
        tf._use(before)


# ---- a maker bot: the app's quoter in this process, asking the bot (the app sends the book's events a page at a time)
_quoting = None


class Raw(str):
    """An answer that is JSON already: the worker puts it on the wire as it is."""


def maker_open(path: str, cfg: dict, name: str | None = None, params: dict | None = None, kept: dict | None = None) -> dict:
    """Load a maker bot and start quoting with it. `cfg` is the app's setup (`QuoteCfg`), `kept` an answer to go on from."""
    import truefill as tf

    global _quoting
    _quoting = None
    cls = _pick(load(path), tf.Maker, name)
    bot = cls(**(params or {}))
    _quoting = (_core.Quoting(json.dumps(cfg), None if kept is None else json.dumps(kept), bot), bot, path)
    return {"name": cls.__name__, "doc": (cls.__doc__ or "").strip(), "refresh_ms": cls.refresh_ms, "look_on_fill": bool(cls.look_on_fill),
            "look_on_touch": bool(cls.look_on_touch), "params": bot.values()}


def _open():
    if _quoting is None:
        raise RuntimeError("no maker bot is open in this process")
    return _quoting


def maker_push(tape: str = "", broken: bool = False) -> dict:
    """Events (the recording's bytes, base64) into the quoter; the bot is asked as they go. A glance at where it is."""
    q, _, _ = _open()
    if broken:
        q.broken()
    if tape:
        q.push(base64.b64decode(tape))
    t, fills, inv, pnl = q.glance()
    return {"t": t, "fills": fills, "inv": inv, "pnl": pnl}


def maker_answer(finish: bool = False) -> Raw:
    """The answer as it stands (after the end of the stream when `finish`)."""
    q, _, _ = _open()
    if finish:
        q.finish()
    return Raw(q.answer())


def maker_file() -> str | None:
    """The file of the maker bot open in this process."""
    return _quoting[2] if _quoting else None


def _values(v):
    if isinstance(v, Series):
        return [None if x != x else x for x in v._all()]
    if hasattr(v, "value"):
        return _values(v.value)
    raise TypeError("compute() returns a series, or several: the result of an indicator or of maths on one")


def _at(e: BaseException, what) -> BaseException:
    """An error the library raises about a line of the person's: it says which (`what`: their class or method)."""
    try:
        e.at = (inspect.getsourcelines(what)[1], getattr(what, "__name__", None) if inspect.isfunction(what) else None)
    except (OSError, TypeError):
        pass
    return e


#: Orders other testers have and this one does not, by the word a person tries.
_NOT_HERE = {"limit": "There are no limit orders: an order fills at the next open.", "price": "There are no limit orders: an order fills at the next open.",
             "trail": "There is no trailing stop: keep the best price on self and call self.close() in on_bar.", "tp": "It is called take.", "sl": "It is called stop.",
             "take_profit": "It is called take.", "stop_loss": "It is called stop."}


def _said(e: BaseException) -> str:
    """The words of an error, with what to do where Python's own do not say."""
    m = str(e)
    word = m.split("unexpected keyword argument '", 1)[1].split("'")[0] if isinstance(e, TypeError) and "unexpected keyword argument '" in m and any(f"Bot.{f}()" in m for f in ("buy", "sell")) else None
    more = next((v for k, v in _NOT_HERE.items() if word and (word == k or word.startswith("trail") and k == "trail" or word.startswith("limit") and k == "limit")), None)
    return f"{m}. {more}" if more else m


def _beside(e: BaseException, path: str | None) -> str | None:
    """The person's file that Python passed over: the module it asked has the name of a file in the same folder."""
    name = getattr(getattr(e, "obj", None), "__name__", None) if isinstance(e, AttributeError) else e.name if isinstance(e, ImportError) else None
    if not path or not name or name not in sys.stdlib_module_names:
        return None
    file = os.path.join(os.path.dirname(os.path.abspath(path)), name + ".py")
    used = getattr(sys.modules.get(name), "__file__", None)
    theirs = None if used and os.path.abspath(used) == file else _tree(file)
    return name + ".py" if theirs and not _is_bot(theirs) else None  # a bot of that name is not what was meant


def explain(e: BaseException, path: str | None = None) -> dict:
    """An error as {type, message, file, line, function, trace}: the deepest frame inside the user's file wins. `beside` is
    the person's own file of that name, where Python read its own module instead."""
    out = _explain(e, path)
    beside = _beside(e, path)
    return {**out, "beside": beside} if beside else out


def _explain(e: BaseException, path: str | None) -> dict:
    if isinstance(e, SyntaxError):
        return {"type": "SyntaxError", "message": e.msg or str(e), "file": e.filename, "line": e.lineno, "function": None, "text": (e.text or "").rstrip(), "trace": []}
    frames = traceback.extract_tb(e.__traceback__)
    here = os.path.dirname(os.path.abspath(__file__))
    user = [f for f in frames if not os.path.abspath(f.filename).startswith(here) and not f.filename.startswith("<")]
    if path:
        mine = [f for f in user if os.path.abspath(f.filename) == os.path.abspath(path)]
        user = mine or user
    if not user and _quoting is not None and path == _quoting[2]:
        # a maker bot's answer the quoter could not take: the mistake is in what on_book returned
        try:
            at = inspect.getsourcelines(type(_quoting[1]).on_book)[1]
        except (OSError, TypeError):
            at = None
        return {"type": type(e).__name__, "message": str(e), "file": path, "line": at, "function": "on_book", "text": "", "trace": []}
    at = getattr(e, "at", None)
    if at and path:
        return {"type": type(e).__name__, "message": str(e), "file": path, "line": at[0], "function": at[1], "text": "", "trace": []}
    if not user and path:
        # refused before any line of the file ran (no such class, a maker bot asked for a test on candles): the
        # library's own line would point nowhere useful
        return {"type": type(e).__name__, "message": str(e), "file": path, "line": None, "function": None, "text": "", "trace": []}
    f = user[-1] if user else (frames[-1] if frames else None)
    return {"type": type(e).__name__, "message": _said(e), "file": f.filename if f else None, "line": f.lineno if f else None, "function": f.name if f else None,
            "text": (f.line or "") if f else "", "trace": [{"file": x.filename, "line": x.lineno, "function": x.name} for x in user]}
