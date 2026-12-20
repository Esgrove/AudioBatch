#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [cpp|rust|image-control] [OPTIONS]

Build macOS .pkg distribution installers for C++ AudioBatch, Rust AudioBatchRs,
and the C++ ImageControl and MS Control plugins (Apple Silicon arm64, macOS 15.0+, fixed apple-m1 baseline).
Writes AudioBatch-<version>.pkg, AudioBatchRs-<version>.pkg, ImageControl-<version>.pkg,
and MSControl-<version>.pkg to dist/macos/.
Name cpp or rust to build only that installer, or image-control for only the plugin installers.

OPTIONS: All options are optional
    -h | --help
        Display these instructions.
        After a project name, display the instructions of that project's script.

    -o | --output-dir <dir>
        Directory for the generated .pkg files. Defaults to dist/macos in the repository root.

    -m | --target-cpu <cpu>
        Compatibility option. Only 'apple-m1' is accepted. Distribution always targets M1 and newer.

    -c | --clean
        Clean isolated dist CMake build directories before configuring.

    -r | --reuse
        Reuse existing dist CMake build directories.

    -N | --no-build
        Package existing dist artifacts without rebuilding.

    -s | --sign
        Sign payloads with Developer ID Application and .pkg files with Developer ID Installer.

    -z | --notarize
        Implies --sign, submits signed .pkg files to Apple's notary service, and staples tickets.

    -v | --verbose
        Display commands being executed.
"

# Split the optional project name from the options passed on to the project scripts.
parse_arguments() {
    parse_project_arguments package-macos.sh true "$@"
}

# Package the selected projects, then the plugins unless a single application was named.
package_projects() {
    parse_arguments "$@"
    if [ "$BASH_PLATFORM" != mac ]; then
        print_error_and_exit "macOS .pkg packaging is only supported on macOS."
    fi
    run_project_scripts package-macos.sh "${PROJECT_ARGUMENTS[@]}"
    if [ "$PROJECT_SCOPE" = cpp ] || [ "$PROJECT_SCOPE" = rust ]; then
        return
    fi
    print_magenta "Running plugins/package-macos.sh ${PROJECT_ARGUMENTS[*]}"
    "$REPO_ROOT/plugins/package-macos.sh" "${PROJECT_ARGUMENTS[@]}"
}

package_projects "$@"
