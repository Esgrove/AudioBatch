#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=plugins/common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Build macOS .pkg installers for the C++ ImageControl and MS Control plugins (Apple Silicon arm64, macOS 15.0+).
Produces ImageControl-<version>.pkg and MSControl-<version>.pkg in dist/macos/ by default,
each with the plugin's own version and customizable format checkboxes in macOS Installer's Customize pane:
  - <Plugin> VST3 (/Library/Audio/Plug-Ins/VST3/<Plugin>.vst3)
  - <Plugin> Audio Unit (/Library/Audio/Plug-Ins/Components/<Plugin>.component)

By default, plugin bundles are signed with CODESIGN_IDENTITY (ad-hoc '-' when unset) and an unsigned .pkg
is written for local verification. Pass --sign or --notarize with Apple Developer credentials for distribution.

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -p | --plugin <name>
        Plugin to package: 'all' (default), 'image-control', or 'ms-control'.

    -o | --output-dir <dir>
        Directory for the generated .pkg files. Defaults to dist/macos in the repository root.

    -F | --formats <list>
        Plugin formats to build and include in the installer: 'all' (default), 'vst3', 'au', or 'vst3,au'.

    -m | --target-cpu <cpu>
        Compatibility option. Only 'apple-m1' is accepted. Distribution always targets M1 and newer.

    -c | --clean
        Delete the isolated dist CMake build directory before configuring.
        Cannot be used with --reuse or --no-build.

    -r | --reuse
        Skip CMake configuration and reuse the existing dist build directory.

    -N | --no-build
        Package existing dist build artifacts without invoking CMake.

    -s | --sign
        Sign plugin bundles with Developer ID Application and the .pkg with Developer ID Installer.

    -z | --notarize
        Implies --sign, submits the signed .pkg to Apple's notary service, and staples the ticket.

    -v | --verbose
        Display commands being executed.

ENVIRONMENT (with placeholder defaults):
    APPLE_TEAM_ID              Developer Team ID (default: TEAMID0000)
    CODESIGN_IDENTITY          Application signing identity (default: '-' locally, Developer ID with --sign)
    INSTALLER_SIGN_IDENTITY    Installer signing identity (default: Developer ID Installer: Esgrove (\$APPLE_TEAM_ID))
    APPLE_NOTARY_PROFILE       notarytool keychain profile name (default: audiobatch-notary)
    APPLE_ID                   Apple ID email when using APPLE_APP_SPECIFIC_PASSWORD
    APPLE_APP_SPECIFIC_PASSWORD App-specific password when not using APPLE_NOTARY_PROFILE
"

# Selects the packaged plugin formats from a comma separated list or "all".
parse_formats() {
    local raw
    raw=$(echo "$1" | tr '[:upper:]' '[:lower:]')
    INCLUDE_VST3=false
    INCLUDE_AU=false

    if [ "$raw" = "all" ]; then
        INCLUDE_VST3=true
        INCLUDE_AU=true
        return
    fi

    local token
    local IFS=','
    for token in $raw; do
        case "$token" in
            vst3)
                INCLUDE_VST3=true
                ;;
            au | audiounit)
                INCLUDE_AU=true
                ;;
            *)
                print_error_and_exit "Unknown plugin format '$token' in --formats. Expected all, vst3, au, or vst3,au."
                ;;
        esac
    done

    if [ "$INCLUDE_VST3" = false ] && [ "$INCLUDE_AU" = false ]; then
        print_error_and_exit "--formats must select at least one plugin format."
    fi
}

