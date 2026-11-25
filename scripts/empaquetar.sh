#!/usr/bin/env bash
# Builds Tesela.app and Tesela-<version>.dmg in dist/.
#
#   scripts/empaquetar.sh              # for this Mac's processor
#   UNIVERSAL=1 scripts/empaquetar.sh  # Apple Silicon + Intel in one app
#
# Signing: ad hoc by default (runs on this Mac and, after right click →
# Open, on others). Set SIGN_IDENTITY="Developer ID Application: …" to
# sign for real; notarizing is a separate step (xcrun notarytool).
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
DIST=dist
APP="$DIST/Tesela.app"
DMG="$DIST/Tesela-$VERSION.dmg"

echo "Tesela $VERSION"
if [[ "${UNIVERSAL:-0}" == "1" ]]; then
    cargo build --release --target aarch64-apple-darwin
    cargo build --release --target x86_64-apple-darwin
    BIN="$DIST/tesela-universal"
    mkdir -p "$DIST"
    lipo -create -output "$BIN" \
        target/aarch64-apple-darwin/release/tesela \
        target/x86_64-apple-darwin/release/tesela
else
    cargo build --release
    BIN=target/release/tesela
fi

rm -rf "$APP" "$DMG"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "$BIN" "$APP/Contents/MacOS/tesela"
cp assets/branding/AppIcon.icns "$APP/Contents/Resources/AppIcon.icns"
sed "s/__VERSION__/$VERSION/g" assets/macos/Info.plist > "$APP/Contents/Info.plist"
printf 'APPL????' > "$APP/Contents/PkgInfo"

codesign --force --options runtime --timestamp=none --sign "${SIGN_IDENTITY:--}" "$APP"
codesign --verify --strict "$APP"

# The disk image: the app and a link to Applications to drag it onto.
STAGE=$(mktemp -d)
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Aplicaciones"
hdiutil create -quiet -volname "Tesela $VERSION" -srcfolder "$STAGE" -fs HFS+ -format UDZO -ov "$DMG"
rm -rf "$STAGE"

echo "Listo: $APP"
echo "       $DMG ($(du -h "$DMG" | cut -f1))"
