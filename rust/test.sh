#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=rust/common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Run a Rust test tier with the same selection and diagnostics as CI.
Defaults to the application unit and service tests.
The unit tier builds its CLAP fixture module before testing.
Run ../test-plugin/build.sh first to include the real VST3 tests.

OPTIONS: Choose at most one test tier
    -h | --help
        Display these instructions.

    -u | --unit
        Run application unit and service tests, excluding GUI integration workflows.

    -g | --gui-integration
        Run nonvisual GUI workflows and save their output to gui.log in the artifacts directory.

    -O | --optimized
        Run release core tests, plus the CLI normalization subset on Windows.

    -D | --doc
        Run documentation tests for the application packages.

    -i | --cli-integration
        Build the debug CLI and run its executable contracts through uv.
        CARGO_TARGET_DIR selects the build directory, defaulting to target/.

    -a | --audit
        Audit the application dependencies with cargo-deny: advisories, bans, licenses, and sources.
        Also check that deny.toml accepts exactly the licenses that about.toml accepts.

    -A | --artifacts DIRECTORY
        Set the diagnostic directory for an integration tier.
        Defaults to target/integration-artifacts for GUI and target/integration-artifacts/cli for CLI.
        Relative paths are resolved from the rust/ application directory.

    -v | --verbose
        Display commands being executed.
"

# Parses the test tier and its options before any build work.
parse_arguments() {
    TIER=""
    ARTIFACTS=""

    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help)
                print_usage_and_exit 0
                ;;
            -u | --unit | -g | --gui-integration | -O | --optimized | -D | --doc | -i | --cli-integration | -a | --audit)
                if [ -n "$TIER" ]; then
                    print_error_and_exit "Choose only one test tier."
                fi
                case "$1" in
                    -u | --unit) TIER=--unit ;;
                    -g | --gui-integration) TIER=--gui-integration ;;
                    -O | --optimized) TIER=--optimized ;;
                    -D | --doc) TIER=--doc ;;
                    -i | --cli-integration) TIER=--cli-integration ;;
                    -a | --audit) TIER=--audit ;;
                esac
                ;;
            -A | --artifacts)
                if [ $# -lt 2 ] || [ -z "$2" ] || [[ "$2" == -* ]]; then
                    print_error_and_exit "--artifacts requires a directory."
                fi
                ARTIFACTS="$2"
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

    TIER="${TIER:---unit}"
    if [ -n "$ARTIFACTS" ] && [ "$TIER" != --gui-integration ] && [ "$TIER" != --cli-integration ]; then
        print_error_and_exit "--artifacts requires an integration tier."
    fi
}

# Keeps the JUnit report of the CI nextest profile as a diagnostic of the tier that wrote it.
save_junit_report() {
    local report="$REPO/target/nextest/ci/junit.xml"
    if [ "${NEXTEST_PROFILE:-}" = ci ] && [ -f "$report" ]; then
        mkdir -p "$REPO/target/integration-artifacts"
        cp "$report" "$REPO/target/integration-artifacts/junit-${TIER#--}.xml"
    fi
}

# Audits the application dependencies, after checking that the audit and the notices accept the same licenses.
# The Rust plugin packages share the workspace but keep their own deny.toml in plugins/image-control-rs/.
audit_dependencies() {
    require_command cargo-deny "cargo-deny not found in path, install it with: cargo install --locked cargo-deny"
    require_command uv "uv not found in path, it compares the accepted license lists"
    uv run --no-project --quiet python - "$REPO_ROOT/deny.toml" "$REPO_ROOT/about.toml" << 'EOF'
import sys
import tomllib

with open(sys.argv[1], "rb") as deny_file, open(sys.argv[2], "rb") as about_file:
    denied = tomllib.load(deny_file)["licenses"]["allow"]
    accepted = tomllib.load(about_file)["accepted"]
if denied != accepted:
    sys.exit(f"deny.toml allows {denied}, but about.toml accepts {accepted}")
EOF
    cd "$REPO_ROOT"
    cargo deny --workspace --exclude image-control-dsp --exclude image-control-plugin-rs --exclude image-control-xtask \
        --exclude ms-control-dsp --exclude ms-control-plugin-rs \
        --exclude plugin-shared-dsp --exclude plugin-shared-framework --exclude plugin-shared-ui \
        check advisories bans licenses sources
}

# Builds and runs the selected test tier.
run_tests() {
    parse_arguments "$@"
    cd "$REPO"
    # CI runs every test to the end and writes JUnit reports through the ci nextest profile.
    if [ -n "${CI:-}" ]; then
        export NEXTEST_PROFILE="${NEXTEST_PROFILE:-ci}"
    fi
    trap save_junit_report EXIT

    require_command cargo "Cargo not found in path. Maybe install rustup?"

    case "$TIER" in
        --unit)
            cargo build -p audiobatch-test-clap-plugin --example clap_module
            cargo nextest run "${APPLICATION_PACKAGE_ARGS[@]}" "${TOOLING_PACKAGE_ARGS[@]}" --no-fail-fast --success-output final -E 'not test(integration_tests::)'
            ;;
        --gui-integration)
            ARTIFACTS="${ARTIFACTS:-target/integration-artifacts}"
            mkdir -p "$ARTIFACTS"
            cargo nextest run -p audiobatch-gui -E 'test(integration_tests::)' --no-fail-fast \
                --failure-output immediate-final 2>&1 | tee "$ARTIFACTS/gui.log"
            ;;
        --optimized)
            options=()
            if [ "$BASH_PLATFORM" = windows ]; then
                options=(-p audiobatch-cli -E 'package(audiobatch-core) | (package(audiobatch-cli) & test(run::test_run_analysis::normalize_))')
            fi
            cargo nextest run --release -p audiobatch-core "${options[@]}" --no-fail-fast
            ;;
        --doc)
            cargo test "${APPLICATION_PACKAGE_ARGS[@]}" --doc
            ;;
        --audit)
            audit_dependencies
            ;;
        --cli-integration)
            require_command uv "uv not found in path, it runs the shared CLI integration suite"
            target_directory="${CARGO_TARGET_DIR:-$REPO/target}"
            cargo build --target-dir "$target_directory" --bin "$CLI_BINARY_NAME"
            cli_binary="$target_directory/debug/$(executable_name "$CLI_BINARY_NAME")"
            # The suite resolves paths, but an absolute binary also works from any subprocess directory.
            cli_binary="$(cd "$(dirname "$cli_binary")" && pwd)/$(basename "$cli_binary")"
            uv run --script "$REPO_ROOT/tests/cli_integration.py" --cli "$cli_binary" \
                --artifacts "${ARTIFACTS:-target/integration-artifacts/cli}"
            ;;
    esac
}

run_tests "$@"
