#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [cpp|rust|audiobatch|plugins|plugins-cpp|plugins-rust] [OPTIONS]

Build the Windows installers of the C++ and Rust applications and of all plugins with Inno Setup 7
(x64 with AVX2).
Name cpp or rust to package only that application, audiobatch for both, or plugins for both versions of the plugins.

This installs the audiobatch-xtask task runner of this checkout with Cargo when it is missing or outdated,
and runs its package command, which has more options. See: cargo xtask package --help

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -o | --output-dir <dir>
        Directory for the installers. Defaults to dist/windows in the repository root,
        where relative paths start.

    -p | --plugin <name>
        Plugin to package: 'all' (default), 'image-control', or 'ms-control'.

    -F | --formats <format>
        Plugin formats to include: 'all' (default), 'vst3', or 'clap' for the Rust plugins.

    -c | --clean
        Delete the distribution builds first.

    -N | --no-build
        Package the existing distribution builds.

    -s | --sign
        Sign the binaries and the installers with an Authenticode certificate.

    -v | --verbose
        Display commands being executed.

    Any other option is passed on to cargo xtask package.
"

# Packages only after Bash has parsed the complete entry point.
package_projects() {
    parse_package_arguments "$@"
    if [ "$BASH_PLATFORM" != windows ]; then
        print_error_and_exit "The Inno Setup installers require Windows. Use package-macos.sh on macOS."
    fi
    install_xtask
    run_xtask package "${PACKAGE_ARGUMENTS[@]}"
}

package_projects "$@"
