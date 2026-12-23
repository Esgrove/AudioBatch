#!/bin/bash
# Installs only independently named Rust formats, never replacing the C++ plugins.
set -eo pipefail

SCRIPT_DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=plugins/image-control-rs/common.sh
source "$SCRIPT_DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Build and install the VST3 and CLAP, plus Audio Unit on macOS, of ImageControl RS and MS Control RS.
Release is the default. Close hosts using these Rust plugins before replacing an installed build.

Default installation folders:
    macOS:   ~/Library/Audio/Plug-Ins/{VST3,CLAP,Components}
    Windows: %LOCALAPPDATA%/Programs/Common/{VST3,CLAP} (per-user, no elevation)

OPTIONS:
    -h | --help
        Display these instructions without building or installing.

    -d | --debug
        Build and install Debug instead of Release.

    -N | --no-build
        Install existing packaged formats without rebuilding.

    -P | --plugin <all|image-control|ms-control>
        Install only this plugin instead of both.

    -D | --destination <dir>
        Install into this VST3 directory instead of the default.

    -C | --clap-destination <dir>
        Install into this CLAP directory instead of the default.

    -U | --au-destination <dir>
        Install into this Audio Unit directory instead of the default (macOS only).

    -V | --validate
        Validate each installed VST3, the byte-identical build-tree CLAP with clap-validator,
        the direct CLAP contracts of ImageControl RS, and on macOS the registered AU with strict auval after checking that no other component shares its codes.

    -L | --validation-level <5-10>
        Set pluginval strictness and enable installed validation.

Built formats are under repository-root rust/target/bundled/, or bundled-debug/ with --debug, unless CARGO_TARGET_DIR is supplied.
The installed plugins are named ImageControl RS and MS Control RS, separate from the C++ plugins.
macOS installation restarts the Audio Unit registry. Local builds are ad-hoc signed, not Developer ID notarized.
"
# Parses the install options and collects the options passed on to the build.
parse_arguments() {
    BUILD_OPTIONS=(--scope plugins-rust)
    NO_BUILD=false
    VALIDATE=false
    VALIDATION_LEVEL=5
    DESTINATION=
    CLAP_DESTINATION=
    AU_DESTINATION=
    PLUGIN=all
    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help)
                printf '%s\n' "$USAGE"
                exit 0
                ;;
            -d | --debug)
                BUILD_OPTIONS+=(--debug)
                RUST_PLUGIN_BUNDLES=bundled-debug
                ;;
            -N | --no-build) NO_BUILD=true ;;
            -P | --plugin)
                [ $# -ge 2 ] || print_error_and_exit "$1 requires a plugin. See --help."
                PLUGIN="$2"
                shift
                ;;
            -V | --validate) VALIDATE=true ;;
            -D | --destination | -C | --clap-destination | -U | --au-destination)
                [ $# -ge 2 ] && [ -n "$2" ] || print_error_and_exit "$1 requires a directory. See --help."
                case "$1" in
                    -D | --destination) DESTINATION="$2" ;;
                    -C | --clap-destination) CLAP_DESTINATION="$2" ;;
                    -U | --au-destination) AU_DESTINATION="$2" ;;
                esac
                shift
                ;;
            -L | --validation-level)
                [ $# -ge 2 ] || print_error_and_exit "--validation-level requires an integer from 5 to 10."
                VALIDATION_LEVEL="$2"
                plugin_check_validation_level "$VALIDATION_LEVEL"
                VALIDATE=true
                shift
                ;;
            *) print_error_and_exit "Unknown argument: $1. See --help." ;;
        esac
        shift
    done
    rust_plugin_select "$PLUGIN"
    BUILD_OPTIONS+=(--plugin "$PLUGIN")
}

