#!/usr/bin/env bash
# Build, sign, notarize and staple dist/MCPUI-<version>.dmg. Run on the Mac.
#
#   bao-dotenv run -- scripts/make-dmg.sh       # full release
#   SKIP_NOTARIZE=1 scripts/make-dmg.sh         # signed local build, no notarization
#   SIGN_ID=- SKIP_NOTARIZE=1 scripts/make-dmg.sh   # ad-hoc dev build (grants reset each build)
#
# Needs: Xcode command line tools, rustup, a "Developer ID Application" cert in
# the login Keychain. Notarization reads an App Store Connect API key from the
# env (vault: kv/repos/mcpui/ASC_KEY_ID, ASC_ISSUER_ID, ASC_PRIVATE_KEY).
set -euo pipefail

cd "$(dirname "$0")/.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
BUILD=$(git rev-list --count HEAD)
SIGN_ID=${SIGN_ID:-Developer ID Application}
DIST=dist
APP=$DIST/MCPUI.app
DMG=$DIST/MCPUI-$VERSION.dmg

echo "==> MCPUI $VERSION ($BUILD)"
rustup target add aarch64-apple-darwin x86_64-apple-darwin >/dev/null
cargo build --release --target aarch64-apple-darwin
cargo build --release --target x86_64-apple-darwin

rm -rf "$DIST" && mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
lipo -create -output "$APP/Contents/MacOS/mcpui" \
  target/aarch64-apple-darwin/release/mcpui target/x86_64-apple-darwin/release/mcpui
sed -e "s/__VERSION__/$VERSION/" -e "s/__BUILD__/$BUILD/" packaging/Info.plist > "$APP/Contents/Info.plist"

echo "==> icon"
ICONSET=$(mktemp -d)/AppIcon.iconset
mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  sips -z $s $s packaging/AppIcon.png --out "$ICONSET/icon_${s}x${s}.png" >/dev/null
  sips -z $((s * 2)) $((s * 2)) packaging/AppIcon.png --out "$ICONSET/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/AppIcon.icns"

echo "==> sign app ($SIGN_ID)"
codesign --force --options runtime --timestamp \
  --entitlements packaging/MCPUI.entitlements --sign "$SIGN_ID" "$APP"
codesign --verify --strict --verbose=2 "$APP"

echo "==> dmg"
STAGE=$(mktemp -d)
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname MCPUI -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null
codesign --force --timestamp --sign "$SIGN_ID" "$DMG"

if [[ "${SKIP_NOTARIZE:-}" == 1 || "$SIGN_ID" == "-" ]]; then
  echo "==> skipped notarization: $DMG"
  exit 0
fi

: "${ASC_KEY_ID:?run via: bao-dotenv run -- scripts/make-dmg.sh}"
: "${ASC_ISSUER_ID:?}" "${ASC_PRIVATE_KEY:?}"
echo "==> notarize"
# notarytool cannot read a /dev/fd pipe, so the key goes into a private temp
# file that is removed when the script ends (also on error).
KEYDIR=$(mktemp -d) && chmod 700 "$KEYDIR"
trap 'rm -rf "$KEYDIR"' EXIT
(umask 077 && printf '%s\n' "$ASC_PRIVATE_KEY" > "$KEYDIR/key.p8")
xcrun notarytool submit "$DMG" --wait \
  --key-id "$ASC_KEY_ID" --issuer "$ASC_ISSUER_ID" --key "$KEYDIR/key.p8"
xcrun stapler staple "$DMG"
spctl --assess --type open --context context:primary-signature --verbose "$DMG"
echo "==> done: $DMG"
