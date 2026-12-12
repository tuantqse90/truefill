"""Loading a bot file, running it, and saying what went wrong in words the Code screen can show."""

from __future__ import annotations

import ast
import importlib.util
import inspect
import json
import os
import sys
import traceback

from ._core import Series, Session


def load(path: str):
    """Run a bot file and return its module."""
    path = os.path.abspath(path)
    name = "truefill_user_" + os.path.splitext(os.path.basename(path))[0]
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        raise FileNotFoundError(path)
    mod = importlib.util.module_from_spec(spec)
    sys.modules[name] = mod
    folder = os.path.dirname(path)
    if folder not in sys.path:
        sys.path.insert(0, folder)
    spec.loader.exec_module(mod)
    return mod


def _classes(mod, base):
    return [c for c in vars(mod).values() if inspect.isclass(c) and issubclass(c, base) and c is not base and c.__module__ == mod.__name__]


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
    """The bots and indicators a file defines, with their parameters."""
    from . import Bot, Indicator

    mod = load(path)
    places = _places(path)

    def one(c, kind):
        ps = c.params()
        for p in ps:
            p.update(places.get((c.__name__, p["name"]), {}))
        d = {"name": c.__name__, "kind": kind, "params": ps, "line": inspect.getsourcelines(c)[1], "doc": (c.__doc__ or "").strip()}
        if kind == "bot":
            d.update(market=c.market, timeframe=c.timeframe, rules=c.signal is not Bot.signal)
        return d

    return {"bots": [one(c, "bot") for c in _classes(mod, Bot)], "indicators": [one(c, "indicator") for c in _classes(mod, Indicator)]}


def _pick(mod, base, name):
    cs = _classes(mod, base)
    if not cs:
        raise LookupError(f"this file has no {base.__name__} class")
    if name:
        for c in cs:
            if c.__name__ == name:
                return c
        raise LookupError(f"this file has no class called {name}")
    return cs[0]


def _session(data) -> Session:
    return data if isinstance(data, Session) else Session.load(str(data))


def test(bot, data, params: dict | None = None, i0: int = 300, i1: int | None = None, cap: float = 10_000.0, fee: float = 0.00028, name: str | None = None, on_progress=None,
         lev: float = 1.0, funding: bool = True, hands: list | None = None) -> dict:
    """Run a bot (a class, or the path of its file) on a dataset and return the report.

    `data` is a `Session` or the path of a dataset file. The report has net, trades, equity, worst drop, Sharpe, fees.
    `lev` multiplies every order the bot places; `funding=False` leaves the venue's funding out.
    `hands` is what a person did to a paper bot by hand: `(open time of a bar, "pause" | "resume" | "close")`.
    """
    import truefill as tf

    cls = bot if inspect.isclass(bot) else _pick(load(str(bot)), tf.Bot, name)
    s = _session(data)
    s.configure(cap, fee, lev, funding)
    before = tf._use(s)
    try:
        b = cls(**(params or {}))
        every = max(1, ((i1 if i1 is not None else s.bars) - i0) // 50) if on_progress else 0
        rep = json.loads(s.run(b, i0, i1, on_progress, every, [(int(t), str(w)) for t, w in hands] if hands else None))
        rep["params"] = b.values()
        rep["log"] = b.__dict__.get("_log", [])
        rep["bot"] = cls.__name__
        return rep
    finally:
        tf._use(before)


def optimise(bot, data, grid: dict, i0: int = 300, i1: int | None = None, cap: float = 10_000.0, fee: float = 0.00028, name: str | None = None, fixed: dict | None = None, on_progress=None,
             lev: float = 1.0, funding: bool = True) -> list[dict]:
    """Run every combination of `grid` (`{"fast": [5, 10, …], "slow": […]}`): one row of figures per combination."""
    import itertools
    import truefill as tf

    cls = bot if inspect.isclass(bot) else _pick(load(str(bot)), tf.Bot, name)
    s = _session(data)
    keys = list(grid)
    rows = []
    combos = list(itertools.product(*(grid[k] for k in keys)))
    for k, combo in enumerate(combos):
        if on_progress and k % max(1, len(combos) // 100) == 0:
            on_progress(k * 100 // len(combos))
        p = dict(fixed or {}, **dict(zip(keys, combo)))
        r = test(cls, s, p, i0, i1, cap, fee, lev=lev, funding=funding)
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


def _values(v):
    if isinstance(v, Series):
        return [None if x != x else x for x in v._all()]
    if hasattr(v, "value"):
        return _values(v.value)
    raise TypeError("compute() returns a series, or several: the result of an indicator or of maths on one")


def explain(e: BaseException, path: str | None = None) -> dict:
    """An error as {type, message, file, line, function, trace}: the deepest frame inside the user's file wins."""
    if isinstance(e, SyntaxError):
        return {"type": "SyntaxError", "message": e.msg or str(e), "file": e.filename, "line": e.lineno, "function": None, "text": (e.text or "").rstrip(), "trace": []}
    frames = traceback.extract_tb(e.__traceback__)
    here = os.path.dirname(os.path.abspath(__file__))
    user = [f for f in frames if not os.path.abspath(f.filename).startswith(here) and not f.filename.startswith("<")]
    if path:
        mine = [f for f in user if os.path.abspath(f.filename) == os.path.abspath(path)]
        user = mine or user
    f = user[-1] if user else (frames[-1] if frames else None)
    return {"type": type(e).__name__, "message": str(e), "file": f.filename if f else None, "line": f.lineno if f else None, "function": f.name if f else None,
            "text": (f.line or "") if f else "", "trace": [{"file": x.filename, "line": x.lineno, "function": x.name} for x in user]}