# Resolves the platform's default plugin folders for the destinations not given as options,
# and lists the packaged formats of the selected plugins with their installed paths.
resolve_destinations() {
    case "$BASH_PLATFORM" in
        mac)
            DESTINATION="${DESTINATION:-$HOME/Library/Audio/Plug-Ins/VST3}"
            CLAP_DESTINATION="${CLAP_DESTINATION:-$HOME/Library/Audio/Plug-Ins/CLAP}"
            AU_DESTINATION="${AU_DESTINATION:-$HOME/Library/Audio/Plug-Ins/Components}"
            ;;
        windows)
            [ -z "$AU_DESTINATION" ] || print_error_and_exit "--au-destination is supported only on macOS."
            if [ -z "$DESTINATION" ] || [ -z "$CLAP_DESTINATION" ]; then
                [ -n "${LOCALAPPDATA:-}" ] || print_error_and_exit "LOCALAPPDATA is unset. Supply --destination and --clap-destination."
                require_command cygpath
                local common
                common="$(cygpath -u "$LOCALAPPDATA")/Programs/Common"
                DESTINATION="${DESTINATION:-$common/VST3}"
                CLAP_DESTINATION="${CLAP_DESTINATION:-$common/CLAP}"
            fi
            ;;
        *) print_error_and_exit "Rust plugin installation supports macOS and Windows." ;;
    esac
    SOURCES=()
    INSTALLED=()
    local product
    for product in "${RUST_PLUGIN_SELECTION[@]}"; do
        rust_plugin_read_product "$product"
        SOURCES+=("$PRODUCT_VST3" "$PRODUCT_CLAP")
        INSTALLED+=("$DESTINATION/$PRODUCT_NAME.vst3" "$CLAP_DESTINATION/$PRODUCT_NAME.clap")
        if [ "$BASH_PLATFORM" = mac ]; then
            SOURCES+=("$PRODUCT_AU")
            INSTALLED+=("$AU_DESTINATION/$PRODUCT_NAME.component")
        fi
    done
}

