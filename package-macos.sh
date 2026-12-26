#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [cpp|rust|audiobatch|plugins|plugins-cpp|plugins-rust] [OPTIONS]

Build the macOS .pkg installers of the C++ and Rust applications and of all plugins
(Apple Silicon, macOS 15 or newer).
Name cpp or rust to package only that application, audiobatch for both, or plugins for both versions of the plugins.

This installs the audiobatch-xtask task runner of this checkout with Cargo when it is missing or outdated,
and runs its package command, which has more options. See: cargo xtask package --help

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -o | --output-dir <dir>
        Directory for the installers. Defaults to dist/macos in the repository root,
        where relative paths start.

    -p | --plugin <name>
        Plugin to package: 'all' (default), 'image-control', or 'ms-control'.

    -F | --formats <format>
        Plugin formats to include: 'all' (default), 'vst3', 'au', or 'clap' for the Rust plugins.

    -c | --clean
        Delete the distribution builds first.

    -N | --no-build
        Package the existing distribution builds.

    -s | --sign
        Sign the payloads and the installers with a Developer ID.

    -z | --notarize
        Implies --sign, submits each installer to Apple's notary service while the others still build,
        and staples the tickets at the end.

    -v | --verbose
        Display commands being executed.

    Any other option is passed on to cargo xtask package.
"

# Packages only after Bash has parsed the complete entry point.
package_projects() {
    parse_package_arguments "$@"
    if [ "$BASH_PLATFORM" != mac ]; then
        print_error_and_exit "The .pkg installers require macOS. Use package-windows.sh on Windows."
    fi
    install_xtask
    run_xtask package "${PACKAGE_ARGUMENTS[@]}"
}

package_projects "$@"
