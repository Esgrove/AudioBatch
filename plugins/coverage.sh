#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=plugins/common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [--lcov] [--open] [--verbose]

Build and run the ImageControl and MS Control unit tests with Clang source coverage on macOS.
Reports only cpp/image-control/src/, cpp/ms-control/src/, and cpp/plugin-shared/,
excluding JUCE, tests, and generated sources.
The isolated build/plugins-coverage/ workspace builds no AudioBatch application.
--lcov also writes coverage/lcov.info, and --open generates and opens coverage/html/.

OPTIONS:
    -h | --help       Display these instructions without building.
    -l | --lcov       Also write an LCOV report.
    -o | --open       Generate and open the HTML report.
    -v | --verbose    Display commands being executed."

# Parses the report options before any build work.
parse_arguments() {
    LCOV=false
    OPEN=false
    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help) print_usage_and_exit 0 ;;
            -l | --lcov) LCOV=true ;;
            -o | --open) OPEN=true ;;
            -v | --verbose) set -x ;;
            *) print_error_and_exit "Unknown option: $1" ;;
        esac
        shift
    done
}

# Resolves tools and builds only the isolated plugin coverage target.
prepare_coverage_build() {
    if [ "$BASH_PLATFORM" != "mac" ]; then
        print_error_and_exit "Plugin coverage requires macOS."
    fi
    require_command cmake
    require_command xcrun
    LLVM_PROFDATA=$(xcrun --find llvm-profdata)
    LLVM_COV=$(xcrun --find llvm-cov)
    BUILD_DIR="$REPO_ROOT/build/plugins-coverage"
    COVERAGE_DIR="$BUILD_DIR/coverage"
    TEST_BINARY="$BUILD_DIR/image-control/ImageControlTests"
    MS_CONTROL_TEST_BINARY="$BUILD_DIR/image-control/MSControlTests"
    PROFDATA="$COVERAGE_DIR/coverage.profdata"

    plugin_configure "$BUILD_DIR" Debug false ON -DIMAGE_CONTROL_COVERAGE=ON -DIMAGE_CONTROL_SANITIZE=
    cmake --build "$BUILD_DIR" --config Debug --target ImageControlTests MSControlTests
}

# Never merge stale data into a new measurement, including profiles from test discovery.
run_coverage_tests() {
    rm -rf "$COVERAGE_DIR/raw"
    mkdir -p "$COVERAGE_DIR/raw"
    TEST_STATUS=0
    LLVM_PROFILE_FILE="$COVERAGE_DIR/raw/%m-%p.profraw" plugin_run_tests "$BUILD_DIR" Debug || TEST_STATUS=$?
}

# Reports the explicit source allowlist before returning a failed test status.
report_coverage() {
    "$LLVM_PROFDATA" merge -sparse "$COVERAGE_DIR"/raw/*.profraw -o "$PROFDATA"

    # Pass an explicit source allowlist instead of relying on an exclusion regex that could admit application code.
    SOURCES=()
    while IFS= read -r -d '' source; do
        if [ -f "$REPO_ROOT/$source" ]; then
            SOURCES+=("$REPO_ROOT/$source")
        fi
    done < <(git -C "$REPO_ROOT" ls-files --cached --others --exclude-standard -z -- \
        'cpp/image-control/src/*.cpp' 'cpp/image-control/src/*.h' 'cpp/ms-control/src/*.cpp' 'cpp/ms-control/src/*.h' \
        'cpp/plugin-shared/*.cpp' 'cpp/plugin-shared/*.h' ':(exclude)cpp/plugin-shared/tests/*')
    if [ "${#SOURCES[@]}" -eq 0 ]; then
        print_error_and_exit "No plugin sources were found for the coverage report."
    fi
    # Both test executables contribute to one report, the second one as an additional object.
    local binaries=("$TEST_BINARY" -object "$MS_CONTROL_TEST_BINARY")
    "$LLVM_COV" report "${binaries[@]}" -instr-profile="$PROFDATA" "${SOURCES[@]}"
    if [ "$LCOV" = true ]; then
        "$LLVM_COV" export "${binaries[@]}" -instr-profile="$PROFDATA" -format=lcov "${SOURCES[@]}" > "$COVERAGE_DIR/lcov.info"
        print_green "LCOV report: $COVERAGE_DIR/lcov.info"
    fi
    if [ "$OPEN" = true ]; then
        "$LLVM_COV" show "${binaries[@]}" -instr-profile="$PROFDATA" -format=html -output-dir="$COVERAGE_DIR/html" "${SOURCES[@]}"
        open "$COVERAGE_DIR/html/index.html"
    fi
    if [ "$TEST_STATUS" -ne 0 ]; then
        print_error_and_exit "Plugin tests failed, so coverage is incomplete." "$TEST_STATUS"
    fi
    print_green "Plugin coverage run passed."
}

# Builds the instrumented tests, runs them, and reports their coverage.
measure_plugin_coverage() {
    parse_arguments "$@"
    prepare_coverage_build
    run_coverage_tests
    report_coverage
}

measure_plugin_coverage "$@"