# Builds the bundles unless disabled and checks that each installed path can be safely replaced.
prepare_bundles() {
    if [ "$NO_BUILD" = false ]; then
        run_xtask build "${BUILD_OPTIONS[@]}"
    fi
    local product index source installed
    for product in "${RUST_PLUGIN_SELECTION[@]}"; do
        rust_plugin_read_product "$product"
        image_control_check_bundles "$PRODUCT_VST3" "$PRODUCT_CLAP" "$PRODUCT_AU"
    done
    for ((index = 0; index < ${#SOURCES[@]}; index++)); do
        source="${SOURCES[index]}"
        installed="${INSTALLED[index]}"
        [ ! -L "$installed" ] || print_error_and_exit "Refusing to replace a symbolic link: $installed"
        if [ -e "$installed" ]; then
            if [ -d "$source" ]; then
                [ -d "$installed" ] || print_error_and_exit "Installed path is not a bundle directory: $installed"
            else
                [ -f "$installed" ] || print_error_and_exit "Installed path is not a plugin file: $installed"
            fi
        fi
        if [ "$BASH_PLATFORM" = mac ]; then
            require_command codesign
            codesign --verify --deep --strict "$source"
        fi
    done
}

# Restores every published format on failure and retains the only previous copy if recovery is blocked.
cleanup_installation() {
    local status=$? index staging backup installed retain
    trap - EXIT
    for ((index = ${#STAGING[@]} - 1; index >= 0; index--)); do
        staging="${STAGING[index]}"
        [ -n "$staging" ] || continue
        backup="$staging/previous.${SOURCES[index]##*.}"
        installed="${INSTALLED[index]}"
        retain=false
        if [ "$COMMITTED" = false ]; then
            if [ "${PUBLISHED[index]:-false}" = true ]; then
                if ! rm -rf "$installed"; then
                    print_error "Could not remove incomplete installation: $installed"
                    retain=true
                fi
            fi
            if [ -e "$backup" ]; then
                if [ "$retain" = true ] || ! mv "$backup" "$installed"; then
                    print_error "Previous plugin retained for recovery: $backup"
                    retain=true
                fi
            fi
        fi
        if [ "$retain" = false ]; then
            rm -rf "$staging" || status=1
        else
            status=1
        fi
    done
    exit "$status"
}

# Stages and verifies every format before moving any installed plugin, including Windows single-file CLAP.
stage_bundles() {
    local index source directory staged
    STAGING=()
    PUBLISHED=()
    COMMITTED=false
    trap cleanup_installation EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM
    for ((index = 0; index < ${#SOURCES[@]}; index++)); do
        source="${SOURCES[index]}"
        directory="${INSTALLED[index]%/*}"
        mkdir -p "$directory"
        directory=$(cd "$directory" && pwd)
        INSTALLED[index]="$directory/${source##*/}"
        STAGING[index]=$(mktemp -d "$directory/.imagecontrol-rs-install.XXXXXX")
        staged="${STAGING[index]}/${source##*/}"
        cp -R "$source" "$staged"
        diff -r "$source" "$staged"
        if [ "$BASH_PLATFORM" = mac ]; then
            codesign --verify --deep --strict "$staged"
        fi
    done
}

# Moves each staged bundle into place, keeping the previous one in its staging directory,
# and verifies the installed copy.
publish_bundles() {
    local index source staging installed
    for ((index = 0; index < ${#SOURCES[@]}; index++)); do
        source="${SOURCES[index]}"
        staging="${STAGING[index]}"
        installed="${INSTALLED[index]}"
        if [ -e "$installed" ]; then
            mv "$installed" "$staging/previous.${source##*.}"
        fi
        PUBLISHED[index]=true
        mv "$staging/${source##*/}" "$installed"
        diff -r "$source" "$installed"
        if [ "$BASH_PLATFORM" = mac ]; then
            codesign --verify --deep --strict "$installed"
        fi
    done
    COMMITTED=true
    for installed in "${INSTALLED[@]}"; do
        print_green "Installed: $installed"
    done
}

# Fails when another installed component declares the AU identity of the current product.
# Duplicate registrations make auval and hosts load an arbitrary copy, which shows up as -10875 initialization failures.
check_duplicate_audio_units() {
    require_command jq
    local installed="$AU_DESTINATION/$PRODUCT_NAME.component" directory component duplicates=()
    for directory in "$HOME/Library/Audio/Plug-Ins/Components" /Library/Audio/Plug-Ins/Components "$AU_DESTINATION"; do
        for component in "$directory"/*.component; do
            [ -f "$component/Contents/Info.plist" ] || continue
            [ "$(cd "$component" && pwd -P)" != "$(cd "$installed" && pwd -P)" ] || continue
            if plutil -convert json -o - "$component/Contents/Info.plist" 2> /dev/null |
                jq -e --arg subtype "$PRODUCT_AU_SUBTYPE" \
                    '[.AudioComponents[]? | select(.type == "aufx" and .subtype == $subtype and .manufacturer == "Esgr")]
                        | length > 0' > /dev/null; then
                duplicates+=("$component")
            fi
        done
    done
    if [ ${#duplicates[@]} -ne 0 ]; then
        print_error_and_exit "Other installed components declare aufx $PRODUCT_AU_SUBTYPE Esgr: ${duplicates[*]}. Remove them before validating."
    fi
}

# Runs auval without the dynamic loader variables that cargo run and IDE launchers inject,
# which would otherwise load the wrong libraries into the validator and the component.
run_auval() {
    local name unset_loader=()
    while IFS='=' read -r name _; do
        case "$name" in
            DYLD_* | LD_*) unset_loader+=(-u "$name") ;;
        esac
    done < <(env)
    env "${unset_loader[@]}" auval "$@"
}

# Polls only the component identity of the current product after publication, then requires Apple's strict validation.
validate_audio_unit() {
    require_command auval
    check_duplicate_audio_units
    local attempt listing line registered=false
    for ((attempt = 0; attempt < 30; attempt++)); do
        if listing=$(run_auval -a); then
            while IFS= read -r line; do
                if [[ "$line" =~ ^[[:space:]]*aufx[[:space:]]+${PRODUCT_AU_SUBTYPE}[[:space:]]+Esgr([[:space:]]|$) ]]; then
                    registered=true
                    break
                fi
            done <<< "$listing"
        fi
        [ "$registered" = false ] || break
        [ "$attempt" -eq 29 ] || sleep 1
    done
    [ "$registered" = true ] || print_error_and_exit "The Audio Unit did not register: aufx $PRODUCT_AU_SUBTYPE Esgr"
    run_auval -strict -v aufx "$PRODUCT_AU_SUBTYPE" Esgr
}

# Validates the installed VST3 and the packaged CLAP of the current product, and its registered Audio Unit on macOS.
validate_product() {
    local installed
    for installed in "${INSTALLED[@]}"; do
        if [ "${installed##*/}" = "$PRODUCT_NAME.vst3" ]; then
            plugin_validate_vst3 "$installed" "$VALIDATION_LEVEL"
        fi
    done
    # The direct host authorizes build artifacts only. Publication verifies the installed CLAP is byte-identical.
    if [ "$PRODUCT_KEY" = image-control ]; then
        image_control_validate_clap "$PRODUCT_CLAP"
    fi
    image_control_run_clap_validator "$PRODUCT_CLAP"
    if [ "$BASH_PLATFORM" = mac ]; then
        validate_audio_unit
    fi
}

# Builds, stages, and publishes the bundles of the selected plugins, then validates them when requested.
install_plugins() {
    parse_arguments "$@"
    image_control_resolve_target_directory
    resolve_destinations
    prepare_bundles
    stage_bundles
    publish_bundles
    if [ "$BASH_PLATFORM" = mac ]; then
        killall -q AudioComponentRegistrar || true
    fi
    if [ "$VALIDATE" = true ]; then
        local product
        for product in "${RUST_PLUGIN_SELECTION[@]}"; do
            rust_plugin_read_product "$product"
            validate_product
        done
    fi
}

install_plugins "$@"
