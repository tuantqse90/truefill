"""Loading a bot file, running it, and saying what went wrong in words the Code screen can show."""

from __future__ import annotations

import ast
import base64
import importlib.util
import inspect
import json
import os
import sys
import traceback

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


def load(path: str):
    """Run a bot file and return its module."""
    path = os.path.abspath(path)
    name = "truefill_user_" + os.path.splitext(os.path.basename(path))[0]
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        raise FileNotFoundError(path)
    mod = importlib.util.module_from_spec(spec)
    sys.modules[name] = mod
    importable(os.path.dirname(path))
    _helpers(path)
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
    """The bots, maker bots and indicators a file defines, with their parameters."""
    from . import Bot, Indicator, Maker

    mod = load(path)
    places = _places(path)

    def one(c, kind):
        ps = c.params()
        for p in ps:
            p.update(places.get((c.__name__, p["name"]), {}))
        d = {"name": c.__name__, "kind": kind, "params": ps, "line": inspect.getsourcelines(c)[1], "doc": (c.__doc__ or "").strip()}
        if kind == "bot":
            d.update(market=c.market, timeframe=c.timeframe, rules=c.signal is not Bot.signal)
        if kind == "maker":
            d.update(market=c.market, refresh_ms=c.refresh_ms, look_on_fill=bool(c.look_on_fill), look_on_touch=bool(c.look_on_touch))
        return d

    return {"bots": [one(c, "bot") for c in _classes(mod, Bot)], "indicators": [one(c, "indicator") for c in _classes(mod, Indicator)],
            "makers": [one(c, "maker") for c in _classes(mod, Maker)]}


def _pick(mod, base, name):
    from . import Bot, Maker
    cs = _classes(mod, base)
    if not cs:
        makers = _classes(mod, Maker) if base is Bot else []
        if makers:
            raise LookupError(f"{makers[0].__name__} is a maker bot: it quotes on an order book, and Market making tests it")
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
    if not user and path:
        # refused before any line of the file ran (no such class, a maker bot asked for a test on candles): the
        # library's own line would point nowhere useful
        return {"type": type(e).__name__, "message": str(e), "file": path, "line": None, "function": None, "text": "", "trace": []}
    f = user[-1] if user else (frames[-1] if frames else None)
    return {"type": type(e).__name__, "message": str(e), "file": f.filename if f else None, "line": f.lineno if f else None, "function": f.name if f else None,
            "text": (f.line or "") if f else "", "trace": [{"file": x.filename, "line": x.lineno, "function": x.name} for x in user]}
