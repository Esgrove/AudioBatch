#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=rust/common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Build a Windows x64 Inno Setup installer for Rust AudioBatchRs (Windows 10+, x86-64-v3, static Visual C++ runtime).
Produces AudioBatchRs-<version>-x64-setup.exe in dist/windows/ by default, with these components:
  - AudioBatchRs Application (Program Files\\AudioBatchRs\\AudioBatchRs.exe and a Start Menu shortcut)
  - audiobatch-rs Command-Line Tool (Program Files\\AudioBatchRs\\bin\\audiobatch-rs.exe, added to PATH)
Setup installs for all users by default and offers an install for the current user only.
Requires Inno Setup 7 (winget install JRSoftware.InnoSetup.7), cargo-about, and jq.

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -o | --output-dir <dir>
        Directory for the generated installer. Defaults to dist/windows in the repository root.

    -c | --clean
        Run cargo clean on the dist profile of the Windows target before building.
        Cannot be used with --reuse or --no-build.

    -r | --reuse
        Accepted for consistency with the other packaging scripts. Cargo always reuses its build.

    -N | --no-build
        Package existing dist build artifacts without invoking Cargo.

    -s | --sign
        Sign the binaries, the setup, and the uninstaller with signtool.

    -v | --verbose
        Display commands being executed.

ENVIRONMENT:
    INNO_SETUP_COMPILER        Path of ISCC.exe from Inno Setup 7, when it is not in a standard location
    WINDOWS_SIGN_CERT_SHA1     Thumbprint of the code signing certificate in the certificate store
    WINDOWS_SIGN_PFX           Code signing certificate file, when not using WINDOWS_SIGN_CERT_SHA1
    WINDOWS_SIGN_PFX_PASSWORD  Password of WINDOWS_SIGN_PFX
    WINDOWS_TIMESTAMP_URL      RFC 3161 timestamp server (default: http://timestamp.digicert.com)
"

# The Windows target triple, which keeps the dist build apart from the native Release build.
DIST_TARGET="x86_64-pc-windows-msvc"

# Parses the shared Windows packaging options and resolves the absolute Cargo target directory.
parse_arguments() {
    parse_windows_package_arguments "$@"
    DIST_TARGET_ROOT="${CARGO_TARGET_DIR:-$REPO_ROOT/target}"
    case "$DIST_TARGET_ROOT" in
        /* | [A-Za-z]:*) ;;
        *) DIST_TARGET_ROOT="$PWD/$DIST_TARGET_ROOT" ;;
    esac
    DIST_TARGET_DIR="$DIST_TARGET_ROOT/$DIST_TARGET/dist"
}

# Build the GUI and the CLI with the x86-64-v3 baseline and the static Visual C++ runtime.
build_dist_binaries() {
    require_command cargo "Cargo not found in path. Maybe install rustup?"
    if [ "$CLEAN_BUILD_DIR" = true ]; then
        print_magenta "Cleaning the Rust dist build..."
        cargo clean --manifest-path "$REPO_ROOT/Cargo.toml" --profile dist --target "$DIST_TARGET" \
            --target-dir "$DIST_TARGET_ROOT"
    fi
    print_magenta "Building Rust AudioBatchRs dist profile (x86-64-v3, $DIST_TARGET, static runtime)..."
    # Encoded flags take precedence over the native CPU setting in .cargo/config.toml.
    # With an explicit target, they apply to the shipped binaries and not to build scripts.
    CARGO_ENCODED_RUSTFLAGS=$'-C\x1ftarget-cpu=x86-64-v3\x1f-C\x1ftarget-feature=+crt-static' \
        cargo build --manifest-path "$REPO_ROOT/Cargo.toml" --locked --profile dist --target "$DIST_TARGET" \
        --target-dir "$DIST_TARGET_ROOT" -p audiobatch-cli -p audiobatch-gui --bins
}

# Builds the distribution binaries and packages them into the Windows installer.
package_rust_windows() {
    parse_arguments "$@"
    require_inno_compiler
    require_rust_notice_tools
    if [ "$SIGN_INSTALLER" = true ]; then
        require_windows_signing
    fi

    if [ "$NO_BUILD" = false ]; then
        build_dist_binaries
    fi

    local gui_source="$DIST_TARGET_DIR/$GUI_BINARY_NAME.exe"
    local cli_source="$DIST_TARGET_DIR/$CLI_BINARY_NAME.exe"
    if [ ! -f "$gui_source" ]; then
        print_error_and_exit "Built GUI executable not found: $gui_source"
    fi
    if [ ! -f "$cli_source" ]; then
        print_error_and_exit "Built CLI executable not found: $cli_source"
    fi
    verify_static_crt "$gui_source" "$cli_source"

    local version
    version=$(get_workspace_version)

    local stage_dir
    stage_dir=$(mktemp -d "${TMPDIR:-/tmp}/audiobatch-rust-setup.XXXXXXXX")
    # Clean up the temporary staging directory on exit.
    # shellcheck disable=SC2064
    trap "rm -rf '$stage_dir'" EXIT

    mkdir -p "$stage_dir/completions"
    cp "$gui_source" "$stage_dir/$GUI_BINARY_NAME.exe"
    cp "$cli_source" "$stage_dir/$CLI_BINARY_NAME.exe"
    copy_third_party_licenses "$stage_dir/licenses"
    "$stage_dir/$CLI_BINARY_NAME.exe" completion powershell > "$stage_dir/completions/$CLI_BINARY_NAME.ps1"
    "$stage_dir/$CLI_BINARY_NAME.exe" completion bash > "$stage_dir/completions/$CLI_BINARY_NAME.bash"

    print_magenta "Compiling Windows installer for AudioBatchRs $version..."
    compile_windows_installer "$REPO_ROOT/installer/windows/AudioBatchRs.iss" "$stage_dir" "$version" "$OUTPUT_DIR" "$SIGN_INSTALLER"
    print_green "Created Windows installer: $OUTPUT_DIR/AudioBatchRs-${version}-x64-setup.exe"
}

package_rust_windows "$@"
