#!/bin/sh
# Every test of Truefill in one command, from this folder or anywhere:
#
#   sh scripts/check_all.sh             the golden files, every Rust suite (with the self-check of the packaged app),
#                                        the Python library's tests, python/DOCS.md is current, the screens type-check,
#                                        every data file is on scripts/data_files.txt (scripts/data_files.py), and no
#                                        line that goes public holds a machine path, a key or text that is not English
#   sh scripts/check_all.sh --network   also the tests that call the venues and Monad's chain, one at a time
#                                        (Binance bans bursts; OKX's day of files is ~200 MB; a few minutes of Kuru live),
#                                        bots' entries of yesterday against the book Kuru's contract itself gives,
#                                        and a bot's trades priced from the command line (a few MB of day files).
#                                        Before every release: a book that runs ahead of its time shows only here.
#                                        These run one after the other, beside the steps that need no network
#   sh scripts/check_all.sh --screens   also scripts/screens.ts: every screen through the dev bridge in Chrome
#   sh scripts/check_all.sh --app       also builds the debug app with its Python inside and runs its --self-check
#
# Flags combine. Each step's output is kept in a log folder; the summary says which failed. The exit code is 0 only when
# every step passed. Needs: cargo, node, uv, bun (and Chrome for --screens).
#
# A run where every step passed is written down for the git tree of this folder, one line with the slow steps that ran,
# in <git folder>/truefill-checks/<tree> (or $TRUEFILL_CHECKS/<tree>). scripts/public_mirror.sh reads it. Nothing is
# written when this folder has changes that are not committed, or when it changes during the run.
set -u
cd "$(dirname "$0")/.." || exit 2
NETWORK=0; SCREENS=0; APP=0
for a in "$@"; do
  case "$a" in
    --network) NETWORK=1 ;;
    --screens) SCREENS=1 ;;
    --app) APP=1 ;;
    *) echo "usage: sh scripts/check_all.sh [--network] [--screens] [--app]" >&2; exit 2 ;;
  esac
done
LOGS=$(mktemp -d "${TMPDIR:-/tmp}/truefill-check.XXXXXX")
TREE=""; COMMIT=""; RESULTS=""; PFX=""; WHY="not a git checkout"
if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  PFX=$(git rev-parse --show-prefix); PFX=${PFX%/}
  if [ -n "$(git status --porcelain -- .)" ]; then
    WHY="this folder has changes that are not committed"
  else
    TREE=$(git rev-parse "HEAD:$PFX"); COMMIT=$(git rev-parse HEAD)
    RESULTS=${TRUEFILL_CHECKS:-$(git rev-parse --path-format=absolute --git-common-dir)/truefill-checks}
  fi
fi
NETWORK_RAN=0; SCREENS_RAN=0; APP_RAN=0
if [ -x .venv/bin/python ]; then PY=.venv/bin/python; else PY=.venv/Scripts/python.exe; fi
FAILED=0; N=0; SUMMARY=""

# run <n> <command>: its output in <n>.log, "ok" or "FAILED" and the seconds in <n>.result
run() {
  n=$1; shift
  start=$(date +%s)
  if "$@" > "$LOGS/$n.log" 2>&1; then r=ok; else r=FAILED; fi
  echo "$r $(( $(date +%s) - start ))" > "$LOGS/$n.result"
}
# tell <n>: what run wrote. No result is a failed step.
tell() {
  r=FAILED; took=0
  [ -f "$LOGS/$1.result" ] && read -r r took < "$LOGS/$1.result"
  echo "$r (${took} s)"
  [ "$r" = ok ] && return
  FAILED=$((FAILED + 1))
  SUMMARY="$SUMMARY
  $2: $LOGS/$1.log"
}
step() {
  name=$1; shift
  N=$((N + 1))
  printf '%-44s ' "$name"
  run "$N" "$@"
  tell "$N" "$name"
}

python_env() {
  [ -x "$PY" ] || uv venv .venv --python 3.13 || return 1
  [ -x .venv/bin/python ] && PY=.venv/bin/python || PY=.venv/Scripts/python.exe
  VIRTUAL_ENV=$PWD/.venv uvx maturin develop --release
}
docs_current() { "$PY" -m truefill docs | diff -u python/DOCS.md - ; }
screens_types() { (cd app && { [ -d node_modules ] || bun install --frozen-lockfile; } && bunx tsc --noEmit -p .); }
# yesterday (UTC) of two Kuru markets read from the chain by this build, four bots on them, 24 entries of each worked
# out again from the contract's own book
kuru_entries() {
  day=$("$PY" -c 'import datetime as d; print((d.datetime.now(d.timezone.utc) - d.timedelta(days=1, minutes=6)).date())') || return 1
  bad=0
  for m in MON WETH; do
    cargo run -p truefill-host --example proof -- run --root "$LOGS/kuru-$m" --python "$PWD/$PY" --market "kuru/$m/5m" \
      --days "$day..$day" --sizes 1000 --bots parabolic_sar,cci_turn,stochastic_turn,coin_flip --out "$LOGS/kuru-$m.json" &&
      "$PY" -I scripts/second_real.py "$LOGS/kuru-$m.json" 24 || bad=1
    rm -rf "$LOGS/kuru-$m"
  done
  return $bad
}
app_check() {
  sh scripts/bundle_python.sh &&
  (cd app && { [ -d node_modules ] || bun install --frozen-lockfile; } &&
    bunx tauri build --debug --bundles app --config src-tauri/tauri.bundle.conf.json) &&
  target/debug/bundle/macos/Truefill.app/Contents/MacOS/truefill-app --self-check
}

