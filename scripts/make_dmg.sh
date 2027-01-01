#!/bin/sh
# The disk image people download: Truefill.app (the release build, Python inside) and a link to Applications.
#
# By default it is NOT signed with a Developer ID and not notarised, so another Mac asks before it opens the app.
# The bundle gets an ad hoc signature here: the build signs only the main binary, and macOS calls a bundle whose
# resources are not sealed "damaged". The image is made with hdiutil alone, no Finder.
#
#   cd app && bunx tauri build --bundles app --config src-tauri/tauri.bundle.conf.json
#   sh scripts/make_dmg.sh
#
# The Intel image (Truefill_<version>_x64.dmg), made on an Apple silicon Mac; its self-check runs under Rosetta:
#   TARGET=x86_64-apple-darwin sh scripts/bundle_python.sh
#   cd app && bunx tauri build --target x86_64-apple-darwin --bundles app --config src-tauri/tauri.bundle.conf.json
#   TARGET=x86_64-apple-darwin sh scripts/make_dmg.sh
#
# Signed and notarised, with a Developer ID (README.md, "Signing and notarising the Mac app", says how to get one).
# Give the variables on this command only: Tauri's own build reads APPLE_SIGNING_IDENTITY too.
#   APPLE_SIGNING_IDENTITY="Developer ID Application: <name> (<team>)" APPLE_NOTARY_PROFILE=<profile> sh scripts/make_dmg.sh
#   (or APPLE_ID, APPLE_TEAM_ID and APPLE_APP_PASSWORD, an app-specific password, in place of APPLE_NOTARY_PROFILE)
# Every piece of code in the bundle is signed inside out with the hardened runtime and a secure timestamp, the app
# is notarised and stapled, then the image is signed, notarised and stapled, and Gatekeeper is asked about both.
#
# The same signing without a Developer ID, to see that the app still runs under the hardened runtime (nothing is
# sent to Apple; the image is not for downloading):
#   APPLE_SIGNING_IDENTITY=- sh scripts/make_dmg.sh
set -eu
cd "$(dirname "$0")/.."
TARGET=${TARGET:-}
BUILT=target/${TARGET:+$TARGET/}release/bundle
APP=$BUILT/macos/Truefill.app
[ -d "$APP" ] || { echo "there is no release app yet: build it first (see the top of this file)" >&2; exit 1; }
VERSION=$(/usr/libexec/PlistBuddy -c "Print :CFBundleShortVersionString" "$APP/Contents/Info.plist")
# the names the release, the download page and the app's update check look for: aarch64 (Apple silicon), x64 (Intel)
ARCH=$(lipo -archs "$APP/Contents/MacOS/truefill-app" | sed 's/arm64/aarch64/; s/x86_64/x64/; s/ /_/g')
STAGE=$BUILT/dmg-stage
OUT=$BUILT/dmg/Truefill_${VERSION}_${ARCH}.dmg
ID=${APPLE_SIGNING_IDENTITY:-}
if [ -n "$ID" ] && [ "$ID" != - ]; then
  case "$ID" in "Developer ID Application:"*) ;; *) echo "APPLE_SIGNING_IDENTITY is not a \"Developer ID Application: …\" identity" >&2; exit 1 ;; esac
  if [ -z "${APPLE_NOTARY_PROFILE:-}" ] && { [ -z "${APPLE_ID:-}" ] || [ -z "${APPLE_TEAM_ID:-}" ] || [ -z "${APPLE_APP_PASSWORD:-}" ]; }; then
    echo "a Developer ID build is notarised: set APPLE_NOTARY_PROFILE, or APPLE_ID, APPLE_TEAM_ID and APPLE_APP_PASSWORD" >&2; exit 1
  fi
  security find-identity -p codesigning -v | grep -qF "\"$ID\"" || { echo "this Mac's keychain has no valid identity \"$ID\"" >&2; exit 1; }
fi
rm -rf "$STAGE"
mkdir -p "$STAGE" "$(dirname "$OUT")"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
BUNDLE=$STAGE/Truefill.app

# Sign with the hardened runtime: the given identity with a secure timestamp, or ad hoc (`-`) without one.
sign() {
  if [ "$ID" = - ]; then codesign --force --sign - --options runtime --timestamp=none "$@"
  else codesign --force --sign "$ID" --options runtime --timestamp "$@"; fi
}

# Send a file to Apple's notary service and wait for its answer; anything but Accepted stops here with Apple's log.
notarise() {
  if [ -n "${APPLE_NOTARY_PROFILE:-}" ]; then set -- "$1" --keychain-profile "$APPLE_NOTARY_PROFILE"
  else set -- "$1" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_PASSWORD"; fi
  ANSWER=$(mktemp)
  xcrun notarytool submit "$@" --wait --output-format plist > "$ANSWER" || true
  STATUS=$(/usr/libexec/PlistBuddy -c "Print :status" "$ANSWER" 2>/dev/null || echo none)
  SUB=$(/usr/libexec/PlistBuddy -c "Print :id" "$ANSWER" 2>/dev/null || echo "")
  rm -f "$ANSWER"
  echo "notarised $(basename "$1"): $STATUS"
  if [ "$STATUS" != Accepted ]; then
    shift
    [ -n "$SUB" ] && xcrun notarytool log "$SUB" "$@" >&2 || true
    exit 1
  fi
}

