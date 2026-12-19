#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [cpp|rust] [OPTIONS]

Build the binaries of the C++ and Rust projects with their own build.sh scripts. Defaults to release mode.
Name a project to build only that one.

The options are passed to the build script of each project.
See cpp/build.sh --help and rust/build.sh --help for them.
Building both projects accepts only the options both scripts have, such as --verbose.
Use -c or --clean to delete the selected C++ CMake build directory before configuring.
Rust build artifacts are not cleaned. Use -l or --cli-only to build only the CLIs.

OPTIONS: All options are optional
    -h | --help
        Display these instructions.
        After a project name, display the instructions of that project's script.

    -d | --debug
        Build debug binaries in both projects, or in the named project.

    -l | --cli-only
        Build only the CLIs.

    -c | --clean
        Clean the selected C++ build directory before rebuilding.

    -v | --verbose
        Display commands being executed.
"

# Split the optional project name from the options passed on to the project scripts.
parse_arguments() {
    parse_project_arguments build.sh false "$@"
}

# Dispatch only after Bash has parsed the complete entry point.
build_projects() {
    parse_arguments "$@"
    run_project_scripts build.sh "${PROJECT_ARGUMENTS[@]}"
}

build_projects "$@"
