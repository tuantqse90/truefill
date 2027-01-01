"""The order book simulator is named with one commit in four places, and they agree:

  crates/fill/Cargo.toml        the pin itself, on every line that takes a crate from there
  crates/pool-math/Cargo.toml   the crate that stands in for the simulator's venue crate: its pin, and where its file is from
  Cargo.lock                    what is really built
  .../resources/licenses/NOTICE what the app and the Python wheel tell the person who has them

And crates/pool-math holds what it says it holds: `src/clmm/math.rs` and their LICENSE byte for byte as in that commit, the three numbers
of `univ4` with the same values, and the simulator reads nothing else of its venue crate. The version number said beside the commit
(crates/fill/Cargo.toml, crates/pool-math, NOTICE) is the one that commit has.

    python3 -I scripts/check_pin.py     needs the source cargo has fetched (any cargo command of this folder does it)

31 Dec 2026: NOTICE still named the pin of 0.1.4 in 0.1.5, 0.1.6 and 0.1.7, while the pin had moved in each of them.
"""
import json
import os
import re
import subprocess
import sys

HERE = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
SOURCE = "https://github.com/monad-xyz/monte"
NOTICE = "app/src-tauri/resources/licenses/NOTICE"


def read(*path):
    with open(os.path.join(*path), encoding="utf-8") as f:
        return f.read()


def commits(text, pattern):
    return sorted(set(re.findall(pattern, text)))


def fetched():
    """The folder of the source cargo builds from (the top of the simulator's repository, or None) and of each of its crates that is built."""
    out = subprocess.run(["cargo", "metadata", "--format-version", "1", "--offline", "--locked"], cwd=HERE, capture_output=True, text=True)
    if out.returncode:
        return None, [], out.stderr.strip()
    packages = json.loads(out.stdout)["packages"]
    crates = [os.path.dirname(p["manifest_path"]) for p in packages if (p["source"] or "").startswith("git+" + SOURCE)]
    for p in packages:
        if p["name"] == "monte-simulator":
            return os.path.dirname(os.path.dirname(os.path.dirname(p["manifest_path"]))), crates, ""
    return None, [], "cargo knows no simulator crate"


def numbers(text):
    return dict(re.findall(r"pub const (PIPS_DENOMINATOR|MIN_TICK|MAX_TICK): [iu]32 = ([-\d_]+);", text))


def used(crates):
    """What the simulator's crates that are built here (their folders) read of the venue crate: {path below it: {names}}."""
    found = {}
    for crate in crates:
        for at, _, files in os.walk(os.path.join(crate, "src")):
            for name in files:
                if not name.endswith(".rs"):
                    continue
                code = "\n".join(line.split("//")[0] for line in read(at, name).splitlines())
                for path, names, one in re.findall(r"monte_venues::([\w:]*?)(?:::)?(?:\{([^}]*)\}|(\w+)\s*[;(,)])", code):
                    found.setdefault(path, set()).update(n.strip() for n in (names or one).split(",") if n.strip())
    return found


def main():
    bad = []
    pin = commits(read(HERE, "crates/fill/Cargo.toml"), re.escape(SOURCE) + r'", rev = "([0-9a-f]+)"')
    if len(pin) != 1 or len(pin[0]) != 40:
        sys.exit(f"crates/fill/Cargo.toml: one whole commit was expected, there are {pin}")
    pin = pin[0]
    for where, pattern in (
        ("crates/pool-math/Cargo.toml", r"\b([0-9a-f]{40})\b"),
        ("Cargo.lock", re.escape(SOURCE) + r"\?rev=[0-9a-f]+#([0-9a-f]+)"),
        (NOTICE, r"commit ([0-9a-f]{7,40})"),
    ):
        got = commits(read(HERE, where), pattern)
        if got != [pin]:
            bad.append(f"{where} names {', '.join(got) or 'no commit'}, the pin is {pin}")

    for where in ("crates/fill/Cargo.toml", "crates/pool-math/Cargo.toml"):
        for line in read(HERE, where).splitlines():
            if "git = " in line and f'git = "{SOURCE}", rev = "{pin}"' not in line:
                bad.append(f"{where} takes a crate from somewhere else than the pin: {line.strip()}")
    stand_in = [b for b in read(HERE, "Cargo.lock").split("[[package]]") if 'name = "monte-venues"' in b]
    if len(stand_in) != 1 or "source = " in stand_in[0]:
        bad.append("Cargo.lock does not take the venue crate from crates/pool-math")

    folder, crates, why = fetched()
    if folder is None:
        bad.append(f"the source of the pin is not here to compare with: {why}")
    else:
        version = re.search(r'(?m)^version = "([^"]+)"', read(folder, "Cargo.toml")).group(1)
        for where, pattern in (
            ("crates/fill/Cargo.toml", r"pinned to one commit: its version ([\d.]+\d)"),
            ("crates/pool-math/Cargo.toml", r'(?m)^version = "([^"]+)"'),
            (NOTICE, r"version ([\d.]+\d), commit"),
        ):
            got = commits(read(HERE, where), pattern)
            if got != [version]:
                bad.append(f"{where} says version {', '.join(got) or 'nothing'}, the pinned commit is {version}")
        ours, theirs = read(HERE, "crates/pool-math/src/clmm/math.rs"), read(folder, "crates/venues/src/clmm/math.rs")
        if ours != theirs:
            bad.append("crates/pool-math/src/clmm/math.rs is not the file of the pinned commit")
        if read(HERE, "crates/pool-math/LICENSE") != read(folder, "LICENSE"):
            bad.append("crates/pool-math/LICENSE is not the licence of the pinned commit")
        if os.path.exists(os.path.join(folder, "NOTICE")):
            bad.append("the pinned commit has a NOTICE file now: its lines have to go with the copied file and into the app's NOTICE")
        a, b = numbers(read(HERE, "crates/pool-math/src/lib.rs")), numbers(read(folder, "crates/venues/src/univ4/mod.rs"))
        if len(a) != 3 or a != b:
            bad.append(f"crates/pool-math/src/lib.rs has {a}, the pinned commit has {b}")
        extra = {k: sorted(v) for k, v in used(crates).items() if k != "clmm::math"}
        if extra or "clmm::math" not in used(crates):
            bad.append(f"the simulator reads something else of its venue crate now: {extra or 'nothing of clmm::math'}")
    for line in bad:
        print(line)
    if not bad:
        print(f"one commit everywhere: {pin}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
