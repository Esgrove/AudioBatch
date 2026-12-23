#!/bin/bash
# Builds and packages the own-wrapper Iced/wgpu formats of the Rust plugins without installing them.
set -eo pipefail

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=plugins/image-control-rs/common.sh
source "$SCRIPT_DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Build the VST3, CLAP, and on macOS Audio Unit of ImageControl RS and MS Control RS without installing them.
Release is the default. Artifacts are under repository-root rust/target/bundled/ unless CARGO_TARGET_DIR is supplied.

OPTIONS:
    -h | --help
        Display these instructions and exit without building.

    -d | --debug
        Build Debug instead of Release.

    -V | --validate
        Validate each build-tree VST3 with pluginval at strictness 5 and each build-tree CLAP with clap-validator,
        and run the direct CLAP and Audio Unit host contracts of ImageControl RS.
        This never installs plugins, restarts the Audio Unit registry, or runs auval.

    -t | --test
        Run the tests of every Rust plugin crate plus the packaged-format contracts after building.
        With --plugin, run only those of the selected plugin and the shared crates.

    -P | --plugin <all|image-control|ms-control>
        Build only this plugin instead of both.
"

# Parses the build options before any build work.
parse_arguments() {
    BUILD_PROFILE=(--release)
    VALIDATE=false
    TEST=false
    PLUGIN=all
    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help)
                printf '%s\n' "$USAGE"
                exit 0
                ;;
            -d | --debug) BUILD_PROFILE=() ;;
            -V | --validate) VALIDATE=true ;;
            -t | --test) TEST=true ;;
            -P | --plugin)
                [ $# -ge 2 ] || print_error_and_exit "$1 requires a plugin. See --help."
                PLUGIN="$2"
                shift
                ;;
            *) print_error_and_exit "Unknown option: $1. See --help." ;;
        esac
        shift
    done
    rust_plugin_select "$PLUGIN"
}

# Bundles the formats of the current product, adds the third-party notices, and ad hoc signs the bundles on macOS.
build_bundles() {
    cargo run --manifest-path "$PRIMARY_MANIFEST" -p image-control-xtask -- bundle "$PRODUCT_PACKAGE" "${BUILD_PROFILE[@]}"
    image_control_check_bundles "$PRODUCT_VST3" "$PRODUCT_CLAP" "$PRODUCT_AU"
    add_third_party_notices
    if [ "$BASH_PLATFORM" = mac ]; then
        require_command codesign
        local artifact
        for artifact in "$PRODUCT_VST3" "$PRODUCT_CLAP" "$PRODUCT_AU"; do
            codesign --force --sign - --timestamp=none "$artifact"
            codesign --verify --deep --strict "$artifact"
        done
    fi
}

# Copies the third-party notices of the current product into every bundle format, before macOS signing seals the bundles.
# The Windows CLAP is a single file without a resources directory, so it carries no notices.
# Builds without cargo-about or jq warn and leave the notices out.
add_third_party_notices() {
    if ! has_rust_notice_tools; then
        print_yellow "cargo-about or jq not found, so the bundles have no third-party notices."
        print_yellow "Install cargo-about with: cargo install --locked cargo-about --features cli"
        return
    fi
    local profile=debug au_build="" notices artifact
    if [ ${#BUILD_PROFILE[@]} -ne 0 ]; then
        profile=release
    fi
    if [ "$BASH_PLATFORM" = mac ]; then
        au_build=$(find "$CARGO_TARGET_DIR/$PRODUCT_KEY-au" -mindepth 2 -maxdepth 2 -type d -name "$profile" | head -n 1)
    fi
    notices="$CARGO_TARGET_DIR/bundled/$THIRD_PARTY_NOTICES_FILE"
    write_rust_plugin_third_party_notices "$notices" "$PRODUCT_KEY" "$PRODUCT_NAME" "$au_build"
    for artifact in "$PRODUCT_VST3" "$PRODUCT_CLAP" "$PRODUCT_AU"; do
        if [ -d "$artifact/Contents" ]; then
            copy_third_party_notices_into_bundle "$notices" "$artifact"
        fi
    done
}

# Runs the tests of the selected plugins and the shared crates.
# The packaged contracts of ImageControl RS load the bundles just built.
run_tests() {
    local packages=("${RUST_PLUGIN_PACKAGES[@]}")
    case "$PLUGIN" in
        image-control | imagecontrol) packages=(-p image-control-dsp -p image-control-plugin-rs) ;;
        ms-control | mscontrol) packages=(-p ms-control-dsp -p ms-control-plugin-rs) ;;
    esac
    if [ "$PLUGIN" != all ]; then
        packages+=(-p plugin-shared-dsp -p plugin-shared-framework -p plugin-shared-ui -p image-control-xtask)
    fi
    rust_plugin_read_product "${RUST_PLUGIN_PRODUCTS[0]}"
    IMAGE_CONTROL_OWN_BUNDLE="$PRODUCT_VST3" IMAGE_CONTROL_CLAP_BUNDLE="$PRODUCT_CLAP" \
        IMAGE_CONTROL_AU_BUNDLE="$PRODUCT_AU" \
        cargo test --manifest-path "$PRIMARY_MANIFEST" "${packages[@]}" "${BUILD_PROFILE[@]}" --all-features
}

# Validates the formats of the current product with --validate.
# The direct CLAP and Audio Unit hosts expect the parameters of ImageControl RS, so they check only that plugin,
# and the Audio Unit host also runs with --test on macOS.
validate_formats() {
    if [ "$VALIDATE" = true ]; then
        plugin_validate_vst3 "$PRODUCT_VST3" 5
        image_control_run_clap_validator "$PRODUCT_CLAP"
    fi
    if [ "$PRODUCT_KEY" != image-control ]; then
        return
    fi
    if [ "$VALIDATE" = true ] && [ "$TEST" = false ]; then
        image_control_validate_clap "$PRODUCT_CLAP" "${BUILD_PROFILE[@]}"
    fi
    if [ "$BASH_PLATFORM" = mac ] && { [ "$TEST" = true ] || [ "$VALIDATE" = true ]; }; then
        local profile=debug
        if [ ${#BUILD_PROFILE[@]} -ne 0 ]; then
            profile=release
        fi
        image_control_validate_audio_unit "$PRODUCT_AU" "$profile"
    fi
}

# Builds the selected bundles, then runs the requested tests and validation.
build_plugins() {
    parse_arguments "$@"
    image_control_resolve_target_directory
    cd "$SCRIPT_DIR"
    local PRIMARY_MANIFEST="$REPO_ROOT/Cargo.toml"
    local product
    for product in "${RUST_PLUGIN_SELECTION[@]}"; do
        rust_plugin_read_product "$product"
        build_bundles
    done
    if [ "$TEST" = true ]; then
        run_tests
    fi
    for product in "${RUST_PLUGIN_SELECTION[@]}"; do
        rust_plugin_read_product "$product"
        validate_formats
    done
    for product in "${RUST_PLUGIN_SELECTION[@]}"; do
        rust_plugin_read_product "$product"
        printf '%s\n' "$PRODUCT_VST3" "$PRODUCT_CLAP"
        if [ "$BASH_PLATFORM" = mac ]; then
            printf '%s\n' "$PRODUCT_AU"
        fi
    done
}

build_plugins "$@"
