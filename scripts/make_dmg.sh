#!/bin/sh
# The disk image people download: Truefill.app (the release build, Python inside) and a link to Applications.
#
# It is NOT signed with a Developer ID and not notarised (neither has been done), so another Mac asks before
# it opens the app. The bundle gets an ad hoc signature here: the build signs only the main binary, and macOS
# calls a bundle whose resources are not sealed "damaged". The image is made with hdiutil alone, no Finder.
#
#   cd app && bunx tauri build --bundles app --config src-tauri/tauri.bundle.conf.json
#   sh scripts/make_dmg.sh
#
# The Intel image (Truefill_<version>_x64.dmg), made on an Apple silicon Mac; its self-check runs under Rosetta:
#   TARGET=x86_64-apple-darwin sh scripts/bundle_python.sh
#   cd app && bunx tauri build --target x86_64-apple-darwin --bundles app --config src-tauri/tauri.bundle.conf.json
#   TARGET=x86_64-apple-darwin sh scripts/make_dmg.sh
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
rm -rf "$STAGE"
mkdir -p "$STAGE" "$(dirname "$OUT")"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
codesign --force --deep --sign - "$STAGE/Truefill.app" 2>/dev/null
codesign --verify --deep --strict "$STAGE/Truefill.app"
# the app in the image must run the starter bot with its own Python and get the golden figure
"$STAGE/Truefill.app/Contents/MacOS/truefill-app" --self-check
rm -f "$OUT"
hdiutil create -volname Truefill -srcfolder "$STAGE" -ov -format UDZO -fs HFS+ "$OUT" >/dev/null
hdiutil verify "$OUT" >/dev/null 2>&1
rm -rf "$STAGE"
ls -l "$OUT" | awk '{ printf "%s  %.1f MB\n", $NF, $5 / 1000000 }'
shasum -a 256 "$OUT" | awk '{ print "sha256 " $1 }'
