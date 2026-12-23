#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=rust/common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Build the cargo-fuzz targets, replay the committed corpus, and fuzz each target.
The serato_tags, cli_arguments, and theme_preference targets also replay the corpus of the matching C++ harness,
and image_control_documents and ms_control_documents the committed documents of the Rust plugins.
Fuzzing passes each target's dictionary, from cpp/audiobatch/tests/fuzz/dictionaries/ for the shared layouts
and from fuzz/dictionaries/ for the others.
New inputs go to fuzz/scratch/ or the --corpus directory, and crashing inputs go to fuzz/artifacts/.
The committed corpus is never modified. Requires the nightly toolchain and cargo-fuzz.
A failing target does not stop the others, and the run exits nonzero with the list of failed targets.

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -B | --build-only
        Build the targets without running them.

    -N | --no-build
        Use existing targets without building.
        Cannot be combined with --build-only.

    -r | --replay
        Only replay the committed corpus.

    -f | --fuzz
        Only fuzz, without a separate corpus replay.
        Cannot be combined with --replay.

    -s | --seconds <count>
        Fuzz each target for this many seconds. Defaults to 60.

    -j | --jobs <count>
        Fuzz each target with this many libFuzzer fork-mode jobs. Defaults to 1.
        Fork mode still stops at the first crash, timeout, or out-of-memory input.

    -C | --corpus <directory>
        Keep new inputs in this persistent, uncommitted directory, one subdirectory per target,
        instead of fuzz/scratch/.

    -m | --minimize
        Fuzz into a temporary directory, then merge only the new inputs that add coverage
        into the scratch or --corpus directory.

    -T | --targets <all|parsers|decoder>
        Select all targets (default), every target except decode_audio, or only decode_audio.
        Applies to building, replay, and mutation fuzzing. Failures always remain nonzero.

    -v | --verbose
        Display commands being executed.
"

# Parses the fuzzing options before any build work.
parse_arguments() {
    # The selected target group. The default preserves complete local runs, including decoder findings.
    TARGET_GROUP=all

    BUILD_ONLY=false
    NO_BUILD=false
    MODE=all
    SECONDS_PER_TARGET=60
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
                    -r | --replay) selected_mode=replay ;;
                    -f | --fuzz) selected_mode=fuzz ;;
                esac
                if [ "$MODE" != all ] && [ "$MODE" != "$selected_mode" ]; then
                    print_error_and_exit "--replay and --fuzz cannot be used together."
                fi
                MODE="$selected_mode"
                ;;
            -s | --seconds)
                if [ $# -lt 2 ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                SECONDS_PER_TARGET="$2"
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
            -T | --targets)
                if [ $# -lt 2 ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                TARGET_GROUP="$2"
                shift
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

    # Every target except the decoder, whose CI step is non-blocking because third-party code can hold new findings.
    PARSER_TARGETS=(
        serato_tags cli_arguments cache_blobs geob_frames plugin_data scan_protocol module_info aiff_writer
        image_control_documents ms_control_documents theme_preference
    )
    case "$TARGET_GROUP" in
        all) TARGETS=("${PARSER_TARGETS[@]}" decode_audio) ;;
        parsers) TARGETS=("${PARSER_TARGETS[@]}") ;;
        decoder) TARGETS=(decode_audio) ;;
        *) print_error_and_exit "--targets must be all, parsers, or decoder." ;;
    esac

    if [ "$BUILD_ONLY" = true ] && [ "$NO_BUILD" = true ]; then
        print_error_and_exit "--build-only and --no-build cannot be used together."
    fi
    require_positive_integer --seconds "$SECONDS_PER_TARGET"
    require_positive_integer --jobs "$JOBS"
    if [ -n "$CORPUS_ROOT" ]; then
        mkdir -p "$CORPUS_ROOT"
        CORPUS_ROOT=$(cd "$CORPUS_ROOT" && pwd)
    fi
}

