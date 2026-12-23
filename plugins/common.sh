#!/bin/bash
set -eo pipefail

# The ImageControl project root, which is the directory of this script.
REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
export REPO

# The root helpers define and export REPO_ROOT for all repository-level paths below.
# shellcheck source=common.sh
source "$(dirname "$REPO")/common.sh"

# Writes the third-party notices of a C++ plugin to the given file.
# The arguments are the output file, the product name, and the plugin key, "image-control" or "ms-control".
# Both plugins compile the same JUCE modules and bundle the same fonts.
write_plugin_third_party_notices() {
    local output="$1"
    start_third_party_notices "$output" "$2"
    append_juce_third_party_notices "$output" "$3"
    append_roboto_font_notices "$output"
}

# The plugin keys that the packaging scripts accept for --plugin, in packaging order.
PACKAGE_PLUGINS=(image-control ms-control)
export PACKAGE_PLUGINS

# Sets PACKAGE_SELECTION to the plugin keys that a --plugin value selects, "all" by default.
# shellcheck disable=SC2034
parse_package_plugins() {
    case "$1" in
        all)
            PACKAGE_SELECTION=("${PACKAGE_PLUGINS[@]}")
            ;;
        image-control | imagecontrol)
            PACKAGE_SELECTION=(image-control)
            ;;
        ms-control | mscontrol)
            PACKAGE_SELECTION=(ms-control)
            ;;
        *)
            print_error_and_exit "Unknown plugin '$1' in --plugin. Expected all, image-control, or ms-control."
            ;;
    esac
}

# Sets the packaging identity of one plugin key for the caller:
# PACKAGE_TARGET, the CMake target and installer file name stem, PACKAGE_NAME, the product and bundle name,
# PACKAGE_ID, the bundle and component package id prefix, and PACKAGE_VERSION, the plugin's own version.
# shellcheck disable=SC2034
plugin_package_product() {
    case "$1" in
        image-control)
            PACKAGE_TARGET=ImageControl
            PACKAGE_NAME=ImageControl
            PACKAGE_ID=com.esgrove.imagecontrol
            PACKAGE_VERSION=$(get_plugin_version)
            ;;
        ms-control)
            PACKAGE_TARGET=MSControl
            PACKAGE_NAME="MS Control"
            PACKAGE_ID=com.esgrove.mscontrol
            PACKAGE_VERSION=$(get_ms_control_version)
            ;;
        *)
            print_error_and_exit "Unknown plugin key: $1"
            ;;
    esac
}

# Prints the built VST3 bundle of a plugin.
# The arguments are the build directory, the build type, the CMake target, and the product name.
plugin_vst3_bundle() {
    echo "$1/image-control/$3_artefacts/$2/VST3/$4.vst3"
}

# Prints the built Audio Unit bundle of a plugin, with the same arguments as plugin_vst3_bundle.
plugin_au_bundle() {
    echo "$1/image-control/$3_artefacts/$2/AU/$4.component"
}

# Configures a build directory with CMake.
# The arguments are the directory, the build type, "false" for the Windows Visual Studio workspace,
# and "ON" or "OFF" for building the unit tests and benchmark.
# Ninja is used on macOS when installed, and on Windows with the MSVC environment loaded.
# cpp/cmake/CompilerCache.cmake adds ccache to both.
plugin_configure() {
    local build_dir="$1"
    local build_type="$2"
    local use_ninja="$3"
    local build_tests="$4"
    shift 4

    local generator_args=()
    if [ "$BASH_PLATFORM" = "windows" ]; then
        if [ "$use_ninja" = true ]; then
            load_msvc_environment
            generator_args=(-G Ninja -DCMAKE_C_COMPILER=cl -DCMAKE_CXX_COMPILER=cl)
        fi
    elif [ -n "$(command -v ninja)" ]; then
        generator_args=(-G Ninja)
    fi

    # CMake cannot change the generator of an existing directory, such as a Visual Studio one from before Ninja.
    if [ "$use_ninja" = true ] && [ -f "$build_dir/CMakeCache.txt" ] &&
        grep -q '^CMAKE_GENERATOR:INTERNAL=Visual Studio' "$build_dir/CMakeCache.txt"; then
        print_error_and_exit "$build_dir was configured for Visual Studio. Delete it, or build with --clean to replace it."
    fi

    cmake -S "$REPO_ROOT/cpp" -B "$build_dir" "${generator_args[@]}" \
        -DCPP_PROJECT=plugins -DCMAKE_BUILD_TYPE="$build_type" -DCMAKE_EXPORT_COMPILE_COMMANDS=ON \
        -DIMAGE_CONTROL_BUILD_TESTS="$build_tests" "$@"
}

# Print the plugin version from cpp/image-control/CMakeLists.txt.
get_plugin_version() {
    awk '/^project\(/,/\)/ { if ($1 == "VERSION") { print $2; exit } }' "$REPO_ROOT/cpp/image-control/CMakeLists.txt"
}

# Print the MS Control version from cpp/ms-control/MSControl.cmake, which is independent of ImageControl's.
get_ms_control_version() {
    awk '$1 == "set(MS_CONTROL_VERSION" { sub(/\)$/, "", $2); print $2; exit }' "$REPO_ROOT/cpp/ms-control/MSControl.cmake"
}
