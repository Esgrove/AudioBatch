#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=image-control-plugin/common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Build a Windows x64 Inno Setup installer for the C++ ImageControl VST3 (Windows 10+, AVX2, static Visual C++ runtime).
Produces ImageControl-<version>-x64-setup.exe in dist/windows/ by default.
It installs the single-file ImageControl.vst3 into Common Files\\VST3 for all users by default,
or into %LOCALAPPDATA%\\Programs\\Common\\VST3 for the current user only.
Requires Inno Setup 7: winget install JRSoftware.InnoSetup.7

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -o | --output-dir <dir>
        Directory for the generated installer. Defaults to dist/windows in the repository root.

    -c | --clean
        Delete the isolated dist CMake build directory before configuring.
        Cannot be used with --reuse or --no-build.

    -r | --reuse
        Skip CMake configuration and reuse the existing dist build directory.

    -N | --no-build
        Package existing dist build artifacts without invoking CMake.

    -s | --sign
        Sign the plugin, the setup, and the uninstaller with signtool.

    -v | --verbose
        Display commands being executed.

ENVIRONMENT:
    INNO_SETUP_COMPILER        Path of ISCC.exe from Inno Setup 7, when it is not in a standard location
    WINDOWS_SIGN_CERT_SHA1     Thumbprint of the code signing certificate in the certificate store
    WINDOWS_SIGN_PFX           Code signing certificate file, when not using WINDOWS_SIGN_CERT_SHA1
    WINDOWS_SIGN_PFX_PASSWORD  Password of WINDOWS_SIGN_PFX
    WINDOWS_TIMESTAMP_URL      RFC 3161 timestamp server (default: http://timestamp.digicert.com)
"

# Parses the shared Windows packaging options and selects the distribution build directory.
parse_arguments() {
    parse_windows_package_arguments "$@"
    BUILD_DIR="$REPO/cmake-build-windows-dist"
}

# Build the VST3 with the portable AVX2 baseline and the static Visual C++ runtime.
build_dist_plugin() {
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
        print_magenta "Configuring ImageControl dist build (x64, AVX2, static runtime)..."
        # The policy default applies the static runtime to the fetched dependencies too.
        plugin_configure "$BUILD_DIR" Release true OFF \
            -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded \
            -DCMAKE_POLICY_DEFAULT_CMP0091=NEW \
            -DAUDIOBATCH_NATIVE_CPU=OFF
    fi

    print_magenta "Building ImageControl dist VST3..."
    cmake --build "$BUILD_DIR" --config Release --target ImageControl_VST3
}

# Builds the VST3 and packages it into the Windows installer.
package_plugin_windows() {
    parse_arguments "$@"
    require_inno_compiler
    if [ "$SIGN_INSTALLER" = true ]; then
        require_windows_signing
    fi

    if [ "$NO_BUILD" = false ]; then
        build_dist_plugin
    fi
    require_windows_dist_cmake_cache "$BUILD_DIR"

    local vst3_source="$BUILD_DIR/ImageControl_artefacts/Release/VST3/ImageControl.vst3"
    local vst3_binary="Contents/x86_64-win/ImageControl.vst3"
    if [ ! -f "$vst3_source/$vst3_binary" ]; then
        print_error_and_exit "Built VST3 bundle not found: $vst3_source"
    fi
    verify_static_crt "$vst3_source/$vst3_binary"

    local version
    version=$(get_plugin_version)

    local stage_dir
    stage_dir=$(mktemp -d "${TMPDIR:-/tmp}/imagecontrol-setup.XXXXXXXX")
    # Clean up the temporary staging directory on exit.
    # shellcheck disable=SC2064
    trap "rm -rf '$stage_dir'" EXIT

    # The plugin installs as the single-file VST3 inside the built bundle, like install.sh.
    cp "$vst3_source/$vst3_binary" "$stage_dir/ImageControl.vst3"
    write_image_control_third_party_notices "$stage_dir/licenses/$THIRD_PARTY_NOTICES_FILE"

    print_magenta "Compiling Windows installer for ImageControl $version..."
    compile_windows_installer "$REPO/installer/ImageControl.iss" "$stage_dir" "$version" "$OUTPUT_DIR" "$SIGN_INSTALLER"
    print_green "Created Windows installer: $OUTPUT_DIR/ImageControl-${version}-x64-setup.exe"
}

package_plugin_windows "$@"
