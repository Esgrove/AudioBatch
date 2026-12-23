#!/bin/bash
# Shares the plugin list, Cargo artifact selection,
# and direct packaged-format checks across the scripts of ImageControl RS and MS Control RS.

# shellcheck source=plugins/common.sh
source "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/common.sh"

# The Rust plugins in build order, as plugin key, Cargo package, product name, and Audio Unit subtype,
# separated by vertical bars.
RUST_PLUGIN_PRODUCTS=(
    "image-control|image-control-plugin-rs|ImageControl RS|Egir"
    "ms-control|ms-control-plugin-rs|MS Control RS|Emsr"
)

# The Cargo package arguments of every Rust plugin crate and the code that the plugins share.
RUST_PLUGIN_PACKAGES=(
    -p image-control-dsp -p image-control-plugin-rs
    -p ms-control-dsp -p ms-control-plugin-rs
    -p plugin-shared-dsp -p plugin-shared-framework -p plugin-shared-ui
)
export RUST_PLUGIN_PACKAGES

# The directory of the packaged formats under Cargo's target directory, which is bundled-debug for Debug.
RUST_PLUGIN_BUNDLES=bundled

# Sets RUST_PLUGIN_SELECTION to the RUST_PLUGIN_PRODUCTS entries that a --plugin value selects.
# shellcheck disable=SC2034
rust_plugin_select() {
    case "$1" in
        all) RUST_PLUGIN_SELECTION=("${RUST_PLUGIN_PRODUCTS[@]}") ;;
        image-control | imagecontrol) RUST_PLUGIN_SELECTION=("${RUST_PLUGIN_PRODUCTS[0]}") ;;
        ms-control | mscontrol) RUST_PLUGIN_SELECTION=("${RUST_PLUGIN_PRODUCTS[1]}") ;;
        *) print_error_and_exit "Unknown plugin '$1' in --plugin. Expected all, image-control, or ms-control." ;;
    esac
}

# Splits one RUST_PLUGIN_PRODUCTS entry into PRODUCT_KEY, PRODUCT_PACKAGE, PRODUCT_NAME, and PRODUCT_AU_SUBTYPE,
# and sets PRODUCT_VST3, PRODUCT_CLAP, and PRODUCT_AU to its packaged formats for the caller.
# Resolve the target directory first.
# shellcheck disable=SC2034
rust_plugin_read_product() {
    IFS='|' read -r PRODUCT_KEY PRODUCT_PACKAGE PRODUCT_NAME PRODUCT_AU_SUBTYPE <<< "$1"
    PRODUCT_VST3="$CARGO_TARGET_DIR/$RUST_PLUGIN_BUNDLES/$PRODUCT_NAME.vst3"
    PRODUCT_CLAP="$CARGO_TARGET_DIR/$RUST_PLUGIN_BUNDLES/$PRODUCT_NAME.clap"
    PRODUCT_AU="$CARGO_TARGET_DIR/$RUST_PLUGIN_BUNDLES/$PRODUCT_NAME.component"
}

