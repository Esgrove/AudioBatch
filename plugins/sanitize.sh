#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=plugins/common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [--thread | --realtime | --fuzz [--seconds <count>]] [--verbose]

Build and run the ImageControl and MS Control unit tests on macOS under AddressSanitizer and UndefinedBehaviorSanitizer.
Use --thread for a separate ThreadSanitizer build.
All sanitizer builds use RelWithDebInfo for optimizations and debug symbols.
Use --realtime for callback-only RealtimeSanitizer probes of both plugins with Homebrew LLVM,
including the built ImageControl VST3.
Use --fuzz to build the libFuzzer harnesses of the state codecs of ImageControl and MS Control
and of their shared theme preference file
with Homebrew LLVM, ASan, and UBSan, replay their committed corpora, and fuzz each for a bounded time.
Each configuration uses its own build/plugins-asan/, build/plugins-tsan/, build/plugins-rtsan/,
or build/plugins-fuzz/ workspace.
Fuzzing keeps new inputs in build/plugins-fuzz/fuzz-corpus/
and crashing inputs in build/plugins-fuzz/fuzz-artifacts/, so the committed corpora are never modified.
No application target or installed plugin is built or modified.

OPTIONS:
    -h | --help             Display these instructions without building.
    -t | --thread           Run ThreadSanitizer instead of address/undefined checks.
    -R | --realtime         Run the separate RealtimeSanitizer callback checks.
    -f | --fuzz             Build, replay, and fuzz the libFuzzer harnesses.
    -s | --seconds <count>  Fuzz for this many seconds with --fuzz. Defaults to 60.
    -v | --verbose          Display commands being executed."

# Selects one sanitizer configuration, rejecting combinations that need separate builds.
select_configuration() {
    if [ "$SANITIZERS" != "address,undefined" ] && [ "$SANITIZERS" != "$1" ]; then
        print_error_and_exit "--thread, --realtime, and --fuzz require separate builds."
    fi
    SANITIZERS="$1"
    PRESET="$2"
}

# Validates the options before building anything.
parse_arguments() {
    SANITIZERS="address,undefined"
    PRESET="plugins-macos-asan"
    FUZZ_SECONDS=60
    SECONDS_GIVEN=false
    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help) print_usage_and_exit 0 ;;
            -t | --thread) select_configuration thread plugins-macos-tsan ;;
            -R | --realtime) select_configuration realtime plugins-macos-rtsan ;;
            -f | --fuzz) select_configuration fuzz plugins-macos-fuzz ;;
            -s | --seconds)
                if [ $# -lt 2 ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                FUZZ_SECONDS="$2"
                SECONDS_GIVEN=true
                shift
                ;;
            -v | --verbose) set -x ;;
            *) print_error_and_exit "Unknown option: $1" ;;
        esac
        shift
    done
    require_positive_integer --seconds "$FUZZ_SECONDS"
    if [ "$SECONDS_GIVEN" = true ] && [ "$SANITIZERS" != fuzz ]; then
        print_error_and_exit "--seconds requires --fuzz."
    fi
}

# Fuzzes each harness from its committed corpus, adding new inputs only to its uncommitted build-tree corpus.
# libFuzzer writes new inputs to the first corpus directory only.
fuzz_state_codecs() {
    local build_directory="$REPO_ROOT/build/plugins-fuzz"
    local corpus_directory="$build_directory/fuzz-corpus"
    local artifact_directory="$build_directory/fuzz-artifacts"
    mkdir -p "$corpus_directory/SoundStateFuzzer" "$corpus_directory/MSControlStateFuzzer" \
        "$corpus_directory/ThemePreferenceFuzzer" "$artifact_directory"
    FUZZ_REPLAY_OPTIONS=()
    FAILED_FUZZ_RUNS=()
    print_magenta "Fuzzing SoundStateFuzzer for $FUZZ_SECONDS seconds"
    run_fuzz_command SoundStateFuzzer "$artifact_directory/fuzz.log" "$build_directory/image-control/SoundStateFuzzer" \
        -dict="$REPO_ROOT/cpp/image-control/tests/fuzz/SoundStateFuzzer.dict" -max_total_time="$FUZZ_SECONDS" \
        -artifact_prefix="$artifact_directory/" "$corpus_directory/SoundStateFuzzer" \
        "$REPO_ROOT/cpp/image-control/tests/fuzz/corpus/SoundStateFuzzer"
    print_magenta "Fuzzing MSControlStateFuzzer for $FUZZ_SECONDS seconds"
    run_fuzz_command MSControlStateFuzzer "$artifact_directory/ms-control-fuzz.log" \
        "$build_directory/image-control/MSControlStateFuzzer" -dict="$REPO_ROOT/cpp/ms-control/tests/fuzz/MSControlStateFuzzer.dict" \
        -max_total_time="$FUZZ_SECONDS" -artifact_prefix="$artifact_directory/ms-control-" \
        "$corpus_directory/MSControlStateFuzzer" "$REPO_ROOT/cpp/ms-control/tests/fuzz/corpus/MSControlStateFuzzer"
    print_magenta "Fuzzing ThemePreferenceFuzzer for $FUZZ_SECONDS seconds"
    run_fuzz_command ThemePreferenceFuzzer "$artifact_directory/theme-preference-fuzz.log" \
        "$build_directory/image-control/ThemePreferenceFuzzer" -max_total_time="$FUZZ_SECONDS" \
        -artifact_prefix="$artifact_directory/theme-preference-" \
        "$corpus_directory/ThemePreferenceFuzzer" "$REPO_ROOT/cpp/plugin-shared/tests/fuzz/corpus/ThemePreferenceFuzzer"
    finish_fuzz_runs
}

# Runs each sanitizer in its isolated workspace without modifying installed plugins.
sanitize_plugin() {
    parse_arguments "$@"
    if [ "$BASH_PLATFORM" != "mac" ]; then
        print_error_and_exit "Plugin sanitizer builds require macOS."
    fi
    require_command cmake

    print_magenta "Building ImageControl and MS Control tests with $SANITIZERS"
    if [ "$SANITIZERS" = realtime ] || [ "$SANITIZERS" = fuzz ]; then
        require_command brew
        IMAGE_CONTROL_LLVM_PREFIX=$(brew --prefix llvm)
        export IMAGE_CONTROL_LLVM_PREFIX
        if [ ! -x "$IMAGE_CONTROL_LLVM_PREFIX/bin/clang++" ] || [ ! -x "$IMAGE_CONTROL_LLVM_PREFIX/bin/clang" ]; then
            print_error_and_exit "RealtimeSanitizer and libFuzzer need Homebrew LLVM. Install it with brew install llvm."
        fi
    fi
    if [ "$SANITIZERS" = realtime ]; then
        require_command uv
    fi

    cd "$REPO_ROOT/cpp"
    cmake --preset "$PRESET"
    cmake --build --preset "$PRESET"
    ctest --preset "$PRESET"

    if [ "$SANITIZERS" = realtime ]; then
        print_green "Plugin real-time probes completed. Review BLOCKED known-regression reports separately."
    elif [ "$SANITIZERS" = fuzz ]; then
        fuzz_state_codecs
    else
        print_green "Plugin sanitizer run passed."
    fi
}

sanitize_plugin "$@"