# Parses the packaging options before any build or packaging work.
parse_arguments() {
    OUTPUT_DIR="$REPO_ROOT/dist/macos"
    PLUGIN_SPEC="all"
    FORMATS_SPEC="all"
    TARGET_CPU="apple-m1"
    CLEAN_BUILD_DIR=false
    REUSE_BUILD_DIR=false
    NO_BUILD=false
    SIGN_PKG=false
    NOTARIZE_PKG=false

    if [ -n "${INSTALLER_SIGN_IDENTITY:-}" ] && [[ "$INSTALLER_SIGN_IDENTITY" != *"TEAMID0000"* ]]; then
        SIGN_PKG=true
    fi

    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help)
                print_usage_and_exit 0
                ;;
            -o | --output-dir)
                if [ $# -lt 2 ] || [ -z "$2" ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                OUTPUT_DIR="$2"
                shift
                ;;
            -p | --plugin)
                if [ $# -lt 2 ] || [ -z "$2" ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                PLUGIN_SPEC="$2"
                shift
                ;;
            -F | --formats)
                if [ $# -lt 2 ] || [ -z "$2" ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                FORMATS_SPEC="$2"
                shift
                ;;
            -m | --target-cpu)
                if [ $# -lt 2 ] || [ -z "$2" ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                TARGET_CPU="$2"
                shift
                ;;
            -c | --clean)
                CLEAN_BUILD_DIR=true
                ;;
            -r | --reuse)
                REUSE_BUILD_DIR=true
                ;;
            -N | --no-build)
                NO_BUILD=true
                ;;
            -s | --sign)
                SIGN_PKG=true
                ;;
            -z | --notarize)
                SIGN_PKG=true
                NOTARIZE_PKG=true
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

    parse_formats "$FORMATS_SPEC"
    parse_package_plugins "$PLUGIN_SPEC"

    if [ "$CLEAN_BUILD_DIR" = true ] && { [ "$REUSE_BUILD_DIR" = true ] || [ "$NO_BUILD" = true ]; }; then
        print_error_and_exit "--clean cannot be combined with --reuse or --no-build."
    fi

    require_mac_dist_cpu "$TARGET_CPU"
    BUILD_DIR="$REPO_ROOT/build/plugins-dist"
    export CCACHE_DIR="$BUILD_DIR/ccache"
}

# Configures and builds the selected signed plugin formats for the Apple Silicon distribution baseline.
build_dist_plugins() {
    require_command cmake
    if [ ! -f "$REPO_ROOT/cpp/JUCE/CMakeLists.txt" ]; then
        print_error_and_exit "JUCE submodule not found, run: git submodule update --init cpp/JUCE"
    fi

    if [ "$CLEAN_BUILD_DIR" = true ]; then
        print_magenta "Removing dist CMake build directory: $BUILD_DIR"
        rm -rf -- "${BUILD_DIR:?}"
    fi

    local cmake_formats=()
    local build_targets=()
    local plugin
    if [ "$INCLUDE_VST3" = true ]; then
        cmake_formats+=(VST3)
    fi
    if [ "$INCLUDE_AU" = true ]; then
        cmake_formats+=(AU)
    fi
    for plugin in "${PACKAGE_SELECTION[@]}"; do
        plugin_package_product "$plugin"
        if [ "$INCLUDE_VST3" = true ]; then
            build_targets+=("${PACKAGE_TARGET}_VST3Sign")
        fi
        if [ "$INCLUDE_AU" = true ]; then
            build_targets+=("${PACKAGE_TARGET}_AUSign")
        fi
    done
    local formats_joined
    formats_joined=$(
        IFS=';'
        echo "${cmake_formats[*]}"
    )

    if [ "$REUSE_BUILD_DIR" = true ]; then
        require_mac_dist_cmake_cache "$BUILD_DIR"
    else
        print_magenta "Configuring the plugin dist build ($TARGET_CPU, arm64, macOS 15.0, formats: $formats_joined)..."
        plugin_configure "$BUILD_DIR" Release false OFF \
            -DCMAKE_OSX_ARCHITECTURES=arm64 \
            -DCMAKE_OSX_DEPLOYMENT_TARGET=15.0 \
            -DAUDIOBATCH_NATIVE_CPU=OFF \
            -DAUDIOBATCH_TARGET_CPU=apple-m1 \
            -DIMAGE_CONTROL_FORMATS="$formats_joined"
    fi

    print_magenta "Building plugin dist targets: ${build_targets[*]}"
    cmake --build "$BUILD_DIR" --config Release --target "${build_targets[@]}"
}

