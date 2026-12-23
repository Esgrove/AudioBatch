#!/bin/bash
# Checks the Rust plugin targets without pulling the application's optional platform backends into its scope.
set -eo pipefail

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=plugins/image-control-rs/common.sh
source "$SCRIPT_DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Lint the crates of ImageControl RS, MS Control RS, and their shared code with strict Clippy warnings.
The default applies supported fixes. --check reports without applying fixes.

OPTIONS:
    -h | --help
        Display these instructions without invoking Cargo.

    -c | --check
        Check all plugin targets and features without fixes.
"
# Parses the options before running clippy.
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

# Runs clippy on the Rust plugin packages, applying its fixes unless --check is given.
lint_rust() {
    if [ "$CHECK" = true ]; then
        cargo clippy --manifest-path "$REPO_ROOT/Cargo.toml" "${RUST_PLUGIN_PACKAGES[@]}" --all-targets --all-features -- -D warnings
    else
        cargo clippy --manifest-path "$REPO_ROOT/Cargo.toml" --fix --allow-dirty "${RUST_PLUGIN_PACKAGES[@]}" --all-targets --all-features -- -D warnings
    fi
}

# Lints the Rust plugins.
lint_plugins() {
    parse_arguments "$@"
    cd "$SCRIPT_DIR"
    lint_rust
}

lint_plugins "$@"
