"""No line of this folder that goes public holds a path of somebody's machine, something shaped like a key, a private
address, or text that is not English (the notes for Claude are left out, and they are not public).

scripts/public_mirror.sh runs it on the copy that would go public and refuses on any line; scripts/check_all.sh runs it
on this folder, so a line like that shows on the day it is written, not on the day of a release (22 Dec 2026: a test
input with a Vietnamese letter stopped 0.1.5's copy). Everyday Vietnamese words in letters other languages share are
printed as notes with their line, not refused.

    python3 -I scripts/text_scan.py              this folder's files as git knows them, without LEFT_OUT
    python3 -I scripts/text_scan.py <folder>     every file under a folder (the public copy)
    python3 -I scripts/text_scan.py --left-out   the files that never go public, for public_mirror.sh
"""
import hashlib
import os
import re
import subprocess
import sys
import unicodedata

HERE = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
# never public: the notes for Claude, and the script that makes the copy
LEFT_OUT = ("CLAUDE.md", "scripts/public_mirror.sh")
# The made-up keys and paths that Publish's check of what leaves the Mac is tested with (its test block), each known by
# the sha256 of its whole line. Only these lines of that file pass: a twelfth, or one of these changed, is refused like
# any other line, in the tests or not.
KNOWN = {"crates/host/src/cmd/secrets.rs": {
    "cecbd4f75c86c197e3cb796fb7cbae7ddb877b43f48d4280564deb04e080ba5d",
    "a6c2c16bf5cf3a0203003db72f8fd4b98ec8f511d4020925ac59a0b383e6fda6",
    "6f857475b4c2414501f26609d2c3776f1093391cb46c98051472b144a7c03035",
    "8dc52de3af30bb46fedfe90223f3ba972f8a510a4d0d21f2c8f185a76649f175",
    "b6a2029c33885762d256dad11d13e828b3b1f3e95bf4422da89697b1e515f811",
    "8cb757d3f85fe0eb05a752d7fc52370010b7e5c8e2aee9730917652a8e2c0e5f",
    "ddcbaac1a37365d0fb09634977070c4dbe48ef65ae74c1bd687a26a53c2599b1",
    "0deecc4148dbf894ff8be5a920cd718f0b6805547ec52c41849a531521a9120c",
    "3f1aaa4ba55abf99df592827ff2929962dca5608e31e636cb68a19a81be7dee6",
    "259040d78d76f315976b3b48f661eb702aca369f957a98cf300061893fd5877d",
    "1fc02cd51a44f93b144699f36c6652efa4dada32b9a16a15ff3b9f4008237bc5",
}}
CHECKS = {
    "a path of somebody's machine": re.compile(r"/Users/(?!x/)[A-Za-z0-9_.-]+/|/home/[a-z0-9_]+/"),
    "something shaped like a key": re.compile(r"sk-[A-Za-z0-9]{20,}|AKIA[0-9A-Z]{16}|xai-[A-Za-z0-9]{20,}|gh[pousr]_[A-Za-z0-9]{30,}|BEGIN [A-Z ]*PRIVATE KEY|\b[0-9]{8,10}:AA[A-Za-z0-9_-]{30,}"),
    # Vietnamese letters, written as escapes so that this file passes its own scan
    "text that is not English": re.compile("[\u0103\u0111\u01a1\u01b0\u0102\u0110\u01a0\u01af\u1ea1\u1ea3\u1ea5\u1ea7\u1ea9\u1eab\u1ead\u1eaf\u1eb1\u1eb3\u1eb5\u1eb7\u1eb9\u1ebb\u1ebd\u1ebf\u1ec1\u1ec3\u1ec5\u1ec7\u1ec9\u1ecb\u1ecd\u1ecf\u1ed1\u1ed3\u1ed5\u1ed7\u1ed9\u1edb\u1edd\u1edf\u1ee1\u1ee3\u1ee5\u1ee7\u1ee9\u1eeb\u1eed\u1eef\u1ef1\u1ef3\u1ef5\u1ef7\u1ef9]"),
    "a private address": re.compile(r"\b10\.66\.\d+\.\d+\b"),
}
# Everyday Vietnamese words written only with letters other languages have too, so the letters above miss them ("xin
# chao" with its accent): whole words, any case. A note with the line, not a refusal: whoever pushes the mirror reads
# what it prints. Not "tao": a crate of Tauri's. This file holds the list and is not read.
WORDS = re.compile(r"\b(?:" + "|".join([
    "xin", "ch\u00e0o", "kh\u00f4ng", "v\u00e0", "n\u00e0y", "nha", "m\u00e0y",
    "lu\u00f4n", "b\u00e2y", "n\u00e0o", "v\u00ec", "g\u00ec", "c\u00e1c", "nh\u00e9",
    "n\u00e8", "th\u00ec", "m\u00ecnh", "l\u00e0m", "c\u0169ng",
]) + r")\b", re.I)


def files(root, walk):
    if not walk:
        out = subprocess.run(["git", "ls-files", "-z"], cwd=root, capture_output=True, check=True).stdout
        return sorted(p for p in out.decode("utf-8").split("\0") if p and p not in LEFT_OUT and os.path.isfile(os.path.join(root, p)))
    found = []
    for d, dirs, names in os.walk(root):
        dirs[:] = [x for x in dirs if x != ".git"]
        found += [os.path.relpath(os.path.join(d, n), root).replace(os.sep, "/") for n in names]
    return sorted(found)


def main():
    if sys.argv[1:] == ["--left-out"]:
        print(" ".join(LEFT_OUT))
        return
    walk = len(sys.argv) > 1
    root = os.path.abspath(sys.argv[1]) if walk else HERE
    bad, notes, n = [], [], 0
    for rel in files(root, walk):
        try:
            text = open(os.path.join(root, rel), encoding="utf-8").read()
        except (UnicodeDecodeError, OSError):
            continue
        n += 1
        for i, line in enumerate(text.split("\n"), 1):
            if hashlib.sha256(line.encode("utf-8")).hexdigest() in KNOWN.get(rel, ()):
                continue
            # an accent written as its own mark after the letter is the same letter
            line = unicodedata.normalize("NFC", line)
            for what, pat in CHECKS.items():
                if pat.search(line):
                    bad.append(f"{rel}:{i}: {what}")
            w = WORDS.search(line) if rel != "scripts/text_scan.py" else None
            if w:
                notes.append(f"{rel}:{i}: a Vietnamese word ({w.group(0)!r}): {line.strip()[:120]}")
    for line in notes[:40]:
        print("note, read it before the push: " + line)
    if bad:
        print("refused:\n  " + "\n  ".join(bad[:40]), file=sys.stderr)
        sys.exit(1)
    print(f"{n} text files: no machine path, key, private address or text that is not English"
          + (f"; {len(notes)} line{'s' * (len(notes) != 1)} with a Vietnamese word above" if notes else ""))


if __name__ == "__main__":
    main()
