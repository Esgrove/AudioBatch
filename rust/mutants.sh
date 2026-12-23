#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=rust/common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [OPTIONS] [-- <cargo-mutants arguments>]

Run mutation testing with cargo-mutants over the pure logic that ../.cargo/mutants.toml selects,
and summarize the mutants that the tests missed or that timed out.
Each job tests its mutants in its own copy of the repository, and the checkout is never modified
unless --in-place is given.
The results go to target/mutants/mutants.out/.
Exits 2 when the tests missed a mutant, and 3 when a mutant timed out, after printing the summary.
Requires cargo-mutants and cargo-nextest.

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -p | --package <name>
        Only mutate this package, such as audiobatch-core. Can be given several times.

    -f | --file <path>
        Only mutate this file or glob, relative to the repository root. Can be given several times.

    -i | --in-diff <ref|file>
        Only mutate code that a diff changes,
        either a diff file or the changes from a git ref, such as main, to the working tree.

    -s | --shard <k/n>
        Run only shard k of n, counting from 0, for splitting a full run across CI jobs.

    -j | --jobs <count>
        Test this many mutants at once, each in its own copy of the repository. Defaults to 1.

    -P | --proptest-cases <count>
        Run each property test with this many cases. Defaults to 16, which keeps a mutant run short.

    -I | --in-place
        Mutate the checkout itself instead of a copy, for a disposable CI checkout.
        Cannot be combined with more than one job.

    -l | --list
        List the mutants that would be tested, without building or testing them.

    -v | --verbose
        Display commands being executed.
"

# Reads the options into the arrays and settings that run_mutants passes to cargo-mutants.
parse_arguments() {
    MUTANTS_ARGS=()
    PASSTHROUGH_ARGS=()
    IN_DIFF=""
    JOBS=1
    PROPTEST_CASES=16
    IN_PLACE=false
    LIST=false
    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help)
                print_usage_and_exit 0
                ;;
            -p | --package | -f | --file | -s | --shard)
                if [ $# -lt 2 ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                case "$1" in
                    -p | --package) MUTANTS_ARGS+=(--package "$2") ;;
                    -f | --file) MUTANTS_ARGS+=(--file "$2") ;;
                    -s | --shard) MUTANTS_ARGS+=(--shard "$2") ;;
                esac
                shift
                ;;
            -i | --in-diff)
                if [ $# -lt 2 ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                IN_DIFF="$2"
                shift
                ;;
            -j | --jobs)
                if [ $# -lt 2 ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                JOBS="$2"
                shift
                ;;
            -P | --proptest-cases)
                if [ $# -lt 2 ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                PROPTEST_CASES="$2"
                shift
                ;;
            -I | --in-place)
                IN_PLACE=true
                ;;
            -l | --list)
                LIST=true
                ;;
            -v | --verbose)
                set -x
                ;;
            --)
                shift
                PASSTHROUGH_ARGS=("$@")
                break
                ;;
            *)
                print_error "Unknown option: $1"
                print_usage_and_exit
                ;;
        esac
        shift
    done
    require_positive_integer "--jobs" "$JOBS"
    require_positive_integer "--proptest-cases" "$PROPTEST_CASES"
    if [ "$IN_PLACE" = true ] && [ "$JOBS" -gt 1 ]; then
        print_error_and_exit "--in-place mutates the one checkout, so it cannot be combined with --jobs above 1."
    fi
}

# Writes the diff that --in-diff names to a temporary file, unless it already is a file,
# and adds it to the cargo-mutants arguments.
add_diff_argument() {
    if [ -z "$IN_DIFF" ]; then
        return
    fi
    local diff_file="$IN_DIFF"
    if [ ! -f "$diff_file" ]; then
        mkdir -p "$OUTPUT_DIRECTORY"
        diff_file="$OUTPUT_DIRECTORY/in-diff.patch"
        if ! git -C "$REPO_ROOT" diff "$IN_DIFF" -- . > "$diff_file"; then
            print_error_and_exit "Could not diff the working tree against $IN_DIFF."
        fi
    fi
    MUTANTS_ARGS+=(--in-diff "$(cd "$(dirname "$diff_file")" && pwd)/$(basename "$diff_file")")
}

# Prints the counts of each outcome, and the missed and timed-out mutants in full.
print_summary() {
    local results="$OUTPUT_DIRECTORY/mutants.out"
    local outcome
    for outcome in caught missed timeout unviable; do
        if [ -f "$results/$outcome.txt" ]; then
            echo "$outcome: $(wc -l < "$results/$outcome.txt" | tr -d ' ')"
        fi
    done
    for outcome in missed timeout; do
        if [ -s "$results/$outcome.txt" ]; then
            print_yellow "Mutants with outcome $outcome:"
            cat "$results/$outcome.txt"
        fi
    done
}

# Runs cargo-mutants from the workspace root, where it reads .cargo/mutants.toml,
# and turns its exit status into the script's result.
run_mutants() {
    require_command cargo-mutants "cargo-mutants not found in path, install it with cargo install --locked cargo-mutants"
    require_command cargo-nextest "cargo-nextest not found in path, install it with cargo install --locked cargo-nextest"
    OUTPUT_DIRECTORY="$REPO_ROOT/target/mutants"
    add_diff_argument
    cd "$REPO_ROOT"
    if [ "$LIST" = true ]; then
        cargo mutants --list "${MUTANTS_ARGS[@]}" "${PASSTHROUGH_ARGS[@]}"
        return
    fi
    if [ "$IN_PLACE" = true ]; then
        MUTANTS_ARGS+=(--in-place)
    fi
    print_magenta "Testing mutants with $JOBS job(s) and $PROPTEST_CASES property cases..."
    local status=0
    PROPTEST_CASES="$PROPTEST_CASES" cargo mutants --cargo-arg=--locked --jobs "$JOBS" \
        --output "$OUTPUT_DIRECTORY" "${MUTANTS_ARGS[@]}" "${PASSTHROUGH_ARGS[@]}" || status=$?
    case "$status" in
        0)
            print_summary
            print_green "The tests caught every mutant."
            ;;
        2 | 3)
            print_summary
            if [ "$status" -eq 2 ]; then
                print_yellow "The tests missed some mutants, see $OUTPUT_DIRECTORY/mutants.out/missed.txt."
            else
                print_yellow "Some mutants timed out, see $OUTPUT_DIRECTORY/mutants.out/timeout.txt."
            fi
            exit "$status"
            ;;
        4)
            print_error_and_exit "The tests fail without mutations, so no mutant could be judged." "$status"
            ;;
        *)
            print_error_and_exit "cargo-mutants failed with status $status." "$status"
            ;;
    esac
}

parse_arguments "$@"
run_mutants
