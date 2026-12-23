#!/bin/bash
# Formats the root-workspace Rust plugins, their scripts, and their prose.
set -eo pipefail

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=plugins/image-control-rs/common.sh
source "$SCRIPT_DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Format the crates of ImageControl RS, MS Control RS, and their shared code, the local shell scripts, and the prose.

OPTIONS:
    -h | --help
        Display these instructions without invoking formatters.

    -c | --check
        Check formatting without changing files.
"
# Parses the options before formatting any file.
parse_arguments() {
    CHECK=false
    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help)
                printf '%s\n' "$USAGE"
                exit 0
                ;;
            -c | --check) CHECK=true ;;
            *) print_error_and_exit "Unknown option: $1. See --help." ;;
        esac
        shift
    done
}

# Formats or checks the Rust plugin packages with cargo fmt.
format_rust() {
    if [ "$CHECK" = true ]; then
        cargo fmt --manifest-path "$REPO_ROOT/Cargo.toml" "${RUST_PLUGIN_PACKAGES[@]}" --check
    else
        cargo fmt --manifest-path "$REPO_ROOT/Cargo.toml" "${RUST_PLUGIN_PACKAGES[@]}"
    fi
}

# Formats or checks the scripts in this directory with shfmt when it is installed.
format_shell_scripts() {
    if command -v shfmt > /dev/null 2>&1; then
        if [ "$CHECK" = true ]; then
            shfmt --diff ./*.sh
        else
            shfmt --write ./*.sh
        fi
    fi
}

# Formats or checks the prose of the Rust plugins with slb when it is installed.
format_prose() {
    local paths=(crates ./*.toml ./*.md docs ../ms-control-rs ../shared-rs)
    if command -v slb > /dev/null 2>&1; then
        if [ "$CHECK" = true ]; then
            slb "${paths[@]}"
        else
            slb --fix "${paths[@]}"
        fi
    fi
}

# Checks only first-party AU sources, never fetched wrapper or SDK files.
format_audio_unit_sources() {
    local arguments=()
    if [ "$CHECK" = true ]; then arguments=(--dry-run --Werror); else arguments=(-i); fi
    # The Objective-C++ host sources are macOS only, and the shared C++ style does not cover Objective-C on Windows.
    if [ "$BASH_PLATFORM" = "mac" ] && command -v clang-format > /dev/null 2>&1; then
        clang-format "${arguments[@]}" --style=file au/tests/*.mm au/src/*.mm au/src/*.h au/include/*.h
    fi
    if command -v cmake-format > /dev/null 2>&1; then
        if [ "$CHECK" = true ]; then
            cmake-format --check au/CMakeLists.txt au/realtime.cmake
        else
            cmake-format --in-place au/CMakeLists.txt au/realtime.cmake
        fi
    fi
}

# Formats or checks every file type of the Rust plugins.
format_plugins() {
    parse_arguments "$@"
    cd "$SCRIPT_DIR"
    format_rust
    format_shell_scripts
    format_audio_unit_sources
    format_prose
}

format_plugins "$@"
