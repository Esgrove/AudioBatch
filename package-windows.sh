#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [cpp|rust|image-control] [OPTIONS]

Build Windows x64 Inno Setup installers for C++ AudioBatch, Rust AudioBatchRs,
and the C++ ImageControl and MS Control plugins (Windows 10+, AVX2 baseline, static Visual C++ runtime).
Writes AudioBatch-<version>-x64-setup.exe, AudioBatchRs-<version>-x64-setup.exe,
ImageControl-<version>-x64-setup.exe, and MSControl-<version>-x64-setup.exe to dist/windows/.
Name cpp or rust to build only that installer, or image-control for only the plugin installers.
Requires Inno Setup 7: winget install JRSoftware.InnoSetup.7

OPTIONS: All options are optional
    -h | --help
        Display these instructions.
        After a project name, display the instructions of that project's script.

    -o | --output-dir <dir>
        Directory for the generated installers. Defaults to dist/windows in the repository root.

    -c | --clean
        Clean the isolated dist build directories before configuring.

    -r | --reuse
        Reuse the existing dist build directories without configuring them again.

    -N | --no-build
        Package existing dist artifacts without rebuilding.

    -s | --sign
        Sign the binaries, setups, and uninstallers with signtool.

    -v | --verbose
        Display commands being executed.
"

# Split the optional project name from the options passed on to the project scripts.
parse_arguments() {
    parse_project_arguments package-windows.sh true "$@"
}

# Package the selected projects, then the plugins unless a single application was named.
package_projects() {
    parse_arguments "$@"
    if [ "$BASH_PLATFORM" != windows ]; then
        print_error_and_exit "Windows installer packaging is only supported on Windows."
    fi
    run_project_scripts package-windows.sh "${PROJECT_ARGUMENTS[@]}"
    if [ "$PROJECT_SCOPE" = cpp ] || [ "$PROJECT_SCOPE" = rust ]; then
        return
    fi
    print_magenta "Running plugins/package-windows.sh ${PROJECT_ARGUMENTS[*]}"
    "$REPO_ROOT/plugins/package-windows.sh" "${PROJECT_ARGUMENTS[@]}"
}

package_projects "$@"
