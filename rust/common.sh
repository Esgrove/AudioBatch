#!/bin/bash
set -eo pipefail

# The Rust application directory, with Cargo workspace configuration at its parent.
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
export REPO

# The root helpers define and export REPO_ROOT for all repository-level paths below.
# shellcheck source=common.sh
source "$(dirname "$REPO")/common.sh"

# The command line binary, which supports the completion subcommand.
CLI_BINARY_NAME="audiobatch-rs"
# The GUI binary, which has its own minimal argument parsing.
GUI_BINARY_NAME="AudioBatchRs"
# The macOS app bundle of the GUI, whose bundle id keeps it apart from the C++ AudioBatch.app.
GUI_APP_BUNDLE="$GUI_BINARY_NAME.app"
GUI_BUNDLE_ID="com.esgrove.audiobatch-rs"
CLI_BUNDLE_ID="com.esgrove.audiobatch-rs.cli"
export CLI_BINARY_NAME GUI_BINARY_NAME GUI_APP_BUNDLE GUI_BUNDLE_ID CLI_BUNDLE_ID

# Copy third-party notices into a distribution's license directory, including for CLI-only builds.
# The notices of the compiled crates need cargo-about and jq, which packaging requires up front.
# Local builds without them warn and copy only the notice of the code adapted from ebur128.
# The notices are generated once per script run and reused for every later destination.
copy_third_party_licenses() {
    local destination="$1"
    mkdir -p "$destination"
    cp "$REPO_ROOT/crates/core/licenses/ebur128.txt" "$destination/ebur128.txt"
    if ! has_rust_notice_tools; then
        print_yellow "cargo-about or jq not found, so $destination has only the ebur128 notice."
        print_yellow "Install cargo-about with: cargo install --locked cargo-about --features cli"
        return
    fi
    if [ -z "${RUST_THIRD_PARTY_NOTICES:-}" ]; then
        RUST_THIRD_PARTY_NOTICES=$(mktemp)
        write_rust_third_party_notices "$RUST_THIRD_PARTY_NOTICES"
    fi
    cp "$RUST_THIRD_PARTY_NOTICES" "$destination/$THIRD_PARTY_NOTICES_FILE"
}

# Writes the third-party notices of the Rust application and CLI to the given file.
write_rust_third_party_notices() {
    local output="$1"
    print_magenta "Generating third-party notices..."
    start_third_party_notices "$output" "AudioBatchRs"
    append_rust_crate_notices "$output" "$REPO_ROOT/crates/gui/Cargo.toml" "$REPO_ROOT/crates/cli/Cargo.toml"
    append_third_party_notice "$output" "ebur128 (MIT), adapted K-weighting and true peak code" \
        "$REPO_ROOT/crates/core/licenses/ebur128.txt"
    # rusqlite's bundled feature compiles the SQLite amalgamation into the binaries.
    append_third_party_statement "$output" "SQLite (public domain)" \
        "SQLite is in the public domain. See https://sqlite.org/copyright.html."
    append_roboto_font_notices "$output"
}

# Print the version from the [workspace.package] section of the workspace manifest
get_workspace_version() {
    awk -F'"' '/^\[workspace\.package\]/ { section = 1; next } /^\[/ { section = 0 } section && /^version/ { print $2; exit }' \
        "$REPO_ROOT/Cargo.toml"
}

# Compile the layered Icon Composer icon into Assets.car in the given resources directory.
# Like the C++ build, this needs actool from Xcode 26 or later, and returns 1 when it is not available.
compile_icon_composer_icon() {
    local icon="$1"
    local resources="$2"
    local actool_version
    actool_version=$(xcrun actool --version 2> /dev/null | awk -F'[<>]' '/short-bundle-version/ { getline; print $3; exit }')
    if [ -z "$actool_version" ] || [ "${actool_version%%.*}" -lt 26 ]; then
        print_yellow "actool from Xcode 26 or later not found, the app gets only the icns icon"
        return 1
    fi
    xcrun actool --compile "$resources" \
        --platform macosx \
        --minimum-deployment-target 15.0 \
        --output-partial-info-plist /dev/null \
        --app-icon "$(basename "$icon" .icon)" \
        "$icon" > /dev/null
}

# Create the macOS app bundle of the GUI from a built executable.
# It carries the same icons as the C++ app from the shared assets directory:
# the layered Icon Composer icon for macOS 26 and the icns file for older versions.
create_mac_app_bundle() {
    local executable="$1"
    local bundle="$2"
    local assets="$REPO_ROOT/assets"
    local contents="$bundle/Contents"
    local icon_name_entry=""

    rm -rf "${bundle:?}"
    mkdir -p "$contents/MacOS" "$contents/Resources"
    cp "$executable" "$contents/MacOS/$GUI_BINARY_NAME"
    if compile_icon_composer_icon "$assets/icon_mac.icon" "$contents/Resources"; then
        icon_name_entry="<key>CFBundleIconName</key>
    <string>icon_mac</string>"
    fi
    # Copied after actool, which writes its own icns file, so older systems show the designed fallback.
    cp "$assets/icon_mac.icns" "$contents/Resources/icon_mac.icns"
    copy_third_party_licenses "$contents/Resources/licenses"

    local version
    version=$(get_workspace_version)
    cat > "$contents/Info.plist" << EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleDisplayName</key>
    <string>$GUI_BINARY_NAME</string>
    <key>CFBundleExecutable</key>
    <string>$GUI_BINARY_NAME</string>
    <key>CFBundleIconFile</key>
    <string>icon_mac.icns</string>
    $icon_name_entry
    <key>CFBundleIdentifier</key>
    <string>$GUI_BUNDLE_ID</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>$GUI_BINARY_NAME</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$version</string>
    <key>CFBundleVersion</key>
    <string>$version</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.developer-tools</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF
    plutil -lint -s "$contents/Info.plist"
    printf "APPL????" > "$contents/PkgInfo"

    # Seal the complete bundle only after its icons, licenses, plist, and package information are final.
    sign_mac_app_bundle "$bundle"
}
