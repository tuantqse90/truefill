#!/bin/sh
# Truefill for Linux, without the window: target/linux/truefill-<version>-linux-<chip>.tar.gz, one folder that needs nothing
# from the machine but glibc 2.28 (2018) or newer. In it: bin/truefill (`truefill test`, `truefill fill`), python/ (the
# Python that runs bots, with the library in it: the command finds it beside bin/), the starter bots and a small sample.
#
#   sh scripts/linux_package.sh              on a Linux machine with Rust, uv, a C compiler, rsync and unzip
#   sh scripts/linux_package.sh container    in a container of AlmaLinux 8 (glibc 2.28), from any system with Docker, then
#                                            tried in containers that have no Python and no Rust
#
# NETWORK=1 also prices a bot's trades on a real order book (a few MB of day files). Nothing is uploaded or published here.
set -eu
cd "$(dirname "$0")/.."

if [ "${1:-}" = container ]; then
  # the sources go in read-only and only the finished files come out
  mkdir -p target/linux
  docker run --rm -v "$PWD:/src:ro" -v "$PWD/target/linux:/out" -e NETWORK="${NETWORK:-}" -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-}" almalinux:8 sh -euc '
    dnf -y -q install gcc gcc-c++ make git rsync unzip tar gzip findutils binutils procps-ng >/dev/null
    curl -LsSf https://sh.rustup.rs | sh -s -- -y -q --profile minimal
    curl -LsSf https://astral.sh/uv/install.sh | sh >/dev/null 2>&1
    export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
    [ -n "$CARGO_BUILD_JOBS" ] || unset CARGO_BUILD_JOBS
    mkdir /work; cd /src
    tar --exclude=./target --exclude=./.venv --exclude=./app/node_modules --exclude=./app/src-tauri/resources/python -cf - . | tar -xf - -C /work
    cd /work; sh scripts/linux_package.sh
    cp target/linux/*.tar.gz /out/'
  F=$(ls -t target/linux/truefill-*-linux-*.tar.gz | head -1)
  for image in almalinux:8 debian:12-slim ubuntu:24.04; do
    printf '%s: ' "$image"
    docker run --rm -v "$PWD/$F:/truefill.tar.gz:ro" -v "$PWD/scripts/linux_try.sh:/try.sh:ro" "$image" sh /try.sh /truefill.tar.gz
  done
  exit 0
fi

[ "$(uname -s)" = Linux ] || { echo "This builds on Linux. Elsewhere: sh scripts/linux_package.sh container" >&2; exit 2; }
V=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
CHIP=$(uname -m)
NAME="truefill-$V-linux-$CHIP"
OUT=target/linux/$NAME

# the tests a machine without a window can run. They need the library in an environment beside the sources
export CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
[ -x .venv/bin/python ] || uv venv -q --python 3.13 .venv
VIRTUAL_ENV=$PWD/.venv uvx maturin develop --release >/dev/null
for c in core data fill live host cli; do cargo test --locked -q -p "truefill-$c"; done
if [ "${NETWORK:-}" = 1 ]; then cargo test --locked -q -p truefill-cli --test cli -- --ignored; fi

cargo build --release --locked -p truefill-cli
sh scripts/bundle_python.sh
rm -rf "$OUT"; mkdir -p "$OUT/bin" "$OUT/bots"
cp target/release/truefill "$OUT/bin/truefill"; strip "$OUT/bin/truefill"
cp -a app/src-tauri/resources/python "$OUT/python"
cp bots/*.py "$OUT/bots/"
cp LICENSE README.md CHANGELOG.md "$OUT/"
cp -R app/src-tauri/resources/licenses "$OUT/licenses"
.venv/bin/python -I - crates/host/assets/sample_sol_lighter_1h.tfd "$OUT/SOL_1H.csv" <<'P'
# the sample the app ships with, as a CSV of candles
import sys, truefill
s = truefill.Session.load(sys.argv[1])
with open(sys.argv[2], "w") as f:
    f.write("time,open,high,low,close,volume\n")
    for t, o, h, l, c, v in zip(*(s.column(k) for k in ("time", "open", "high", "low", "close", "volume"))):
        f.write(f"{int(t)},{float(o)!r},{float(h)!r},{float(l)!r},{float(c)!r},{float(v)!r}\n")
P
( cd target/linux && tar -czf "$NAME.tar.gz" "$NAME" )
# the newest glibc anything in the folder asks for
NEED=$(find "$OUT" -type f \( -name truefill -o -name '*.so*' -o -name 'python3*' \) -exec objdump -T {} + 2>/dev/null | grep -o 'GLIBC_[0-9.]*' | sort -uV | tail -1)
echo "$NAME.tar.gz $(du -h "target/linux/$NAME.tar.gz" | cut -f1), needs $NEED"