# Writes the productbuild distribution file of the current PACKAGE_* plugin with a choice for each selected format.
# The arguments are the destination file and the version.
write_distribution_xml() {
    local destination="$1"
    local version="$2"
    local require_scripts="false"
    if [ "$INCLUDE_AU" = true ]; then
        require_scripts="true"
    fi

    {
        cat << EOF
<?xml version="1.0" encoding="utf-8"?>
<installer-gui-script minSpecVersion="2">
    <title>$PACKAGE_NAME $version</title>
    <organization>com.esgrove</organization>
    <options customize="always" require-scripts="$require_scripts" hostArchitectures="arm64" rootVolumeOnly="true"/>
    <installation-check script="installation_check()"/>
    <script>
        function installation_check() {
            if (system.compareVersions(system.version.ProductVersion, "15.0") == -1) {
                my.result.type = "Fatal";
                my.result.message = "macOS 15.0 or newer is required.";
                return false;
            }
            return true;
        }
    </script>
    <license file="LICENSE.txt" mime-type="text/plain"/>
    <choices-outline>
EOF
        if [ "$INCLUDE_VST3" = true ]; then
            echo '        <line choice="choice_vst3"/>'
        fi
        if [ "$INCLUDE_AU" = true ]; then
            echo '        <line choice="choice_au"/>'
        fi
        echo '    </choices-outline>'

        if [ "$INCLUDE_VST3" = true ]; then
            cat << EOF
    <choice
        id="choice_vst3"
        visible="true"
        start_selected="true"
        title="$PACKAGE_NAME VST3"
        description="Install $PACKAGE_NAME.vst3 into /Library/Audio/Plug-Ins/VST3."
    >
        <pkg-ref id="$PACKAGE_ID.pkg.vst3"/>
    </choice>
    <pkg-ref id="$PACKAGE_ID.pkg.vst3" version="$version" onConclusion="none">$PACKAGE_TARGET-vst3.pkg</pkg-ref>
EOF
        fi

        if [ "$INCLUDE_AU" = true ]; then
            cat << EOF
    <choice
        id="choice_au"
        visible="true"
        start_selected="true"
        title="$PACKAGE_NAME Audio Unit"
        description="Install $PACKAGE_NAME.component into /Library/Audio/Plug-Ins/Components."
    >
        <pkg-ref id="$PACKAGE_ID.pkg.au"/>
    </choice>
    <pkg-ref id="$PACKAGE_ID.pkg.au" version="$version" onConclusion="none">$PACKAGE_TARGET-au.pkg</pkg-ref>
EOF
        fi
        echo '</installer-gui-script>'
    } > "$destination"
}

