#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [cpp|rust|plugins] [OPTIONS]

Build the C++ and Rust applications in Release, without installing them.
Name cpp or rust to build only that application, or plugins to build both versions of the plugins.
The executables are copied into cpp/ and rust/.

This installs the audiobatch-xtask task runner of this checkout with Cargo when it is missing or outdated,
and runs its build command, which has more options. See: cargo xtask build --help

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -d | --debug
        Build debug binaries.

    -l | --cli-only
        Build only the CLIs.

    -c | --clean
        Delete the selected C++ build directories before rebuilding. Rust build artifacts are not cleaned.

    -v | --verbose
        Display commands being executed.

    Any other option is passed on to cargo xtask build.
"

# Translates the options, which differ for --debug because -d prints the commands of a task runner without running them.
parse_arguments() {
    BUILD_ARGUMENTS=()
    case "${1:-}" in
        cpp | rust | plugins | image-control)
            BUILD_ARGUMENTS=(--scope "$1")
            shift
            ;;
    esac
    local argument
    for argument in "$@"; do
        case "$argument" in
            -h | --help) print_usage_and_exit 0 ;;
            -d) BUILD_ARGUMENTS+=(--debug) ;;
            *) BUILD_ARGUMENTS+=("$argument") ;;
        esac
    done
}

# Builds only after Bash has parsed the complete entry point.
build_projects() {
    parse_arguments "$@"
    install_xtask
    run_xtask build "${BUILD_ARGUMENTS[@]}"
}

build_projects "$@"
