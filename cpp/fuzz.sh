#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=cpp/common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Build the macOS libFuzzer harnesses, replay the committed corpus, and fuzz each harness.
Fuzzing passes each harness its dictionary from audiobatch/tests/fuzz/dictionaries/, shared with the Rust targets.
New inputs go to fuzz-scratch/ or the --corpus directory, and crashing inputs go to fuzz-artifacts/.
The committed corpus is never modified. Requires Homebrew LLVM and Ninja.
A failing harness does not stop the others, and the run exits nonzero with the list of failed harnesses.

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -B | --build-only
        Configure and build the harnesses without running them.

    -N | --no-build
        Use existing harnesses without configuring or building.
        Cannot be combined with --build-only.

    -r | --replay
        Only replay the committed corpus.

    -f | --fuzz
        Only fuzz, without a separate corpus replay.
        Cannot be combined with --replay.

    -s | --seconds <count>
        Fuzz each harness for this many seconds. Defaults to 60.

    -j | --jobs <count>
        Fuzz each harness with this many libFuzzer fork-mode jobs. Defaults to 1.
        Fork mode still stops at the first crash, timeout, or out-of-memory input.

    -C | --corpus <directory>
        Keep new inputs in this persistent, uncommitted directory, one subdirectory per harness,
        instead of fuzz-scratch/.

    -m | --minimize
        Fuzz into a temporary directory, then merge only the new inputs that add coverage
        into the scratch or --corpus directory.

    -v | --verbose
        Display commands being executed.
"

# Validates modes and duration before building or modifying the scratch corpus.
parse_arguments() {
    BUILD_ONLY=false
    NO_BUILD=false
    MODE=all
    SECONDS_PER_HARNESS=60
    JOBS=1
    CORPUS_ROOT=""
    MINIMIZE=false
    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help)
                print_usage_and_exit 0
                ;;
            -B | --build-only)
                BUILD_ONLY=true
                ;;
            -N | --no-build)
                NO_BUILD=true
                ;;
            -r | --replay | -f | --fuzz)
                case "$1" in
                    -r | --replay) SELECTED_MODE=replay ;;
                    -f | --fuzz) SELECTED_MODE=fuzz ;;
                esac
                if [ "$MODE" != all ] && [ "$MODE" != "$SELECTED_MODE" ]; then
                    print_error_and_exit "--replay and --fuzz cannot be used together."
                fi
                MODE="$SELECTED_MODE"
                ;;
            -s | --seconds)
                if [ $# -lt 2 ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                SECONDS_PER_HARNESS="$2"
                shift
                ;;
            -j | --jobs)
                if [ $# -lt 2 ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                JOBS="$2"
                shift
                ;;
            -C | --corpus)
                if [ $# -lt 2 ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                CORPUS_ROOT="$2"
                shift
                ;;
            -m | --minimize)
                MINIMIZE=true
                ;;
            -v | --verbose)
                set -x
                ;;
            *)
                print_error "Unknown option: $1"
                print_usage_and_exit
                ;;
        esac
        shift
    done

    if [ "$BUILD_ONLY" = true ] && [ "$NO_BUILD" = true ]; then
        print_error_and_exit "--build-only and --no-build cannot be used together."
    fi
    require_positive_integer --seconds "$SECONDS_PER_HARNESS"
    require_positive_integer --jobs "$JOBS"
    if [ "$BASH_PLATFORM" != mac ]; then
        print_error_and_exit "The fuzz harnesses are only supported on macOS."
    fi
    if [ -n "$CORPUS_ROOT" ]; then
        mkdir -p "$CORPUS_ROOT"
        CORPUS_ROOT=$(cd "$CORPUS_ROOT" && pwd)
    fi
}

# Configures and builds the harnesses with the app-macos-fuzz preset unless --no-build was given.
build_harnesses() {
    cd "$REPO"
    BUILD_DIR="$REPO_ROOT/build/app-fuzz"
    if [ "$NO_BUILD" != true ]; then
        print_magenta "Building fuzz harnesses..."
        cmake --preset app-macos-fuzz
        cmake --build --preset app-macos-fuzz
    fi
}

# Replays the committed corpus through CTest and fuzzes each harness,
# recording failures in FAILED_FUZZ_RUNS so the remaining harnesses still run.
run_harnesses() {
    FUZZ_REPLAY_OPTIONS=()
    FAILED_FUZZ_RUNS=()
    set_fuzz_job_options "$JOBS"
    if [ "$MODE" != fuzz ]; then
        print_magenta "Replaying the committed fuzz corpus..."
        if ! ctest --test-dir "$BUILD_DIR" --output-on-failure --no-tests=error; then
            FAILED_FUZZ_RUNS+=("corpus replay")
        fi
    fi
    if [ "$MODE" != replay ]; then
        mkdir -p fuzz-artifacts
        for harness in SeratoTagFuzzer CliArgumentsFuzzer; do
            fuzz_harness "$harness"
        done
    fi
    finish_fuzz_runs
}

# Fuzzes one harness, adding new inputs to its scratch or persistent corpus directory.
# libFuzzer adds new inputs only to the first directory, so the committed seeds stay unchanged.
# With --minimize, the new inputs go to a temporary directory first,
# and only those that add coverage are merged into the corpus directory.
fuzz_harness() {
    local harness="$1"
    local fuzzer="$BUILD_DIR/audiobatch/${harness}_artefacts/RelWithDebInfo/$harness"
    local corpus_directory="fuzz-scratch/$harness"
    if [ -n "$CORPUS_ROOT" ]; then
        corpus_directory="$CORPUS_ROOT/$harness"
    fi
    mkdir -p "$corpus_directory"
    # The dictionaries are shared with the Rust targets of the same input layout.
    local dictionary=()
    if [ -f "audiobatch/tests/fuzz/dictionaries/$harness.dict" ]; then
        dictionary=("-dict=audiobatch/tests/fuzz/dictionaries/$harness.dict")
    fi
    local output_directory="$corpus_directory"
    local input_directories=("audiobatch/tests/fuzz/corpus/$harness")
    if [ "$MINIMIZE" = true ]; then
        mkdir -p fuzz-scratch
        output_directory=$(mktemp -d "fuzz-scratch/$harness-new.XXXXXX")
        input_directories=("$corpus_directory" "audiobatch/tests/fuzz/corpus/$harness")
    fi
    print_magenta "Fuzzing $harness for $SECONDS_PER_HARNESS seconds with $JOBS job(s)..."
    run_fuzz_command "$harness" "fuzz-artifacts/logs/$harness-fuzz.log" "$fuzzer" \
        "${dictionary[@]}" "${FUZZ_JOB_OPTIONS[@]}" -max_total_time="$SECONDS_PER_HARNESS" \
        -artifact_prefix="fuzz-artifacts/$harness-" "$output_directory" "${input_directories[@]}"
    if [ "$MINIMIZE" = true ]; then
        print_magenta "Merging the new inputs of $harness into $corpus_directory..."
        run_fuzz_command "$harness merge" "fuzz-artifacts/logs/$harness-merge.log" "$fuzzer" \
            -merge=1 -artifact_prefix="fuzz-artifacts/$harness-" "$corpus_directory" "$output_directory"
        rm -rf "$output_directory"
    fi
}

# Parses the arguments, builds the harnesses, and runs them unless only building.
fuzz_project() {
    parse_arguments "$@"
    build_harnesses
    if [ "$BUILD_ONLY" = true ]; then
        return 0
    fi
    run_harnesses
}

fuzz_project "$@"
