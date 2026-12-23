"""Every data file of this folder is on scripts/data_files.txt, with where it comes from in one word.

The public repository holds no data file that is not on the list: scripts/public_mirror.sh refuses the copy, and
scripts/check_all.sh fails, long before a release.

What a data file is, by what a file is and not by its name:
* any file whose ending is not code, a document, a lock file or a picture (a .json, .csv, .gz, .tape, .tfd, .txt, ...);
* any other file with a line over 2,000 characters, or over 100 KB (a lock file may be larger): data can wear a code
  ending, and golden/ref/sol.js is the sample's bars written as JavaScript.
A file on the list marked made-up names the script that writes it; that script is run in an empty folder and has to
write the same bytes again (a .gz file: the same bytes once unpacked).

    python3 -I scripts/data_files.py            this folder's files as git knows them
    python3 -I scripts/data_files.py <folder>   every file under a folder (the public copy)
"""
import gzip
import os
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
LIST = "scripts/data_files.txt"
WORDS = {
    "made-up": "written by a script from no venue's data",
    "chain": "read from a public blockchain",
    "candles": "a venue's candles and funding, as the sample has them",
    "standard": "a published standard's own list",
    "config": "settings of the build or the app",
}
TEXT = (".rs", ".ts", ".tsx", ".js", ".mjs", ".py", ".toml", ".md", ".sh", ".ps1", ".yml", ".css", ".html",
        ".entitlements", ".lock", ".gitignore")
PICTURE = (".svg", ".png", ".jpg", ".webp", ".ico", ".icns")
LICENCES = ("LICENSE", "NOTICE")
# A word kept for these files only: a fifth is refused even with it. These are the sample market and its copies in the
# reference.
ONLY = {"candles": {"crates/host/assets/sample_sol_lighter_1h.tfd", "golden/ref/sol.js", "golden/ref/vol.js",
                    "golden/ref/ind_data.js"}}
LONG_LINE, BIG = 2000, 100_000


def files(root, walk):
    """Paths under `root`, with / between folders."""
    if not walk:
        out = subprocess.run(["git", "ls-files", "-z"], cwd=root, capture_output=True, check=True).stdout
        return sorted(p for p in out.decode("utf-8").split("\0") if p and os.path.isfile(os.path.join(root, p)))
    found = []
    for d, dirs, names in os.walk(root):
        dirs[:] = [x for x in dirs if x != ".git"]
        found += [os.path.relpath(os.path.join(d, n), root).replace(os.sep, "/") for n in names]
    return sorted(found)


def is_data(root, rel):
    name = rel.rsplit("/", 1)[-1]
    if name.endswith(PICTURE):
        return False
    if not (name.endswith(TEXT) or name in LICENCES):
        return True
    path = os.path.join(root, rel)
    if os.path.getsize(path) > BIG and not name.endswith(".lock"):
        return True
    try:
        with open(path, encoding="utf-8") as f:
            return any(len(line) > LONG_LINE for line in f)
    except UnicodeDecodeError:
        return True


def listed(root, bad):
    """The list: {path: (word, rest of the line)}."""
    out = {}
    try:
        text = open(os.path.join(root, LIST), encoding="utf-8").read()
    except OSError:
        bad.append(f"{LIST} is missing")
        return out
    for n, line in enumerate(text.split("\n"), 1):
        line = line.split("#", 1)[0].strip()
        if not line:
            continue
        word, path, rest = (line.split(None, 2) + ["", ""])[:3]
        if word not in WORDS:
            bad.append(f"{LIST}:{n}: '{word}' is not one of {', '.join(WORDS)}")
        elif not path:
            bad.append(f"{LIST}:{n}: a word and a path")
        elif word in ONLY and path not in ONLY[word]:
            bad.append(f"{LIST}:{n}: '{word}' is kept for {', '.join(sorted(ONLY[word]))} only")
        elif path in out:
            bad.append(f"{LIST}:{n}: {path} is listed twice")
        elif word == "made-up" and not (rest.startswith("scripts/") and rest.endswith(".py") and " " not in rest):
            bad.append(f"{LIST}:{n}: a made-up file names the script that writes it, e.g. scripts/made_up_books.py")
        else:
            out[path] = (word, rest)
    return out


def unpacked(path, data):
    """A .gz file is compared by what it holds: another build of zlib packs the same bytes differently."""
    return gzip.decompress(data) if path.endswith(".gz") else data


def made_again(root, every, table, bad):
    """Each script named by a made-up file, run in a folder with this one's folders and no file: the same bytes, or it
    is not made up."""
    for script in sorted({rest for word, rest in table.values() if word == "made-up"}):
        mine = [p for p, (w, r) in table.items() if w == "made-up" and r == script]
        with tempfile.TemporaryDirectory() as tmp:
            os.makedirs(os.path.join(tmp, os.path.dirname(script)), exist_ok=True)
            try:
                shutil.copy(os.path.join(root, script), os.path.join(tmp, script))
            except OSError:
                bad.append(f"{script}: not in this folder, and made-up files name it")
                continue
            for d in {os.path.dirname(p) for p in every}:
                os.makedirs(os.path.join(tmp, d), exist_ok=True)
            run = subprocess.run([sys.executable, "-I", os.path.join(tmp, script)], cwd=tmp, capture_output=True, timeout=300)
            if run.returncode != 0:
                bad.append(f"{script} failed: {run.stderr.decode('utf-8', 'replace').strip()[-300:]}")
                continue
            for p in mine:
                try:
                    again = open(os.path.join(tmp, p), "rb").read()
                except OSError:
                    bad.append(f"{p}: {script} does not write it")
                    continue
                if unpacked(p, again) != unpacked(p, open(os.path.join(root, p), "rb").read()):
                    bad.append(f"{p}: not what {script} writes, so not known to be made up")


def main():
    walk = len(sys.argv) > 1
    root = os.path.abspath(sys.argv[1]) if walk else HERE
    bad = []
    table = listed(root, bad)
    every = files(root, walk)
    data = [p for p in every if p != LIST and is_data(root, p)]
    for p in data:
        if p not in table:
            bad.append(f"{p}: a data file that is not on {LIST}. Say where it comes from there, or take it out")
    present = set(every)
    for p in table:
        if p not in present:
            bad.append(f"{LIST}: {p} is not in this folder")
    made_again(root, every, {p: v for p, v in table.items() if p in present}, bad)
    if bad:
        print("refused:\n  " + "\n  ".join(bad), file=sys.stderr)
        sys.exit(1)
    kinds = {}
    for p in data:
        kinds[table[p][0]] = kinds.get(table[p][0], 0) + 1
    print(f"{len(data)} data files, all on {LIST}: " + ", ".join(f"{n} {w}" for w, n in sorted(kinds.items())))


if __name__ == "__main__":
    main()
