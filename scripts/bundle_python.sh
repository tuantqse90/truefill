#!/bin/sh
# Put a Python that needs nothing from the machine inside the app: app/src-tauri/resources/python (ignored by git).
# It is uv's managed CPython (a relocatable build) without the parts a bot never uses, plus the `truefill`
# library with its compiled core. The packaged app runs bots with it (`tauri.bundle.conf.json` ships the folder,
# `app/src-tauri/src/lib.rs` looks for it first).
#
#   sh scripts/bundle_python.sh          # then: cd app && bunx tauri build --config src-tauri/tauri.bundle.conf.json
#   TARGET=x86_64-apple-darwin sh scripts/bundle_python.sh   # the Intel build's: an x86_64 Python, checked under Rosetta
#                                        # then: bunx tauri build --target x86_64-apple-darwin … (one build at a time:
#                                        # both write the same folder)
set -eu
cd "$(dirname "$0")/.."
VER=3.13
OUT=app/src-tauri/resources/python
TARGET=${TARGET:-}

if [ "$TARGET" = x86_64-apple-darwin ]; then
  PY="cpython-$VER-macos-x86_64-none"
  RUN="arch -x86_64"
  MATURIN="--target $TARGET"
  rustup target add "$TARGET" >/dev/null
elif [ -z "$TARGET" ]; then
  PY=$VER
  RUN=""
  MATURIN=""
else
  echo "TARGET is x86_64-apple-darwin or nothing (this machine's own chip)" >&2; exit 1
fi
uv python install "$PY" >/dev/null 2>&1 || true
BIN=$(uv python find --managed-python "$PY")
# the interpreter's own home, not an environment made from it (an environment only links back to this machine)
SRC=$($RUN "$BIN" -I -c "import sys, os; print(os.path.realpath(sys.base_prefix))")
[ -f "$SRC/pyvenv.cfg" ] && { echo "$SRC is an environment, not a Python" >&2; exit 1; }
[ -d "$SRC/lib/python$VER" ] || { echo "no managed Python $VER at $SRC" >&2; exit 1; }

rm -rf "$OUT"
mkdir -p "$OUT"
# the interpreter and its standard library; not its tests, Tk, IDLE, the C headers or the static library
rsync -a \
  --exclude '__pycache__' --exclude 'include' --exclude 'share' --exclude 'BUILD' \
  --exclude "lib/python$VER/test" --exclude "lib/python$VER/idlelib" --exclude "lib/python$VER/tkinter" \
  --exclude "lib/python$VER/turtledemo" --exclude "lib/python$VER/ensurepip" --exclude "lib/python$VER/config-*" \
  --exclude 'lib/tcl*' --exclude 'lib/tk*' --exclude 'lib/itcl*' --exclude 'lib/thread*' --exclude 'lib/pkgconfig' --exclude 'lib/*.a' \
  --exclude "lib/python$VER/lib-dynload/_tkinter*" --exclude "lib/python$VER/site-packages/*" \
  "$SRC/" "$OUT/"

# only the interpreter stays in bin: the other scripts there start with a path on the machine that built this
find "$OUT/bin" -mindepth 1 ! -name "python$VER" ! -name python3 ! -name python -delete

# the library: one wheel (abi3: the same compiled core for every Python from 3.10), unpacked into site-packages
rm -rf target/wheels
uvx maturin build --release $MATURIN -i "$BIN" --out target/wheels >/dev/null
WHEEL=$(ls target/wheels/truefill-*.whl | head -1)
unzip -q -o "$WHEEL" -d "$OUT/lib/python$VER/site-packages"

# it must work with nothing from this machine: no environment, no user site, another working directory
HERE=$(pwd -P)
( cd / && env -i $RUN "$HERE/$OUT/bin/python3" -I -c "
import os, sys, platform, truefill, truefill._core as core
root = os.path.realpath('$HERE/$OUT')
used = [os.path.realpath(sys.executable), os.path.realpath(sys.base_prefix), os.path.realpath(os.__file__), os.path.realpath(truefill.__file__), os.path.realpath(core.__file__)]
out = [p for p in used if not p.startswith(root + os.sep) and p != root]
assert not out, 'not from the bundle: %s' % out
print('truefill', truefill.__version__, 'on', sys.version.split()[0], platform.machine(), 'all from the bundle')
" )
du -sh "$OUT" | awk '{print "size", $1}'
