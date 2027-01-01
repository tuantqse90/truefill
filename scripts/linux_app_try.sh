#!/bin/sh
# Try the Linux app where it was built, before anybody downloads it (.github/workflows/linux.yml). It installs the .deb with sudo, so
# only on a machine made for the build.
#
#   sh scripts/linux_app_try.sh <the bundle folder of the build> <folder for the pictures>
#
# 1. the .deb, installed as a person would, and the AppImage: --self-check with the app's own Python has to give the golden figure
# 2. the window of each on a display in memory: it is still open after 25 seconds, and a picture of it is kept
# 3. a second start of the AppImage ends by itself: it brings the first one's window to the front
# 4. both are the command line too: `test` on the sample's candles, named from the folder the person is in, without a display
set -eu
HERE=$(cd "$(dirname "$0")/.." && pwd)
B=$(cd "$1" && pwd); mkdir -p "$2"; SHOTS=$(cd "$2" && pwd)
one() { [ "$#" = 1 ] && [ -f "$1" ] || { echo "not one file: $*" >&2; exit 1; }; echo "$1"; }
DEB=$(one "$B"/deb/*.deb); IMG=$(one "$B"/appimage/*.AppImage)
W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
chmod +x "$IMG"
# a display without a graphics card
export WEBKIT_DISABLE_COMPOSITING_MODE=1 LIBGL_ALWAYS_SOFTWARE=1

check() { # <name> <program>
  xvfb-run -a dbus-run-session -- timeout 600 "$2" --self-check > "$W/out" 2> "$W/err" || { cat "$W/out" "$W/err" >&2; echo "$1: the self-check failed" >&2; exit 1; }
  grep '^{' "$W/out" | tail -1 > "$W/line"
  echo "$1: $(cat "$W/line")"
  python3 -I - "$W/line" <<'P'
import json, sys
r = json.load(open(sys.argv[1]))
assert r["ok"] and r["trades"] == 118 and round(r["net"], 2) == 5066.73, "not the golden figure (MaCross on the sample: +5066.73 in 118 trades)"
assert "/usr/lib/Truefill/python/" in r["python"], "not the app's own Python: " + r["python"]
P
}

command_line() { # <name> <program>
  ( cd "$W/mine" && env -u DISPLAY -u WAYLAND_DISPLAY "$2" test ma_cross.py --data SOL_1H.csv ) > "$W/out" 2> "$W/err" || { cat "$W/out" "$W/err" >&2; echo "$1: test does not run from the command line" >&2; exit 1; }
  grep -qF 'MaCross  +$5,181.41  118 trades' "$W/out" || { cat "$W/out" >&2; echo "$1: another figure from the command line" >&2; exit 1; }
  echo "$1: the command line gives +\$5,181.41 in 118 trades"
}

window() { # <name> <program>
  mkdir "$W/$1"
  TRUEFILL_ROOT="$W/$1" xvfb-run -a -s "-screen 0 1600x1000x24" dbus-run-session -- sh -euc '
    "$1" > "$3.log" 2>&1 & P=$!
    sleep 25
    kill -0 $P || { cat "$3.log" >&2; echo "the window did not stay open" >&2; exit 1; }
    import -window root "$2.png"
    if [ -n "${AGAIN:-}" ]; then timeout 60 "$1" || { echo "a second start did not hand over to the first" >&2; kill $P; exit 1; }; echo "a second start handed over"; fi
    kill $P' sh "$2" "$SHOTS/$1" "$W/$1"
  # a picture of one colour is a window that painted nothing
  N=$(identify -format %k "$SHOTS/$1.png"); echo "$1: the window is open, $N colours"
  [ "$N" -gt 50 ] || { echo "$1: the window is empty" >&2; exit 1; }
}

sudo apt-get install -y "$DEB" > /dev/null
check deb /usr/bin/truefill-app
check appimage "$IMG"
mkdir "$W/mine"; cp "$HERE/bots/ma_cross.py" "$W/mine/"
/usr/lib/Truefill/python/bin/python3 -I "$HERE/scripts/sample_csv.py" "$HERE/crates/host/assets/sample_sol_lighter_1h.tfd" "$W/mine/SOL_1H.csv"
command_line deb /usr/bin/truefill-app
command_line appimage "$IMG"
window deb /usr/bin/truefill-app
AGAIN=1 window appimage "$IMG"
sudo apt-get remove -y "$(dpkg-deb -f "$DEB" Package)" > /dev/null
[ ! -e /usr/bin/truefill-app ] || { echo "the program is still there after the removal" >&2; exit 1; }
echo "all right"
