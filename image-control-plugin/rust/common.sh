#!/bin/bash
# Shares Cargo artifact selection and direct packaged-format checks across Rust ImageControl entry points.

# shellcheck source=image-control-plugin/common.sh
source "$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/common.sh"

# Resolves Cargo's target directory before changing the caller's working directory.
# Exporting an absolute path keeps nested Cargo commands and installer subprocesses on the same artifact root.
# This does not create directories or authorize an implicit installed-plugin search.
image_control_resolve_target_directory() {
    local directory="${CARGO_TARGET_DIR:-$REPO_ROOT/rust/target}"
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

# Writes the third-party notices of the Rust ImageControl plugin to the given file.
# The second argument is the Audio Unit wrapper's CMake build directory on macOS,
# whose fetched CLAP SDK, AudioUnitSDK, and clap-wrapper sources supply their license files.
write_image_control_rs_third_party_notices() {
    local output="$1" au_build="${2:-}"
    start_third_party_notices "$output" "ImageControl RS"
    append_rust_crate_notices "$output" "$REPO/rust/crates/plugin/Cargo.toml"
    if [ -n "$au_build" ]; then
        local name title license
        for name in clap:"CLAP SDK (MIT)" audio_unit_sdk:"AudioUnitSDK (Apache-2.0)" clap_wrapper:"clap-wrapper (MIT)"; do
            title="${name#*:}"
            license=$(find "$au_build/_deps/image_control_${name%%:*}-src" -maxdepth 1 -name 'LICENSE*' | head -n 1)
            [ -n "$license" ] || print_error_and_exit "License of $title not found in $au_build/_deps"
            append_third_party_notice "$output" "$title" "$license"
        done
    fi
    append_roboto_font_notices "$output"
}

# Checks every format before testing or staging, including the single-file CLAP delivered on Windows.
image_control_check_bundles() {
    local vst3="$1" clap="$2" audio_unit="${3:-}"
    [ -d "$vst3/Contents" ] || print_error_and_exit "Built VST3 bundle is missing: $vst3. Run build.sh first."
    case "$BASH_PLATFORM" in
        mac)
            [ -d "$clap/Contents" ] || print_error_and_exit "Built CLAP bundle is missing: $clap. Run build.sh first."
            [ -d "$audio_unit/Contents" ] || print_error_and_exit "Built Audio Unit bundle is missing: $audio_unit. Run build.sh first."
            ;;
        windows)
            [ -f "$clap" ] && [ ! -L "$clap" ] || print_error_and_exit "Built CLAP file is missing: $clap. Run build.sh first."
            ;;
        *) print_error_and_exit "Rust ImageControl supports macOS and Windows." ;;
    esac
}

# Pinned clap-validator release 0.4.1, built into the repository's .deps directory when no other copy is supplied.
CLAP_VALIDATOR_REPOSITORY="https://github.com/free-audio/clap-validator"
CLAP_VALIDATOR_COMMIT="152b9823e992d782c5c1fd33bca0295478b919aa"

# Runs the native CLAP contract tier against the explicit package, never an installed-plugin search.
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

# Loads the exact Audio Unit bundle with a direct native host, without registration or auval.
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
        [ -f "$directory/CMakeCache.txt" ] || print_error_and_exit "Audio Unit build tree is missing: $directory. Run build.sh first."
        cmake -S "$REPO/rust/au" -B "$directory" -DIMAGE_CONTROL_AU_BUILD_TESTS=ON
        cmake --build "$directory" --target ImageControlRSAUHost
        host="$directory/ImageControlRSAUHost"
    fi
    [ -x "$host" ] || print_error_and_exit "Native Audio Unit host is missing or not executable: $host"
    IMAGE_CONTROL_AU_BUNDLE="$bundle" "$host" --bundle "$bundle"
    if [ -n "${directory:-}" ]; then
        require_command uv
        uv run --script "$SCRIPT_DIR/au/tests/audit_upstream.py" \
            --source "$directory/_deps/image_control_clap_wrapper-src"
    fi
}