# Builds the selected fuzz targets, then replays their corpora and fuzzes them as requested.
run_fuzzing() {
    parse_arguments "$@"
    if [ "$BASH_PLATFORM" = windows ]; then
        print_error_and_exit "cargo-fuzz does not support Windows."
    fi
    require_command rustup "rustup not found in path, it provides the nightly toolchain that cargo-fuzz needs"
    require_command cargo-fuzz "cargo-fuzz not found in path, install it with: cargo install --locked cargo-fuzz"

    cd "$REPO_ROOT/fuzz"

    # The root target-dir setting is shared by the application and ImageControl, not the fuzz workspace.
    export CARGO_TARGET_DIR="$REPO_ROOT/fuzz/target"

    # The native CPU flags of .cargo/config.toml would make the targets depend on the build machine.
    export RUSTFLAGS=""

    # cargo-fuzz defaults to the platform its own executable was built for,
    # which differs from the host when an x86_64 cargo-fuzz runs under Rosetta.
    HOST=$(rustc +nightly -vV | awk '/^host:/ { print $2 }')

    build_targets
    if [ "$BUILD_ONLY" = true ]; then
        exit 0
    fi
    run_targets
}

# Sets CORPUS to the directories a target replays,
# its own and the C++ one for the targets that share the input layout of a C++ harness,
# or the committed documents of a plugin.
set_corpus_directories() {
    CORPUS=("corpus/$1")
    case "$1" in
        serato_tags)
            CORPUS+=("$REPO_ROOT/cpp/audiobatch/tests/fuzz/corpus/SeratoTagFuzzer")
            ;;
        cli_arguments)
            CORPUS+=("$REPO_ROOT/cpp/audiobatch/tests/fuzz/corpus/CliArgumentsFuzzer")
            ;;
        image_control_documents)
            CORPUS+=("$REPO_ROOT/crates/image-control/tests/documents")
            ;;
        ms_control_documents)
            CORPUS+=("$REPO_ROOT/crates/ms-control/tests/documents")
            ;;
        theme_preference)
            CORPUS=("$REPO_ROOT/cpp/plugin-shared/tests/fuzz/corpus/ThemePreferenceFuzzer")
            ;;
    esac
}

# Sets DICTIONARY to the -dict option of a target, or leaves it empty when the target has no dictionary.
# The targets that share a C++ harness input layout use its dictionary beside the shared corpus.
set_dictionary() {
    local dictionary_file
    case "$1" in
        serato_tags) dictionary_file="$REPO_ROOT/cpp/audiobatch/tests/fuzz/dictionaries/SeratoTagFuzzer.dict" ;;
        cli_arguments) dictionary_file="$REPO_ROOT/cpp/audiobatch/tests/fuzz/dictionaries/CliArgumentsFuzzer.dict" ;;
        *) dictionary_file="dictionaries/$1.dict" ;;
    esac
    DICTIONARY=()
    if [ -f "$dictionary_file" ]; then
        DICTIONARY=("-dict=$dictionary_file")
    fi
}

# Builds the selected fuzz targets unless --no-build is given.
build_targets() {
    if [ "$NO_BUILD" != true ]; then
        print_magenta "Building $TARGET_GROUP fuzz targets..."
        if [ "$TARGET_GROUP" = all ]; then
            cargo +nightly fuzz build --fuzz-dir "$REPO_ROOT/fuzz" --target "$HOST"
        else
            for target in "${TARGETS[@]}"; do
                cargo +nightly fuzz build --fuzz-dir "$REPO_ROOT/fuzz" --target "$HOST" "$target"
            done
        fi
    fi
}

