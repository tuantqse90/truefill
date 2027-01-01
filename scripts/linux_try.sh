#!/bin/sh
# The Linux folder on a machine that has nothing: unpack it, test the starter bot on the sample's candles, and check that what is
# wrong ends with its exit code. `sh linux_try.sh truefill-<version>-linux-<chip>.tar.gz`, in a container or on a server.
set -eu
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
tar -xzf "$1" -C "$W"
cd "$W"/truefill-*
T=bin/truefill
fail() { echo "NOT RIGHT: $*" >&2; exit 1; }
ends() { want=$1; shift; got=0; "$@" >"$W/out" 2>"$W/err" || got=$?; [ "$got" = "$want" ] || { cat "$W/out" "$W/err" >&2; fail "exit code $got, not $want: $*"; }; }
[ -z "$(command -v python3 || true)" ] || echo "(this machine has a Python of its own)"
ends 0 $T --version
# the sample's candles without funding, which a CSV does not have: the figure the command gives on every system
ends 0 $T test bots/ma_cross.py --data SOL_1H.csv
grep -qF 'MaCross  +$5,181.41  118 trades' "$W/out" || { cat "$W/out" >&2; fail "another figure"; }
# through a link, as somebody puts it on their path, and from another folder
mkdir "$W/path"; ln -s "$PWD/bin/truefill" "$W/path/truefill"
HERE=$PWD; cd "$W/path"
ends 0 ./truefill test "$HERE/bots/ma_cross.py" --data "$HERE/SOL_1H.csv" --json
grep -q '"net":5181.4' "$W/out" || fail "another figure through a link"
cd "$HERE"
ends 2 $T test bots/ma_cross.py --data nothing.csv
ends 2 $T fill nothing.csv
printf 'from truefill import Bot\n\nclass Broken(Bot):\n    def on_bar(self, bar):\n        self.nothing()\n' > broken.py
ends 1 $T test broken.py --data SOL_1H.csv
grep -q 'broken.py, line 5' "$W/err" || { cat "$W/err" >&2; fail "the mistake of a bot is not named"; }
# the folder of a run that was killed goes at the next start (no process has this number: it is past the highest one Linux gives)
mkdir "${TMPDIR:-/tmp}/truefill-run-4194305-1"
ends 0 $T test bots/ma_cross.py --data SOL_1H.csv
[ -z "$(ls -d "${TMPDIR:-/tmp}"/truefill-run-* 2>/dev/null || true)" ] || fail "a run left its folder"
echo "all right: +\$5,181.41 in 118 trades, exit codes 0, 1 and 2"
