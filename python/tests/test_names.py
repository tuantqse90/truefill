"""A bot and a helper file may have any name, also one Python uses itself.

Every module of Python's own library is tried as a bot's name (`token.py`, `json.py`, `enum.py`): the bot runs, and so does
the bot beside it. Then helper files: a name like `signal.py` or `statistics.py` is the person's file for the bot that
imports it, and where Python can not do without its own (`math`, `json`), the error says so. The process is started the
way the app starts it. Run: .venv/bin/python python/tests/test_names.py
"""

import json
import os
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

sys.path.insert(0, os.path.dirname(__file__))
from common import ROOT  # noqa: E402

with open(os.path.join(ROOT, "bots/ma_cross.py"), encoding="utf-8") as f:
    CROSS = f.read()
HELPER = "def my_score(x):\n    return x * 2\n"
failed = []


def check(name, ok, detail=""):
    print(("ok   " if ok else "FAIL ") + name + (("  " + detail) if detail else ""))
    if not ok:
        failed.append(name)


def describe(files, ask):
    """What the worker answers about the files of `ask`, each in a process of its own: None = it loads, else the error."""
    root = tempfile.mkdtemp(prefix="truefill-names-")
    try:
        for f, text in files.items():
            with open(os.path.join(root, f), "w", encoding="utf-8") as w:
                w.write(text)
        env = {**os.environ, "PYTHONSAFEPATH": "1", "PYTHONDONTWRITEBYTECODE": "1", "TRUEFILL_APP": "1"}
        out = []
        for f in ask:
            p = subprocess.Popen([sys.executable, "-m", "truefill.worker"], cwd=root, env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
            try:
                p.stdin.write(json.dumps({"cmd": "describe", "file": os.path.join(root, f), "id": 1}) + "\n")
                p.stdin.flush()
                line = p.stdout.readline()
            except OSError:
                line = ""
            p.kill()
            p.communicate()
            a = json.loads(line) if line else {"ok": False, "error": {"message": "the process ended"}}
            out.append(None if a["ok"] and len(a["result"]["bots"]) == 1 else a.get("error") or a)
        return out
    finally:
        shutil.rmtree(root, ignore_errors=True)


def named(name):
    return name, describe({"beside.py": CROSS, f"{name}.py": CROSS}, ["beside.py", f"{name}.py"])


# ---- every name Python has, as a bot's name
names = sorted(set(sys.stdlib_module_names) | {"truefill", "worker", "_core"})
with ThreadPoolExecutor(4) as ex:
    tried = list(ex.map(named, names))
bad = [f"{n}: {a}" for n, a in tried if any(a)]
check(f"{len(names)} names of Python's own as a bot's name", not bad and len(names) > 250, "; ".join(bad[:4])[:300])

# ---- helper files
for use in ("import signal\nX = signal.my_score(3)\n", "from signal import my_score\nX = my_score(3)\n",
            "import statistics as s\nX = s.my_score(3)\n", "import my_tools\nX = my_tools.my_score(3)\n"):
    name = use.split()[1]
    a = describe({f"{name}.py": HELPER, "bot.py": use + CROSS}, ["bot.py"])
    check(f"a helper called {name}.py: {use.splitlines()[0]}", a == [None], str(a))

# a helper that reads another helper, and a bot that wants Python's own module while a bot has its name
a = describe({"statistics.py": HELPER, "my_tools.py": "from statistics import my_score\n", "bot.py": "from my_tools import my_score\nX = my_score(3)\n" + CROSS}, ["bot.py"])
check("a helper that imports a helper called statistics.py", a == [None], str(a))
a = describe({"statistics.py": CROSS, "random.py": CROSS, "bot.py": "import random\nimport statistics\nX = statistics.mean([1, 2]) + random.random()\n" + CROSS}, ["bot.py"])
check("bots called statistics.py and random.py do not stand in for Python's", a == [None], str(a))
a = describe({"signal.py": HELPER, "bot.py": "import subprocess\nX = subprocess.PIPE\n" + CROSS}, ["bot.py"])
check("a helper nobody asks for is not read", a == [None], str(a))

# the modules Python can not do without: its own is read, and the error names the file that was passed over
for use in ("import math\nX = math.my_score(3)\n", "from json import my_score\n"):
    name = use.split()[1]
    (e,) = describe({f"{name}.py": HELPER, "bot.py": use + CROSS}, ["bot.py"])
    check(f"{name}.py is passed over, and the error says so", bool(e) and e.get("beside") == f"{name}.py", str(e)[:200])
(e,) = describe({"math.py": HELPER, "bot.py": "import math\nX = math.sqroot(3)\n" + CROSS}, ["bot.py"])
check("a misspelt name of Python's own is still an error", bool(e) and e["type"] == "AttributeError", str(e)[:200])
(e,) = describe({"math.py": CROSS, "bot.py": "import math\nX = math.sqroot(3)\n" + CROSS}, ["bot.py"])
check("a bot called math.py is not what a misspelt name meant", bool(e) and "beside" not in e, str(e)[:200])
(e,) = describe({"bot.py": "import math\nX = math.sqroot(3)\n" + CROSS}, ["bot.py"])
check("with no file of that name beside it, nothing is said about one", bool(e) and "beside" not in e, str(e)[:200])

print()
if failed:
    print(f"{len(failed)} failed")
    sys.exit(1)
print("every name works")