step "golden files (node golden/export.mjs)" node golden/export.mjs
step "Python library built (.venv)" python_env
step "data files are on scripts/data_files.txt" "$PY" -I scripts/data_files.py
step "public text: no path, key or Vietnamese" "$PY" -I scripts/text_scan.py
step "the simulator's commit, the same everywhere" "$PY" -I scripts/check_pin.py
# The network steps wait for answers most of their time, so they run beside the steps below, in a process group of their
# own that ends with this script. One after the other: they share the venues they ask.
NET=""
if [ "$NETWORK" = 1 ]; then
  trap 'kill -- "-$NET" 2>/dev/null || kill "$NET" 2>/dev/null; exit 130' INT TERM
  set -m
  { run venues cargo test -p truefill-data --test live -- --ignored --test-threads=1; run kuru kuru_entries; run cli cargo test -p truefill-cli --test cli -- --ignored; } &
  NET=$!
  set +m
fi
step "Rust: core (indicators, engine, rules)" cargo test -p truefill-core
step "Rust: data (venues offline, the store)" cargo test -p truefill-data
step "Rust: fill (true fill, quoting)" cargo test -p truefill-fill
step "Rust: live (streams, recordings)" cargo test -p truefill-live
step "Rust: host (commands, paper, self-check)" cargo test -p truefill-host
step "Rust: truefill (the command line)" cargo test -p truefill-cli
step "Python: the library against the design" "$PY" python/tests/test_golden.py
step "Python: the library describes itself" "$PY" python/tests/test_api.py
step "Python: a bot or a helper file of any name" "$PY" python/tests/test_names.py
step "Python: every figure worked out twice" "$PY" python/tests/test_second.py
step "python/DOCS.md is the library's page" docs_current
step "screens type-check" screens_types
step "an error report holds nothing private" bun scripts/report_check.ts
step "the price beside a thin order book" bun scripts/price_check.ts
if [ "$SCREENS" = 1 ]; then
  if [ -f scripts/screens.ts ]; then step "screens in Chrome" bun scripts/screens.ts; SCREENS_RAN=1; else echo "screens in Chrome: scripts/screens.ts is not here yet"; fi
fi
if [ "$NETWORK" = 1 ]; then
  wait "$NET"
  for k in venues kuru cli; do
    N=$((N + 1)); name="network: venues and Kuru's chain"
    [ "$k" = kuru ] && name="network: bots' entries on Kuru's own book"
    [ "$k" = cli ] && name="network: true fill from the command line"
    printf '%-44s ' "$name"; tell "$k" "$name"
  done
  NETWORK_RAN=1
fi
if [ "$APP" = 1 ]; then
  case "$(uname -s)" in
    Darwin) step "the debug app's --self-check" app_check; APP_RAN=1 ;;
    *) echo "the app's --self-check: macOS only here (the Windows workflow runs it on Windows)" ;;
  esac
fi

record() {
  if [ -z "$TREE" ]; then echo "not written down for scripts/public_mirror.sh: $WHY"; return; fi
  if [ "$(git rev-parse "HEAD:$PFX")" != "$TREE" ] || [ -n "$(git status --porcelain --untracked-files=no -- .)" ]; then
    echo "not written down for scripts/public_mirror.sh: this folder changed during the run"; return
  fi
  mkdir -p "$RESULTS" &&
    printf '%s commit=%s steps=%s network=%s screens=%s app=%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$COMMIT" "$N" \
      "$NETWORK_RAN" "$SCREENS_RAN" "$APP_RAN" >> "$RESULTS/$TREE" &&
    echo "written down for tree $TREE (network=$NETWORK_RAN screens=$SCREENS_RAN app=$APP_RAN)"
}

echo
if [ "$FAILED" = 0 ]; then echo "all $N steps passed (logs: $LOGS)"; record; exit 0; fi
echo "$FAILED of $N steps failed:$SUMMARY"
exit 1
