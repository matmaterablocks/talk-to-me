#!/bin/bash
# Builds "Talk To Me.app" and TalkToMe-Mac.dmg into mac/dist. Needs a Mac with Xcode 16 or later.
#
# Signing: with no settings the app is "ad hoc" signed, which runs, but macOS warns that it's from an
# unidentified developer and Accessibility has to be switched on again after each update. With an Apple
# Developer ID (Apple Developer Program, $99/year) set these and the app is signed and notarized, so it opens
# without warnings and keeps its permissions across updates:
#   MAC_CERT_P12_BASE64, MAC_CERT_PASSWORD  the "Developer ID Application" certificate, exported as .p12
#   APPLE_ID, APPLE_TEAM_ID, APPLE_APP_PASSWORD  for notarization (app-specific password from appleid.apple.com)
set -euo pipefail
cd "$(dirname "$0")/.."
# The Mac app has its own version (mac/VERSION): Windows releases don't bump it, so Mac users only hear
# about updates that change the Mac app.
VERSION="$(tr -d '[:space:]' < VERSION)"
APP="dist/Talk To Me.app"
rm -rf dist
mkdir -p dist

# Universal (Apple silicon + Intel): each architecture is built on its own and the two are joined with lipo
# (SwiftPM's multi-arch mode trips over WhisperKit's package). If the Intel build fails, Apple silicon only.
ARCHS="${ARCHS:-arm64 x86_64}"
BINS=()
for a in $ARCHS; do
    if swift build -c release --arch "$a" --product TalkToMe; then
        BIN_DIR="$(swift build -c release --arch "$a" --show-bin-path)"
        BINS+=("$BIN_DIR/TalkToMe")
    elif [ "$a" = arm64 ]; then
        exit 1
    else
        echo "::warning::The $a build failed; this build runs on Apple silicon only"
    fi
done
lipo -create "${BINS[@]}" -output dist/TalkToMe
lipo -info dist/TalkToMe

mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
mv dist/TalkToMe "$APP/Contents/MacOS/TalkToMe"
for b in "$BIN_DIR"/*.bundle; do
    [ -e "$b" ] && cp -R "$b" "$APP/Contents/Resources/"
done
sed "s/__VERSION__/$VERSION/g" packaging/Info.plist > "$APP/Contents/Info.plist"
cp packaging/AppIcon.icns "$APP/Contents/Resources/"
printf 'APPL????' > "$APP/Contents/PkgInfo"

IDENTITY="-"
if [ -n "${MAC_CERT_P12_BASE64:-}" ]; then
    KEYCHAIN="$RUNNER_TEMP/talktome.keychain-db"
    KCPASS="$(uuidgen)"
    echo "$MAC_CERT_P12_BASE64" | base64 --decode > "$RUNNER_TEMP/cert.p12"
    security create-keychain -p "$KCPASS" "$KEYCHAIN"
    security set-keychain-settings -lut 21600 "$KEYCHAIN"
    security unlock-keychain -p "$KCPASS" "$KEYCHAIN"
    security import "$RUNNER_TEMP/cert.p12" -P "$MAC_CERT_PASSWORD" -A -t cert -f pkcs12 -k "$KEYCHAIN"
    security set-key-partition-list -S apple-tool:,apple: -k "$KCPASS" "$KEYCHAIN" >/dev/null
    security list-keychains -d user -s "$KEYCHAIN" $(security list-keychains -d user | tr -d '"')
    IDENTITY="$(security find-identity -v -p codesigning "$KEYCHAIN" | awk -F'"' '/Developer ID Application/ {print $2; exit}')"
    echo "Signing with: $IDENTITY"
    codesign --force --options runtime --timestamp --entitlements packaging/TalkToMe.entitlements \
        --sign "$IDENTITY" "$APP"
else
    echo "::notice::No Developer ID certificate: ad hoc signing (macOS will warn on first open)"
    codesign --force --sign - --entitlements packaging/TalkToMe.entitlements "$APP"
fi
codesign --verify --strict --verbose=2 "$APP"

# Disk image: the app and a shortcut to Applications, so installing is one drag.
STAGE="dist/dmg"
mkdir -p "$STAGE"
cp -R "$APP" "$STAGE/"
ln -s /Applications "$STAGE/Applications"
hdiutil create -volname "Talk To Me" -srcfolder "$STAGE" -ov -format UDZO "dist/TalkToMe-Mac.dmg"
rm -rf "$STAGE"

if [ "$IDENTITY" != "-" ]; then
    codesign --force --timestamp --sign "$IDENTITY" dist/TalkToMe-Mac.dmg
    if [ -n "${APPLE_ID:-}" ] && [ -n "${APPLE_TEAM_ID:-}" ] && [ -n "${APPLE_APP_PASSWORD:-}" ]; then
        xcrun notarytool submit dist/TalkToMe-Mac.dmg --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" \
            --password "$APPLE_APP_PASSWORD" --wait
        xcrun stapler staple dist/TalkToMe-Mac.dmg
    else
        echo "::warning::Signed but not notarized (APPLE_ID / APPLE_TEAM_ID / APPLE_APP_PASSWORD not set)"
    fi
fi
echo "$VERSION" > dist/VERSION-mac
(cd dist && shasum -a 256 TalkToMe-Mac.dmg > TalkToMe-Mac.dmg.sha256)
ls -la dist
