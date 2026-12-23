#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=plugins/common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Build Windows x64 Inno Setup installers for the C++ ImageControl and MS Control VST3 plugins
(Windows 10+, AVX2, static Visual C++ runtime).
Produces ImageControl-<version>-x64-setup.exe and MSControl-<version>-x64-setup.exe in dist/windows/ by default,
each with the plugin's own version and a fixed AppId of its own, so each plugin upgrades and uninstalls separately.
Each installs its single-file VST3 into Common Files\\VST3 for all users by default,
or into %LOCALAPPDATA%\\Programs\\Common\\VST3 for the current user only.
Requires Inno Setup 7: winget install JRSoftware.InnoSetup.7

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -p | --plugin <name>
        Plugin to package: 'all' (default), 'image-control', or 'ms-control'.

    -o | --output-dir <dir>
        Directory for the generated installers. Defaults to dist/windows in the repository root.

    -c | --clean
        Delete the isolated dist CMake build directory before configuring.
        Cannot be used with --reuse or --no-build.

    -r | --reuse
        Skip CMake configuration and reuse the existing dist build directory.

    -N | --no-build
        Package existing dist build artifacts without invoking CMake.

    -s | --sign
        Sign the plugins, the setups, and the uninstallers with signtool.

    -v | --verbose
        Display commands being executed.

ENVIRONMENT:
    INNO_SETUP_COMPILER        Path of ISCC.exe from Inno Setup 7, when it is not in a standard location
    WINDOWS_SIGN_CERT_SHA1     Thumbprint of the code signing certificate in the certificate store
    WINDOWS_SIGN_PFX           Code signing certificate file, when not using WINDOWS_SIGN_CERT_SHA1
    WINDOWS_SIGN_PFX_PASSWORD  Password of WINDOWS_SIGN_PFX
    WINDOWS_TIMESTAMP_URL      RFC 3161 timestamp server (default: http://timestamp.digicert.com)
"

# Separates the plugin selection from the shared Windows packaging options,
# then selects the distribution build directory.
parse_arguments() {
    local plugin="all"
    local shared_arguments=()
    while [ $# -gt 0 ]; do
        case "$1" in
            -p | --plugin)
                if [ $# -lt 2 ] || [ -z "$2" ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                plugin="$2"
                shift
                ;;
            *)
                shared_arguments+=("$1")
                ;;
        esac
        shift
    done
    parse_windows_package_arguments "${shared_arguments[@]}"
    parse_package_plugins "$plugin"
    BUILD_DIR="$REPO_ROOT/build/plugins-dist"
}

# Build the selected VST3s with the portable AVX2 baseline and the static Visual C++ runtime.
build_dist_plugins() {
    require_command cmake
    require_command ninja "Ninja not found in path. Install it with: winget install Ninja-build.Ninja"
    if [ ! -f "$REPO_ROOT/cpp/JUCE/CMakeLists.txt" ]; then
        print_error_and_exit "JUCE submodule not found, run: git submodule update --init cpp/JUCE"
    fi

    if [ "$CLEAN_BUILD_DIR" = true ]; then
        print_magenta "Removing dist CMake build directory: $BUILD_DIR"
        rm -rf -- "${BUILD_DIR:?}"
    fi

    if [ "$REUSE_BUILD_DIR" = true ]; then
        load_msvc_environment
        require_windows_dist_cmake_cache "$BUILD_DIR"
    else
        print_magenta "Configuring the plugin dist build (x64, AVX2, static runtime)..."
        # The policy default applies the static runtime to the fetched dependencies too.
        plugin_configure "$BUILD_DIR" Release true OFF \
            -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded \
            -DCMAKE_POLICY_DEFAULT_CMP0091=NEW \
            -DAUDIOBATCH_NATIVE_CPU=OFF
    fi

    local targets=() plugin
    for plugin in "${PACKAGE_SELECTION[@]}"; do
        plugin_package_product "$plugin"
        targets+=("${PACKAGE_TARGET}_VST3")
    done
    print_magenta "Building plugin dist targets: ${targets[*]}"
    cmake --build "$BUILD_DIR" --config Release --target "${targets[@]}"
}

# Stages one built plugin with its notices and compiles its installer.
# The argument is the plugin key, and the staging directory is removed when the script exits.
package_plugin() {
    plugin_package_product "$1"
    local vst3_source
    vst3_source=$(plugin_vst3_bundle "$BUILD_DIR" Release "$PACKAGE_TARGET" "$PACKAGE_NAME")
    local vst3_binary="Contents/x86_64-win/$PACKAGE_NAME.vst3"
    if [ ! -f "$vst3_source/$vst3_binary" ]; then
        print_error_and_exit "Built VST3 bundle not found: $vst3_source"
    fi
    verify_static_crt "$vst3_source/$vst3_binary"

    local stage_dir="$WORK_DIR/$1"
    mkdir -p "$stage_dir"
    # The plugin installs as the single-file VST3 inside the built bundle, like install.sh.
    cp "$vst3_source/$vst3_binary" "$stage_dir/$PACKAGE_NAME.vst3"
    write_plugin_third_party_notices "$stage_dir/licenses/$THIRD_PARTY_NOTICES_FILE" "$PACKAGE_NAME" "$1"

    print_magenta "Compiling Windows installer for $PACKAGE_NAME $PACKAGE_VERSION..."
    compile_windows_installer \
        "$REPO_ROOT/installer/windows/$PACKAGE_TARGET.iss" \
        "$stage_dir" \
        "$PACKAGE_VERSION" \
        "$OUTPUT_DIR" \
        "$SIGN_INSTALLER"
    print_green "Created Windows installer: $OUTPUT_DIR/${PACKAGE_TARGET}-${PACKAGE_VERSION}-x64-setup.exe"
}

# Builds the selected VST3s and packages each into its own Windows installer.
package_plugins_windows() {
    parse_arguments "$@"
    require_inno_compiler
    if [ "$SIGN_INSTALLER" = true ]; then
        require_windows_signing
    fi

    if [ "$NO_BUILD" = false ]; then
        build_dist_plugins
    fi
    require_windows_dist_cmake_cache "$BUILD_DIR"

    WORK_DIR=$(mktemp -d "${TMPDIR:-/tmp}/plugin-setup.XXXXXXXX")
    # Clean up the temporary staging directories on exit.
    # shellcheck disable=SC2064
    trap "rm -rf '$WORK_DIR'" EXIT

    local plugin
    for plugin in "${PACKAGE_SELECTION[@]}"; do
        package_plugin "$plugin"
    done
}

package_plugins_windows "$@"