# Resolves Cargo's target directory before changing the caller's working directory.
# Exporting an absolute path keeps nested Cargo commands and installer subprocesses on the same artifact root.
# This does not create directories or authorize an implicit installed-plugin search.
image_control_resolve_target_directory() {
    local directory="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
    case "$directory" in
        [a-zA-Z]:[\\/]*)
            require_command cygpath
            directory=$(cygpath -u "$directory")
            ;;
        /*) ;;
        *) directory="$PWD/$directory" ;;
    esac
    if [ "$BASH_PLATFORM" = windows ]; then
        require_command cygpath
        directory=$(cygpath -m "$directory")
    fi
    export CARGO_TARGET_DIR="$directory"
}

# Writes the third-party notices of one Rust plugin to the given file.
# The arguments are the output file, the plugin key, and the product name.
# The optional fourth one is the Audio Unit component's CMake build directory on macOS,
# whose fetched AudioUnitSDK source supplies its license file.
write_rust_plugin_third_party_notices() {
    local output="$1" key="$2" name="$3" au_build="${4:-}"
    start_third_party_notices "$output" "$name"
    append_rust_crate_notices "$output" "$REPO_ROOT/crates/$key/Cargo.toml"
    if [ -n "$au_build" ]; then
        local license
        license=$(find "$au_build/_deps/image_control_audio_unit_sdk-src" -maxdepth 1 -name 'LICENSE*' | head -n 1)
        [ -n "$license" ] || print_error_and_exit "License of AudioUnitSDK not found in $au_build/_deps"
        append_third_party_notice "$output" "AudioUnitSDK (Apache-2.0)" "$license"
    fi
    append_roboto_font_notices "$output"
}

# Writes the third-party notices of one Rust plugin and copies them into its bundles, before macOS signing seals those.
# The arguments are the plugin key, the product name, the Audio Unit build directory or nothing, and the packages.
# The Windows CLAP is a single file without a resources directory, so it carries no notices.
add_rust_plugin_notices() {
    local key="$1" name="$2" au_build="$3" notices artifact
    shift 3
    notices="$(dirname "$1")/$THIRD_PARTY_NOTICES_FILE"
    write_rust_plugin_third_party_notices "$notices" "$key" "$name" "$au_build"
    for artifact in "$@"; do
        if [ -d "$artifact/Contents" ]; then
            copy_third_party_notices_into_bundle "$notices" "$artifact"
        fi
    done
}

# Checks every format before testing or staging, including the single-file CLAP delivered on Windows.
image_control_check_bundles() {
    local vst3="$1" clap="$2" audio_unit="${3:-}"
    [ -d "$vst3/Contents" ] || print_error_and_exit "Built VST3 bundle is missing: $vst3. Build it with: cargo xtask build --scope plugins-rust"
    case "$BASH_PLATFORM" in
        mac)
            [ -d "$clap/Contents" ] || print_error_and_exit "Built CLAP bundle is missing: $clap. Build it with: cargo xtask build --scope plugins-rust"
            [ -d "$audio_unit/Contents" ] || print_error_and_exit "Built Audio Unit bundle is missing: $audio_unit. Build it with: cargo xtask build --scope plugins-rust"
            ;;
        windows)
            [ -f "$clap" ] && [ ! -L "$clap" ] || print_error_and_exit "Built CLAP file is missing: $clap. Build it with: cargo xtask build --scope plugins-rust"
            ;;
        *) print_error_and_exit "The Rust plugins support macOS and Windows." ;;
    esac
}

# Pinned clap-validator release 0.4.1, built into the repository's .deps directory when no other copy is supplied.
CLAP_VALIDATOR_REPOSITORY="https://github.com/free-audio/clap-validator"
CLAP_VALIDATOR_COMMIT="152b9823e992d782c5c1fd33bca0295478b919aa"

# Runs the native CLAP contract tier of ImageControl RS against the explicit package, never an installed-plugin search.
image_control_validate_clap() {
    local bundle="$1"
    shift
    IMAGE_CONTROL_CLAP_BUNDLE="$bundle" cargo test --manifest-path "$REPO_ROOT/Cargo.toml" \
        -p image-control-plugin-rs "$@" --all-features --test clap_contracts
}

# Validates the explicit CLAP package with clap-validator.
# Uses CLAP_VALIDATOR, then clap-validator from PATH, then the pinned build, which is installed on first use.
# A validator that cannot be found or built fails the command instead of skipping validation.
image_control_run_clap_validator() {
    local clap="$1" validator="${CLAP_VALIDATOR:-}" root="$REPO_ROOT/.deps/clap-validator"
    if [ -z "$validator" ] && command -v clap-validator > /dev/null 2>&1; then
        validator=$(command -v clap-validator)
    fi
    if [ -z "$validator" ]; then
        validator="$root/bin/clap-validator"
        if [ "$BASH_PLATFORM" = windows ]; then
            validator="$validator.exe"
        fi
        if [ ! -x "$validator" ] || ! grep -q "$CLAP_VALIDATOR_COMMIT" "$root/.crates.toml" 2> /dev/null; then
            print_magenta "Building the pinned clap-validator into $root"
            cargo install --locked --git "$CLAP_VALIDATOR_REPOSITORY" --rev "$CLAP_VALIDATOR_COMMIT" \
                --root "$root" clap-validator
        fi
    fi
    [ -x "$validator" ] || print_error_and_exit "clap-validator is missing or not executable: $validator"
    if [ "$BASH_PLATFORM" = windows ]; then
        clap=$(cygpath -w "$clap")
    fi
    print_magenta "Validating the CLAP with clap-validator"
    "$validator" validate --only-failed "$clap"
}

# Loads the exact Audio Unit bundle of ImageControl RS with a direct native host, without registration or auval.
# An explicit prebuilt host can be supplied for CI. Otherwise only the dedicated CMake host target is built.
image_control_validate_audio_unit() {
    local bundle="$1" profile="${2:-debug}" host="${IMAGE_CONTROL_AU_HOST:-}" directory architecture
    if [ -z "$host" ]; then
        require_command cmake
        architecture=$(uname -m)
        case "$architecture" in
            arm64 | aarch64) architecture=arm64 ;;
            x86_64) ;;
            *) print_error_and_exit "Unsupported native Audio Unit architecture: $architecture" ;;
        esac
        directory="${IMAGE_CONTROL_AU_BUILD_DIR:-$CARGO_TARGET_DIR/image-control-au/$architecture/$profile}"
        # The host loads the explicit packaged AU, so a preconfigured Release host also serves standalone Debug tests.
        if [ -z "${IMAGE_CONTROL_AU_BUILD_DIR:-}" ] && [ "$profile" = debug ] && [ ! -f "$directory/CMakeCache.txt" ]; then
            directory="$CARGO_TARGET_DIR/image-control-au/$architecture/release"
        fi
        [ -f "$directory/CMakeCache.txt" ] || print_error_and_exit "Audio Unit build tree is missing: $directory. Build it with: cargo xtask build --scope plugins-rust"
        cmake -S "$REPO_ROOT/crates/plugin-framework/au" -B "$directory" -DIMAGE_CONTROL_AU_BUILD_TESTS=ON
        cmake --build "$directory" --target ImageControlRSAUHost
        host="$directory/ImageControlRSAUHost"
    fi
    [ -x "$host" ] || print_error_and_exit "Native Audio Unit host is missing or not executable: $host"
    IMAGE_CONTROL_AU_BUNDLE="$bundle" "$host" --bundle "$bundle"
    if [ -n "${directory:-}" ]; then
        require_command uv
        uv run --script "$REPO_ROOT/crates/plugin-framework/au/tests/audit_upstream.py" \
            --source "$directory/_deps/image_control_audio_unit_sdk-src"
    fi
}
