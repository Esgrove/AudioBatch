#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [cpp|rust|audiobatch|plugins|plugins-cpp|plugins-rust] [OPTIONS]

Build and install the CLIs, GUIs, and shell completions of the C++ and Rust applications, and all plugins.
Name cpp or rust to install only that application, audiobatch for both, or plugins for both versions of the plugins.

This installs the audiobatch-xtask task runner of this checkout with Cargo when it is missing or outdated,
and runs its install command, which has more options. See: cargo xtask install --help

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -l | --cli-only
        Install only the CLIs of the applications.

    -a | --app-only
        Install only the GUIs of the applications.

    -c | --clean
        Delete the selected C++ build directories before rebuilding. Rust build artifacts are not cleaned.

    -d | --debug
        Install Debug builds of the plugins.

    -V | --validate
        Validate the installed plugins.

    -z | --notarize
        Sign the GUIs and the C++ plugins with a Developer ID and notarize them (macOS only).
        CLIs are notarized only in the distribution packages.

    -v | --verbose
        Display commands being executed.

    Any other option is passed on to cargo xtask install.
"

# Translates the options, which differ for --debug because -d prints the commands of a task runner without running them.
parse_arguments() {
    INSTALL_ARGUMENTS=()
    case "${1:-}" in
        cpp | rust | audiobatch | plugins | plugins-cpp | plugins-rust | image-control)
            INSTALL_ARGUMENTS=(--scope "$1")
            shift
            ;;
    esac
    local argument
    for argument in "$@"; do
        case "$argument" in
            -h | --help) print_usage_and_exit 0 ;;
            -d) INSTALL_ARGUMENTS+=(--debug) ;;
            *) INSTALL_ARGUMENTS+=("$argument") ;;
        esac
    done
}

# Installs only after Bash has parsed the complete entry point.
install_projects() {
    parse_arguments "$@"
    install_xtask
    run_xtask install "${INSTALL_ARGUMENTS[@]}"
}

install_projects "$@"
