#!/bin/bash
# Runs own-wrapper contracts against root-workspace packages and explicitly selected build-tree formats.
set -eo pipefail

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=plugins/image-control-rs/common.sh
source "$SCRIPT_DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Run the tests of ImageControl RS, MS Control RS, and their shared code without physical audio devices or installed plugins.
Choose at most one optional verification mode.

OPTIONS:
    -h | --help
        Display these instructions without running tests.

    -m | --miri
        Check the parameter, state, and controller contracts and the shared format adapters under nightly Miri.

    -l | --licenses
        Audit the dependency licenses of both plugins with cargo-deny.
"
# Parses the test mode before any build work.
parse_arguments() {
    MODE=native
    local mode_selected=false
    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help)
                printf '%s\n' "$USAGE"
                exit 0
                ;;
            "" | -m | --miri | -l | --licenses)
                [ "$mode_selected" = false ] || print_error_and_exit "Choose at most one verification mode. See --help."
                mode_selected=true
                case "$1" in
                    -m | --miri) MODE=miri ;;
                    -l | --licenses) MODE=licenses ;;
                esac
                ;;
            *) print_error_and_exit "Unknown option: $1. See --help." ;;
        esac
        shift
    done
}

# Runs the native tests against the built bundles, with the packaged contracts and editor lifecycle of ImageControl RS.
run_native_tests() {
    local product
    for product in "${RUST_PLUGIN_PRODUCTS[@]:1}"; do
        rust_plugin_read_product "$product"
        image_control_check_bundles "$PRODUCT_VST3" "$PRODUCT_CLAP" "$PRODUCT_AU"
    done
    rust_plugin_read_product "${RUST_PLUGIN_PRODUCTS[0]}"
    local BUNDLE="${IMAGE_CONTROL_OWN_BUNDLE:-$PRODUCT_VST3}"
    local CLAP_BUNDLE="${IMAGE_CONTROL_CLAP_BUNDLE:-$PRODUCT_CLAP}"
    local AU_BUNDLE="${IMAGE_CONTROL_AU_BUNDLE:-$PRODUCT_AU}"
    image_control_check_bundles "$BUNDLE" "$CLAP_BUNDLE" "$AU_BUNDLE"
    IMAGE_CONTROL_OWN_BUNDLE="$BUNDLE" IMAGE_CONTROL_CLAP_BUNDLE="$CLAP_BUNDLE" IMAGE_CONTROL_AU_BUNDLE="$AU_BUNDLE" \
        cargo test --manifest-path "$ROOT_MANIFEST" "${RUST_PLUGIN_PACKAGES[@]}" --all-features
    cargo run --manifest-path "$ROOT_MANIFEST" -p image-control-plugin-rs --example realtime_host -- --case native-editor-lifecycle --bundle "$BUNDLE"
    if [ "$BASH_PLATFORM" = mac ]; then
        image_control_validate_audio_unit "$AU_BUNDLE"
    fi
}

# Runs the selected Miri tests with the nightly toolchain.
run_miri_tests() {
    local miri=(cargo +nightly miri test --manifest-path "$ROOT_MANIFEST")
    local framework=("${miri[@]}" -p plugin-shared-framework --no-default-features --features "au,clap,test-support" --lib)
    "${miri[@]}" -p image-control-plugin-rs --no-default-features --test parameters --test controller_contracts
    "${miri[@]}" -p image-control-plugin-rs --no-default-features --lib -- params::tests
    "${miri[@]}" -p ms-control-plugin-rs --no-default-features --lib -- params::tests
    # The callback admission, parameters, state, and VST3 and AU adapters of both plugins, with a small test plugin.
    # The property tests look up the working directory, which Miri isolates by default.
    # The preset library works on real files, which its native tests cover.
    MIRIFLAGS="${MIRIFLAGS:-} -Zmiri-disable-isolation" "${framework[@]}" -- --skip presets --skip clap_adapter
    # The CLAP wrapper reaches its host data through pointers that only Tree Borrows accepts.
    MIRIFLAGS="${MIRIFLAGS:-} -Zmiri-tree-borrows" "${framework[@]}" -- clap_adapter
    # Full partitioned FIR preparation is covered natively, not interpreted for minutes under Miri.
    cargo +nightly miri test --manifest-path "$ROOT_MANIFEST" -p image-control-dsp --lib -- test_processing::malformed_controls_and_rate_are_rejected
}

# Checks both plugins' dependencies against the license rules in this directory.
audit_licenses() {
    local product
    for product in "${RUST_PLUGIN_PRODUCTS[@]}"; do
        rust_plugin_read_product "$product"
        cargo deny --manifest-path "$REPO/$PRODUCT_KEY-rs/crates/plugin/Cargo.toml" \
            --config "$SCRIPT_DIR/deny.toml" check licenses
    done
}

# Runs the selected test mode.
test_plugins() {
    parse_arguments "$@"
    image_control_resolve_target_directory
    cd "$SCRIPT_DIR"
    local ROOT_MANIFEST="$REPO_ROOT/Cargo.toml"
    case "$MODE" in
        native) run_native_tests ;;
        miri) run_miri_tests ;;
        licenses) audit_licenses ;;
    esac
}

test_plugins "$@"
