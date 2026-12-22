#!/bin/sh
# Every test of Truefill in one command, from this folder or anywhere:
#
#   sh scripts/check_all.sh             the golden files, every Rust suite (with the self-check of the packaged app),
#                                        the Python library's tests, python/DOCS.md is current, the screens type-check
#   sh scripts/check_all.sh --network   also the tests that call the venues and Monad's chain, one at a time
#                                        (Binance bans bursts; OKX's day of files is ~200 MB; a few minutes of Kuru live)
#   sh scripts/check_all.sh --screens   also scripts/screens.ts: every screen through the dev bridge in Chrome
#   sh scripts/check_all.sh --app       also builds the debug app with its Python inside and runs its --self-check
#
# Flags combine. Each step's output is kept in a log folder; the summary says which failed. The exit code is 0 only when
# every step passed. Needs: cargo, node, uv, bun (and Chrome for --screens).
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
if [ -x .venv/bin/python ]; then PY=.venv/bin/python; else PY=.venv/Scripts/python.exe; fi
FAILED=0; N=0; SUMMARY=""

step() {
  name=$1; shift
  N=$((N + 1))
  log="$LOGS/$N.log"
  start=$(date +%s)
  printf '%-44s ' "$name"
  if "$@" > "$log" 2>&1; then r=ok; else r=FAILED; FAILED=$((FAILED + 1)); fi
  took=$(( $(date +%s) - start ))
  echo "$r (${took} s)"
  [ "$r" = ok ] || SUMMARY="$SUMMARY
  $name: $log"
}

python_env() {
  [ -x "$PY" ] || uv venv .venv --python 3.13 || return 1
  [ -x .venv/bin/python ] && PY=.venv/bin/python || PY=.venv/Scripts/python.exe
  VIRTUAL_ENV=$PWD/.venv uvx maturin develop --release
}
docs_current() { "$PY" -m truefill docs | diff -u python/DOCS.md - ; }
screens_types() { (cd app && { [ -d node_modules ] || bun install --frozen-lockfile; } && bunx tsc --noEmit -p .); }
app_check() {
  sh scripts/bundle_python.sh &&
  (cd app && { [ -d node_modules ] || bun install --frozen-lockfile; } &&
    bunx tauri build --debug --bundles app --config src-tauri/tauri.bundle.conf.json) &&
  target/debug/bundle/macos/Truefill.app/Contents/MacOS/truefill-app --self-check
}

step "golden files (node golden/export.mjs)" node golden/export.mjs
step "Python library built (.venv)" python_env
step "Rust: core (indicators, engine, rules)" cargo test -p truefill-core
step "Rust: data (venues offline, the store)" cargo test -p truefill-data
step "Rust: fill (true fill, quoting)" cargo test -p truefill-fill
step "Rust: live (streams, recordings)" cargo test -p truefill-live
step "Rust: host (commands, paper, self-check)" cargo test -p truefill-host
step "Python: the library against the design" "$PY" python/tests/test_golden.py
step "Python: the library describes itself" "$PY" python/tests/test_api.py
step "Python: a bot or a helper file of any name" "$PY" python/tests/test_names.py
step "Python: every figure worked out twice" "$PY" python/tests/test_second.py
step "python/DOCS.md is the library's page" docs_current
step "screens type-check" screens_types
if [ "$NETWORK" = 1 ]; then
  step "network: venues and Kuru's chain" cargo test -p truefill-data --test live -- --ignored --test-threads=1
fi
if [ "$SCREENS" = 1 ]; then
  if [ -f scripts/screens.ts ]; then step "screens in Chrome" bun scripts/screens.ts; else echo "screens in Chrome: scripts/screens.ts is not here yet"; fi
fi
if [ "$APP" = 1 ]; then
  case "$(uname -s)" in
    Darwin) step "the debug app's --self-check" app_check ;;
    *) echo "the app's --self-check: macOS only here (the Windows workflow runs it on Windows)" ;;
  esac
fi

echo
if [ "$FAILED" = 0 ]; then echo "all $N steps passed (logs: $LOGS)"; exit 0; fi
echo "$FAILED of $N steps failed:$SUMMARY"
exit 1