# Replays and fuzzes each selected target with its built executable.
run_targets() {
    # cargo fuzz run always rebuilds, so the built targets run directly, like the C++ harnesses.
    TARGET_DIRECTORY="target/$HOST/release"
    for target in "${TARGETS[@]}"; do
        if [ ! -x "$TARGET_DIRECTORY/$target" ]; then
            print_error_and_exit "Missing fuzz target $TARGET_DIRECTORY/$target, run without --no-build first."
        fi
    done

    # File size does not bound a hostile decoder's allocations or time inside one next_chunk call.
    # libFuzzer treats resource exhaustion as a finding and preserves its input in artifacts/.
    # The allocation hook reports a single allocation of at least 128 MiB.
    # The RSS monitor reports resident memory above 512 MiB, sampled by libFuzzer rather than a hard OS cap.
    RESOURCE_LIMITS=(-timeout=5 -malloc_limit_mb=128 -rss_limit_mb=512 -max_len=262145)

    # Keep freed-allocation detection without letting ASan's default 256 MiB quarantine dominate the RSS watchdog.
    # High-throughput Serato runs otherwise retain hundreds of thousands of freed chunks despite a small live heap.
    # Preserve caller diagnostics, with bounded quarantine settings applied last for the same policy in CI and locally.
    export ASAN_OPTIONS="${ASAN_OPTIONS:+$ASAN_OPTIONS:}quarantine_size_mb=64:thread_local_quarantine_size_kb=64"

    FUZZ_REPLAY_OPTIONS=("${RESOURCE_LIMITS[@]}")
    FAILED_FUZZ_RUNS=()
    set_fuzz_job_options "$JOBS"
    mkdir -p artifacts
    if [ "$MODE" != fuzz ]; then
        for target in "${TARGETS[@]}"; do
            print_magenta "Replaying the committed corpus of $target..."
            set_corpus_directories "$target"
            # With -runs=0, libFuzzer runs every input of the directories once and writes nothing to them.
            run_fuzz_command "$target replay" "artifacts/logs/$target-replay.log" "$TARGET_DIRECTORY/$target" \
                "${RESOURCE_LIMITS[@]}" -runs=0 -artifact_prefix="artifacts/$target-" "${CORPUS[@]}"
        done
    fi
    if [ "$MODE" != replay ]; then
        for target in "${TARGETS[@]}"; do
            fuzz_target "$target"
        done
    fi
    finish_fuzz_runs
}

# Fuzzes one target, adding new inputs to its scratch or persistent corpus directory.
# libFuzzer adds new inputs only to the first directory, so the committed seeds stay unchanged.
# With --minimize, the new inputs go to a temporary directory first,
# and only those that add coverage are merged into the corpus directory.
fuzz_target() {
    local target="$1"
    local corpus_directory="scratch/$target"
    if [ -n "$CORPUS_ROOT" ]; then
        corpus_directory="$CORPUS_ROOT/$target"
    fi
    mkdir -p "$corpus_directory"
    set_corpus_directories "$target"
    set_dictionary "$target"
    local output_directory="$corpus_directory"
    local input_directories=("${CORPUS[@]}")
    if [ "$MINIMIZE" = true ]; then
        mkdir -p scratch
        output_directory=$(mktemp -d "scratch/$target-new.XXXXXX")
        input_directories=("$corpus_directory" "${CORPUS[@]}")
    fi
    print_magenta "Fuzzing $target for $SECONDS_PER_TARGET seconds with $JOBS job(s)..."
    run_fuzz_command "$target" "artifacts/logs/$target-fuzz.log" "$TARGET_DIRECTORY/$target" \
        "${RESOURCE_LIMITS[@]}" "${DICTIONARY[@]}" "${FUZZ_JOB_OPTIONS[@]}" -max_total_time="$SECONDS_PER_TARGET" \
        -artifact_prefix="artifacts/$target-" "$output_directory" "${input_directories[@]}"
    if [ "$MINIMIZE" = true ]; then
        print_magenta "Merging the new inputs of $target into $corpus_directory..."
        run_fuzz_command "$target merge" "artifacts/logs/$target-merge.log" "$TARGET_DIRECTORY/$target" \
            "${RESOURCE_LIMITS[@]}" -merge=1 -artifact_prefix="artifacts/$target-" "$corpus_directory" "$output_directory"
        rm -rf "$output_directory"
    fi
}

run_fuzzing "$@"
