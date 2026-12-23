#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=cpp/common.sh
source "$DIR/common.sh"

USAGE="Usage: $0 [OPTIONS]

Build a Windows x64 Inno Setup installer for C++ AudioBatch (Windows 10+, AVX2, static Visual C++ runtime).
Produces AudioBatch-<version>-x64-setup.exe in dist/windows/ by default, with these components:
  - AudioBatch Application (Program Files\\AudioBatch\\AudioBatch.exe and a Start Menu shortcut)
  - audiobatch Command-Line Tool (Program Files\\AudioBatch\\bin\\audiobatch.exe, added to PATH)
Setup installs for all users by default and offers an install for the current user only.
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
        Sign the binaries, the setup, and the uninstaller with signtool.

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
    BUILD_DIR="$REPO_ROOT/build/app-dist"
}

# Initializes the JUCE submodule when it is missing.
check_juce_submodule() {
    if [ ! -f "$REPO/JUCE/CMakeLists.txt" ]; then
        print_yellow "JUCE submodule not found, initializing..."
        (cd "$REPO_ROOT" && git submodule update --init --recursive cpp/JUCE)
    fi
}

# Build the GUI and the CLI with the portable AVX2 baseline and the static Visual C++ runtime.
build_dist_artifacts() {
    require_command cmake
    require_command ninja "Ninja not found in path. Install it with: winget install Ninja-build.Ninja"
    check_juce_submodule
    load_msvc_environment

    if [ "$CLEAN_BUILD_DIR" = true ]; then
        print_magenta "Removing dist CMake build directory: $BUILD_DIR"
        rm -rf -- "${BUILD_DIR:?}"
    fi

    if [ "$REUSE_BUILD_DIR" = true ]; then
        require_windows_dist_cmake_cache "$BUILD_DIR"
    else
        print_magenta "Configuring C++ AudioBatch dist build (x64, AVX2, static runtime)..."
        # The policy default applies the static runtime to the fetched dependencies too.
        cmake -S "$REPO" -B "$BUILD_DIR" -G Ninja \
            -DCPP_PROJECT=app \
            -DCMAKE_C_COMPILER=cl \
            -DCMAKE_CXX_COMPILER=cl \
            -DCMAKE_BUILD_TYPE=Release \
            -DCMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded \
            -DCMAKE_POLICY_DEFAULT_CMP0091=NEW \
            -DAUDIOBATCH_NATIVE_CPU=OFF \
            -DBUILD_TESTING=OFF
    fi

    print_magenta "Building C++ AudioBatch dist targets..."
    cmake --build "$BUILD_DIR" --target AudioBatch AudioBatchCli
}

# Builds the distribution artifacts and packages them into the Windows installer.
package_cpp_windows() {
    parse_arguments "$@"
    require_inno_compiler
    if [ "$SIGN_INSTALLER" = true ]; then
        require_windows_signing
    fi

    if [ "$NO_BUILD" = false ]; then
        build_dist_artifacts
    fi
    require_windows_dist_cmake_cache "$BUILD_DIR"

    local gui_source="$BUILD_DIR/audiobatch/AudioBatch_artefacts/Release/AudioBatch.exe"
    local cli_source="$BUILD_DIR/audiobatch/AudioBatchCli_artefacts/Release/audiobatch.exe"
    if [ ! -f "$gui_source" ]; then
        print_error_and_exit "Built GUI executable not found: $gui_source"
    fi
    if [ ! -f "$cli_source" ]; then
        print_error_and_exit "Built CLI executable not found: $cli_source"
    fi
    verify_static_crt "$gui_source" "$cli_source"

    local version
    version=$(get_cpp_version)

    local stage_dir
    stage_dir=$(mktemp -d "${TMPDIR:-/tmp}/audiobatch-cpp-setup.XXXXXXXX")
    # Clean up the temporary staging directory on exit.
    # shellcheck disable=SC2064
    trap "rm -rf '$stage_dir'" EXIT

    mkdir -p "$stage_dir/licenses" "$stage_dir/completions"
    cp "$gui_source" "$stage_dir/AudioBatch.exe"
    cp "$cli_source" "$stage_dir/audiobatch.exe"
    write_cpp_third_party_notices "$stage_dir/licenses/$THIRD_PARTY_NOTICES_FILE" "$BUILD_DIR"
    "$stage_dir/audiobatch.exe" completion powershell > "$stage_dir/completions/audiobatch.ps1"
    "$stage_dir/audiobatch.exe" completion bash > "$stage_dir/completions/audiobatch.bash"

    print_magenta "Compiling Windows installer for AudioBatch $version..."
    compile_windows_installer "$REPO_ROOT/installer/windows/AudioBatch.iss" "$stage_dir" "$version" "$OUTPUT_DIR" "$SIGN_INSTALLER"
    print_green "Created Windows installer: $OUTPUT_DIR/AudioBatch-${version}-x64-setup.exe"
}

package_cpp_windows "$@"