if [ -z "$ID" ]; then
  codesign --force --deep --sign - "$BUNDLE" 2>/dev/null
  codesign --verify --deep --strict "$BUNDLE"
else
  # inside out: every Mach-O file of the bundle's Python (the interpreter, its libraries, the library's compiled
  # core), then the app's binary, then the bundle. No entitlements: everything carries the same Team ID, so the
  # hardened runtime's library validation lets the interpreter load its own modules. An ad hoc signature has no
  # Team ID, so the ad hoc run turns library validation off for the interpreter (scripts/adhoc.entitlements).
  CODE=$(mktemp)
  find "$BUNDLE/Contents/Resources" -type f -exec file {} + | grep 'Mach-O' | sed 's/: .*//' > "$CODE"
  while IFS= read -r f; do
    case "$f" in
      */python/bin/*) if [ "$ID" = - ]; then sign --entitlements scripts/adhoc.entitlements "$f"; else sign "$f"; fi ;;
      *) sign "$f" ;;
    esac
  done < "$CODE"
  sign "$BUNDLE/Contents/MacOS/truefill-app"
  sign "$BUNDLE"
  # nothing left unsigned or without the hardened runtime (a missed file passes --verify as plain data, not notarisation)
  while IFS= read -r f; do
    codesign -dv "$f" 2>&1 | grep -q 'flags=.*runtime' || { echo "not signed with the hardened runtime: $f" >&2; exit 1; }
  done < "$CODE"
  echo "signed $(wc -l < "$CODE" | tr -d ' ') pieces of code inside, the app and the bundle with $( [ "$ID" = - ] && echo "an ad hoc signature" || echo "$ID"), hardened runtime"
  rm -f "$CODE"
  codesign --verify --deep --strict "$BUNDLE"
fi
# the app is the command line too (`truefill test`, Homebrew links it as `truefill`): through a link from another folder, with the
# app's own Python and nothing of this machine, the sample as a CSV gives its figure, and a wrong file ends with 2. No window opens
TRY=$(mktemp -d)
APPDIR=$(cd "$BUNDLE" && pwd -P)
BOT=$(pwd -P)/bots/ma_cross.py
ln -s "$APPDIR/Contents/MacOS/truefill-app" "$TRY/truefill"
# -B: with -I Python does not read PYTHONDONTWRITEBYTECODE, and what it writes into the bundle breaks the signature
"$APPDIR/Contents/Resources/python/bin/python3" -I -B scripts/sample_csv.py crates/host/assets/sample_sol_lighter_1h.tfd "$TRY/SOL_1H.csv"
command_line() { ( cd "$TRY" && env -i HOME="$TRY" TMPDIR="$TRY" PATH=/usr/bin:/bin ./truefill "$@" ); }
SAID=$(command_line test "$BOT" --data SOL_1H.csv) || { echo "truefill test does not run from the app" >&2; exit 1; }
case "$SAID" in *'MaCross  +$5,181.41  118 trades'*) ;; *) echo "$SAID" >&2; echo "truefill test gives another figure from the app" >&2; exit 1 ;; esac
CODE=0; command_line test "$BOT" --data nothing.csv 2>/dev/null || CODE=$?
[ "$CODE" = 2 ] || { echo "a missing file ended with $CODE, not 2" >&2; exit 1; }
rm -rf "$TRY"
# none of this may have changed the signed bundle
codesign --verify --deep --strict "$BUNDLE"
echo "the command line: MaCross on the sample as a CSV, +\$5,181.41 in 118 trades"
# the app in the image must run the starter bot with its own Python and get the golden figure
"$BUNDLE/Contents/MacOS/truefill-app" --self-check
if [ -n "$ID" ]; then
  # running it must not have changed the bundle (Python writes no bytecode there: the worker runs with
  # PYTHONDONTWRITEBYTECODE)
  codesign --verify --deep --strict "$BUNDLE"
fi
if [ -n "$ID" ] && [ "$ID" != - ]; then
  ZIP=$BUILT/Truefill_${VERSION}_${ARCH}.zip
  rm -f "$ZIP"
  ditto -c -k --keepParent "$BUNDLE" "$ZIP"
  notarise "$ZIP"
  rm -f "$ZIP"
  xcrun stapler staple "$BUNDLE"
  xcrun stapler validate "$BUNDLE"
  spctl -a -t exec -vv "$BUNDLE"
fi
rm -f "$OUT"
hdiutil create -volname Truefill -srcfolder "$STAGE" -ov -format UDZO -fs HFS+ "$OUT" >/dev/null
hdiutil verify "$OUT" >/dev/null 2>&1
if [ -n "$ID" ] && [ "$ID" != - ]; then
  codesign --force --sign "$ID" --timestamp "$OUT"
  notarise "$OUT"
  xcrun stapler staple "$OUT"
  xcrun stapler validate "$OUT"
  spctl -a -t open --context context:primary-signature -vv "$OUT"
fi
rm -rf "$STAGE"
ls -l "$OUT" | awk '{ printf "%s  %.1f MB\n", $NF, $5 / 1000000 }'
shasum -a 256 "$OUT" | awk '{ print "sha256 " $1 }'
