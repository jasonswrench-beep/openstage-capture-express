#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# Builds OpenStage Capture Express for Apple silicon Macs: the program, the .app around it and a .dmg.
# Runs on a Mac (the GitHub Mac in .github/workflows/mac.yml). There is no Tauri here to do the bundling, so this does it.
#
#   tools/mac/make_app.sh            an unsigned app (signed only "ad hoc", which every Apple silicon program needs), no .dmg
#   tools/mac/make_app.sh --sign     signed with the hardened runtime, notarized by Apple and stapled; then a .dmg, also
#                                    signed, notarized and stapled. Needs, in the environment:
#                                      APPLE_SIGNING_IDENTITY  "Developer ID Application: Name (TEAMID)", in an unlocked keychain
#                                      APPLE_TEAM_ID, APPLE_ID, APPLE_PASSWORD (an app-specific password)
#
# The results go in target/mac/: "OpenStage Capture Express.app" and, when signed, OpenStage-Capture-Express.dmg.
set -euo pipefail

SIGN=no
[ "${1:-}" = "--sign" ] && SIGN=yes

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
TARGET=aarch64-apple-darwin
NAME="OpenStage Capture Express"
EXE=openstage-capture-express
OUT="$ROOT/target/mac"
APP="$OUT/$NAME.app"
DMG="$OUT/OpenStage-Capture-Express.dmg"
MINIMUM_MACOS="$(cat tools/mac/minimum-macos.txt | tr -d ' \r\n')"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
[ -n "$VERSION" ] || { echo "No version found in Cargo.toml." >&2; exit 1; }

echo "Building $NAME $VERSION for $TARGET (macOS $MINIMUM_MACOS or later)."
# The folders of the building computer are kept out of the program, as on Windows.
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$ROOT=/openstage-capture-express --remap-path-prefix=$HOME=/home"
export MACOSX_DEPLOYMENT_TARGET="$MINIMUM_MACOS"
cargo build --release --locked --target "$TARGET" -p openstage-express-app --bin "$EXE"

rm -rf "$OUT"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "target/$TARGET/release/$EXE" "$APP/Contents/MacOS/$EXE"
sed -e "s/@VERSION@/$VERSION/g" -e "s/@MINIMUM_MACOS@/$MINIMUM_MACOS/g" tools/mac/Info.plist > "$APP/Contents/Info.plist"
plutil -lint "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"
cp LICENSE "$APP/Contents/Resources/LICENSE.txt"
cp NOTICE "$APP/Contents/Resources/NOTICE.txt"
cp THIRD-PARTY.md "$APP/Contents/Resources/THIRD-PARTY.md"

# The icon, from the PNG sizes in assets/icon/PNG.
ICONSET="$OUT/AppIcon.iconset"
mkdir -p "$ICONSET"
P=assets/icon/PNG/OpenCapture_Express
cp "${P}_16.png" "$ICONSET/icon_16x16.png"
cp "${P}_32.png" "$ICONSET/icon_16x16@2x.png"
cp "${P}_32.png" "$ICONSET/icon_32x32.png"
cp "${P}_64.png" "$ICONSET/icon_32x32@2x.png"
cp "${P}_128.png" "$ICONSET/icon_128x128.png"
cp "${P}_256.png" "$ICONSET/icon_128x128@2x.png"
cp "${P}_256.png" "$ICONSET/icon_256x256.png"
cp "${P}_512.png" "$ICONSET/icon_256x256@2x.png"
cp "${P}_512.png" "$ICONSET/icon_512x512.png"
cp "${P}_1024.png" "$ICONSET/icon_512x512@2x.png"
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"
rm -rf "$ICONSET"

# Nothing of the building computer's folders may be in the program (the same check as the Windows release).
if strings "$APP/Contents/MacOS/$EXE" | grep -F -e "$HOME" -e "$ROOT" >/dev/null; then
  echo "The program names a folder of the building computer:" >&2
  strings "$APP/Contents/MacOS/$EXE" | grep -F -e "$HOME" -e "$ROOT" | head -5 >&2
  exit 1
fi

if [ "$SIGN" = no ]; then
  codesign --force --sign - --options runtime --entitlements tools/mac/Entitlements.plist "$APP"
  codesign --verify --strict "$APP"
  echo "Built (unsigned): $APP"
  exit 0
fi

: "${APPLE_SIGNING_IDENTITY:?APPLE_SIGNING_IDENTITY is needed to sign}"
: "${APPLE_TEAM_ID:?APPLE_TEAM_ID is needed to notarize}"
: "${APPLE_ID:?APPLE_ID is needed to notarize}"
: "${APPLE_PASSWORD:?APPLE_PASSWORD is needed to notarize}"

notarize() {
  # Sends one file to Apple's notary service and waits. On a refusal, Apple's log says why.
  local file="$1" result id
  result="$(xcrun notarytool submit "$file" --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID" --wait --output-format json)"
  echo "$result"
  id="$(printf '%s' "$result" | sed -n 's/.*"id" *: *"\([^"]*\)".*/\1/p' | head -1)"
  if ! printf '%s' "$result" | grep -q '"status" *: *"Accepted"'; then
    [ -n "$id" ] && xcrun notarytool log "$id" --apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID" || true
    echo "Apple's notary service did not accept $(basename "$file")." >&2
    exit 1
  fi
}

# 1. The app: signed with the hardened runtime and a timestamp, notarized, and the ticket stapled to it.
codesign --force --options runtime --timestamp --entitlements tools/mac/Entitlements.plist -s "$APPLE_SIGNING_IDENTITY" "$APP"
codesign --verify --deep --strict --verbose=2 "$APP"
ZIP="$OUT/app-for-notary.zip"
ditto -c -k --keepParent "$APP" "$ZIP"
notarize "$ZIP"
rm -f "$ZIP"
xcrun stapler staple "$APP"

# 2. The .dmg around the stapled app, with a link to Applications to drag it to; signed, notarized and stapled too.
STAGE="$OUT/dmg"
mkdir -p "$STAGE"
ditto "$APP" "$STAGE/$NAME.app"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname "$NAME" -srcfolder "$STAGE" -ov -format UDZO "$DMG"
rm -rf "$STAGE"
codesign --force --timestamp -s "$APPLE_SIGNING_IDENTITY" "$DMG"
notarize "$DMG"
xcrun stapler staple "$DMG"
echo "Built, signed and notarized: $DMG"