# Packages the selected formats of one built plugin into its own macOS installer.
# The argument is the plugin key.
# Each plugin gets its own work directory under WORK_DIR, which is removed when the script exits.
package_plugin() {
    plugin_package_product "$1"
    local vst3_source au_source
    vst3_source=$(plugin_vst3_bundle "$BUILD_DIR" Release "$PACKAGE_TARGET" "$PACKAGE_NAME")
    au_source=$(plugin_au_bundle "$BUILD_DIR" Release "$PACKAGE_TARGET" "$PACKAGE_NAME")
    if [ "$INCLUDE_VST3" = true ] && [ ! -d "$vst3_source" ]; then
        print_error_and_exit "Built VST3 bundle not found: $vst3_source"
    fi
    if [ "$INCLUDE_AU" = true ] && [ ! -d "$au_source" ]; then
        print_error_and_exit "Built Audio Unit bundle not found: $au_source"
    fi

    local version="$PACKAGE_VERSION"
    local suffix=""
    if [ "$INCLUDE_VST3" = true ] && [ "$INCLUDE_AU" = false ]; then
        suffix="-vst3"
    elif [ "$INCLUDE_VST3" = false ] && [ "$INCLUDE_AU" = true ]; then
        suffix="-au"
    fi
    if [ "$INCLUDE_VST3" = true ]; then
        verify_mac_dist_artifact "$BUILD_DIR/$1-vst3-m1.sha256" "$vst3_source" "$version" "$NO_BUILD"
    fi
    if [ "$INCLUDE_AU" = true ]; then
        verify_mac_dist_artifact "$BUILD_DIR/$1-au-m1.sha256" "$au_source" "$version" "$NO_BUILD"
    fi
    local output_pkg="$OUTPUT_DIR/${PACKAGE_TARGET}-${version}${suffix}.pkg"

    local work_dir="$WORK_DIR/$1"
    local pkgs_dir="$work_dir/pkgs"
    local resources_dir="$work_dir/resources"
    mkdir -p "$pkgs_dir" "$resources_dir"
    cp "$REPO_ROOT/LICENSE" "$resources_dir/LICENSE.txt"
    local notices="$work_dir/$THIRD_PARTY_NOTICES_FILE"
    write_plugin_third_party_notices "$notices" "$PACKAGE_NAME" "$1"

    print_magenta "Building component packages for $PACKAGE_NAME $version..."
    if [ "$INCLUDE_VST3" = true ]; then
        local vst3_root="$work_dir/vst3-root"
        local vst3_bundle="$vst3_root/Library/Audio/Plug-Ins/VST3/$PACKAGE_NAME.vst3"
        mkdir -p "$vst3_root/Library/Audio/Plug-Ins/VST3"
        cp -R "$vst3_source" "$vst3_bundle"
        copy_third_party_notices_into_bundle "$notices" "$vst3_bundle"
        sign_mac_plugin_bundle "$vst3_bundle"
        build_mac_bundle_component_pkg \
            "$vst3_root" \
            "$PACKAGE_ID.pkg.vst3" \
            "$version" \
            "$pkgs_dir/$PACKAGE_TARGET-vst3.pkg"
    fi

    if [ "$INCLUDE_AU" = true ]; then
        local au_root="$work_dir/au-root"
        local au_scripts="$work_dir/au-scripts"
        local au_bundle="$au_root/Library/Audio/Plug-Ins/Components/$PACKAGE_NAME.component"
        mkdir -p "$au_root/Library/Audio/Plug-Ins/Components" "$au_scripts"
        cp -R "$au_source" "$au_bundle"
        copy_third_party_notices_into_bundle "$notices" "$au_bundle"
        sign_mac_plugin_bundle "$au_bundle"
        cat > "$au_scripts/postinstall" << 'EOF'
#!/bin/bash
killall -q AudioComponentRegistrar 2> /dev/null || true
exit 0
EOF
        chmod 755 "$au_scripts/postinstall"
        build_mac_bundle_component_pkg \
            "$au_root" \
            "$PACKAGE_ID.pkg.au" \
            "$version" \
            "$pkgs_dir/$PACKAGE_TARGET-au.pkg" \
            "$au_scripts"
    fi

    local distribution_xml="$work_dir/Distribution.xml"
    write_distribution_xml "$distribution_xml" "$version"

    print_magenta "Assembling distribution installer: $output_pkg"
    finalize_mac_distribution_pkg \
        "$distribution_xml" \
        "$resources_dir" \
        "$pkgs_dir" \
        "$output_pkg" \
        "$SIGN_PKG" \
        "$NOTARIZE_PKG"

    print_green "Created macOS installer: $output_pkg"
}

# Builds the selected plugins and formats and packages each plugin into its own macOS installer.
package_plugins_macos() {
    parse_arguments "$@"
    if [ "$BASH_PLATFORM" != mac ]; then
        print_error_and_exit "macOS .pkg packaging is only supported on macOS."
    fi
    require_command pkgbuild
    require_command productbuild
    require_command plutil

    if [ "$SIGN_PKG" = true ]; then
        require_mac_developer_signing true
    fi

    if [ "$NO_BUILD" = false ]; then
        build_dist_plugins
    fi
    require_mac_dist_cmake_cache "$BUILD_DIR"

    WORK_DIR=$(mktemp -d "${TMPDIR:-/tmp}/plugin-pkg.XXXXXXXX")
    # Clean up temporary staging directories on exit.
    # shellcheck disable=SC2064
    trap "rm -rf '$WORK_DIR'" EXIT

    local plugin
    for plugin in "${PACKAGE_SELECTION[@]}"; do
        package_plugin "$plugin"
    done
}

package_plugins_macos "$@"
