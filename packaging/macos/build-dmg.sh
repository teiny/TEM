#!/usr/bin/env bash
# Build a Universal 2 disk image on macOS. CI uses an ad-hoc signature.
set -euo pipefail
export LC_ALL=C

fail() {
    printf 'TEM DMG: %s\n' "$*" >&2
    exit 1
}

if [[ $# -ne 6 ]]; then
    printf 'Usage: %s ARM64_EXECUTABLE X86_64_EXECUTABLE ICON_PNG OUT_DIR ARM64_NOTICES_DIR X86_64_NOTICES_DIR\n' "$0" >&2
    exit 2
fi
[[ $(uname -s) == Darwin ]] || fail 'Packaging requires macOS and Xcode command-line tools.'

arm64_executable=$1
x86_64_executable=$2
icon_png=$3
output_dir=$4
arm64_notices_dir=$5
x86_64_notices_dir=$6
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)
minimum_macos=15.0
signing_identity=${TEM_MACOS_SIGNING_IDENTITY:-}
notary_profile=${TEM_MACOS_NOTARY_PROFILE:-}
if [[ -n $signing_identity && -z $notary_profile || -z $signing_identity && -n $notary_profile ]]; then
    fail 'Set both TEM_MACOS_SIGNING_IDENTITY and TEM_MACOS_NOTARY_PROFILE for distribution signing.'
fi
version=$(sed -nE 's/^version[[:space:]]*=[[:space:]]*"([0-9]+\.[0-9]+\.[0-9]+)"[[:space:]]*$/\1/p' "$root/Cargo.toml")
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail 'Expected a numeric version in Cargo.toml.'

check_executable() {
    local executable=$1 architecture=$2
    [[ -s $executable && -f $executable ]] || fail "Missing executable: $executable"
    [[ $(xcrun lipo -archs "$executable") == "$architecture" ]] || fail "Expected a thin $architecture Mach-O: $executable"
}

check_notices() {
    local directory=$1 target=$2
    local notices="$directory/THIRD-PARTY-NOTICES.txt"
    [[ -s $notices && -s $directory/THIRD-PARTY.csv ]] || fail "Missing third-party notices for $target."
    local header summary
    header=$(sed -n '1p' "$notices" | tr -d '\r')
    summary=$(sed -n '4p' "$notices" | tr -d '\r')
    [[ $header == "TEM $version - Third-party notices for $target" && $summary == *'Packages missing license text  0' ]] ||
        fail "Regenerate complete TEM $version third-party notices for $target."
}

check_executable "$arm64_executable" arm64
check_executable "$x86_64_executable" x86_64
check_notices "$arm64_notices_dir" aarch64-apple-darwin
check_notices "$x86_64_notices_dir" x86_64-apple-darwin
[[ -s $icon_png && -f $icon_png ]] || fail "Missing icon: $icon_png"
icon_dimensions=$(sips -g pixelWidth -g pixelHeight "$icon_png" | awk '/^[[:space:]]*pixel(Width|Height):/ { print $2 }')
[[ $icon_dimensions == $'1024\n1024' ]] || fail 'Expected a 1024×1024 icon from the TEM build.'

mkdir -p -- "$output_dir"
output_dir=$(cd "$output_dir" && pwd -P)
staging=$(mktemp -d "$output_dir/.tem-dmg.XXXXXXXX")
trap 'rm -rf -- "$staging"' EXIT

image_root="$staging/image"
app="$image_root/TEM.app"
contents="$app/Contents"
resources="$contents/Resources"
iconset="$staging/TEM.iconset"
arm64_licenses="$resources/Licenses/arm64"
x86_64_licenses="$resources/Licenses/x86_64"
mkdir -p "$contents/MacOS" "$arm64_licenses" "$x86_64_licenses" "$iconset"

universal_executable="$contents/MacOS/tem"
xcrun lipo -create "$arm64_executable" "$x86_64_executable" -output "$universal_executable"
archs=$(xcrun lipo -archs "$universal_executable")
case "$(echo "$archs" | xargs)" in
    "arm64 x86_64"|"x86_64 arm64") ;;
    *) fail "Expected a Universal 2 executable, got: $archs" ;;
esac
for architecture in arm64 x86_64; do
    build_version=$(xcrun vtool -arch "$architecture" -show-build "$universal_executable")
    platform=$(awk '$1 == "platform" { print $2 }' <<<"$build_version")
    minimum=$(awk '$1 == "minos" { print $2 }' <<<"$build_version")
    [[ $platform == MACOS && ( $minimum == "$minimum_macos" || $minimum == "$minimum_macos.0" ) ]] ||
        fail "Expected $architecture with MACOSX_DEPLOYMENT_TARGET=$minimum_macos."
done
chmod 755 "$universal_executable"

for size in 16 32 128 256 512; do
    pixel_size=$((size * 2))
    sips -z "$size" "$size" "$icon_png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
    sips -z "$pixel_size" "$pixel_size" "$icon_png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$resources/TEM.icns"
cp "$root/LICENSE" "$resources/Licenses/LICENSE"
cp "$arm64_notices_dir/THIRD-PARTY-NOTICES.txt" "$arm64_notices_dir/THIRD-PARTY.csv" "$arm64_licenses/"
cp "$x86_64_notices_dir/THIRD-PARTY-NOTICES.txt" "$x86_64_notices_dir/THIRD-PARTY.csv" "$x86_64_licenses/"

cat >"$contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>TEM</string>
    <key>CFBundleDisplayName</key><string>TEM</string>
    <key>CFBundleIdentifier</key><string>io.github.teiny.tem</string>
    <key>CFBundleExecutable</key><string>tem</string>
    <key>CFBundleIconFile</key><string>TEM.icns</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>$minimum_macos</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
EOF
plutil -lint "$contents/Info.plist" >/dev/null

if [[ -n $signing_identity ]]; then
    codesign --force --options runtime --timestamp --sign "$signing_identity" "$app"
    signature=$(codesign --display --verbose=2 "$app" 2>&1)
    if ! grep -q '^Authority=Developer ID Application:' <<<"$signature"; then
        fail 'Use an Apple Developer ID Application certificate for distribution.'
    fi
else
    codesign --force --sign - "$app"
fi
codesign --verify --strict --all-architectures "$app"
ln -s /Applications "$image_root/Applications"

package="TEM-$version-macos-universal.dmg"
image="$staging/$package"
hdiutil create -quiet -fs HFS+ -format UDZO -volname TEM -srcfolder "$image_root" "$image"
if [[ -n $signing_identity ]]; then
    codesign --timestamp --sign "$signing_identity" "$image"
    report="$staging/notarization.json"
    xcrun notarytool submit "$image" --keychain-profile "$notary_profile" --wait --output-format json >"$report"
    if [[ $(plutil -extract status raw -o - "$report") != Accepted ]]; then
        cat "$report" >&2
        fail 'Apple did not accept the disk image for notarization.'
    fi
    xcrun stapler staple "$image"
    xcrun stapler validate "$image"
    codesign --verify "$image"
fi
hdiutil verify -quiet "$image"
mv -f "$image" "$output_dir/$package"
printf '%s\n' "$output_dir/$package"
