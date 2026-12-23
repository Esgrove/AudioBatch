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

# The plugins that build.sh and install.sh handle, as CMake target, product name, and Audio Unit subtype,
# separated by vertical bars, with ImageControl first.
PLUGIN_PRODUCTS=("ImageControl|ImageControl|Egic" "MSControl|MS Control|Egms")
export PLUGIN_PRODUCTS

# Splits one PLUGIN_PRODUCTS entry into PRODUCT_TARGET, PRODUCT_NAME, and PRODUCT_AU_SUBTYPE for the caller.
# shellcheck disable=SC2034
plugin_read_product() {
    IFS='|' read -r PRODUCT_TARGET PRODUCT_NAME PRODUCT_AU_SUBTYPE <<< "$1"
}

# Prints the built VST3 bundle of a plugin.
# The arguments are the build directory, the build type, the CMake target, and the product name.
plugin_vst3_bundle() {
    echo "$1/$3_artefacts/$2/VST3/$4.vst3"
}

# Prints the built Audio Unit bundle of a plugin, with the same arguments as plugin_vst3_bundle.
plugin_au_bundle() {
    echo "$1/$3_artefacts/$2/AU/$4.component"
}

# Prints the CMake build directory for a build type.
# The first argument is the build type, and the second is "false" for the Windows Visual Studio workspace,
# which cannot share a directory with the default Ninja one.
plugin_build_dir() {
    local build_type_lower
    build_type_lower=$(echo "$1" | tr '[:upper:]' '[:lower:]')
    if [ "$2" = false ] && [ "$BASH_PLATFORM" = windows ]; then
        echo "$REPO/cmake-build-vs-$build_type_lower"
    else
        echo "$REPO/cmake-build-$build_type_lower"
    fi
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
        print_error_and_exit "$build_dir was configured for Visual Studio. Run build.sh with --clean to replace it."
    fi

    cmake -S "$REPO" -B "$build_dir" "${generator_args[@]}" \
        -DCMAKE_BUILD_TYPE="$build_type" -DCMAKE_EXPORT_COMPILE_COMMANDS=ON \
        -DIMAGE_CONTROL_BUILD_TESTS="$build_tests" "$@"
}

# Prints the Xcode build directory of the AUv3 and its Standalone container app for a build type.
# JUCE builds AUv3 only with the Xcode generator, so it cannot share the Ninja workspace.
plugin_auv3_build_dir() {
    local build_type_lower
    build_type_lower=$(echo "$1" | tr '[:upper:]' '[:lower:]')
    echo "$REPO/cmake-build-xcode-$build_type_lower"
}

# Prints the built Standalone container app that embeds the AUv3 extension, for a build type.
plugin_auv3_app() {
    echo "$(plugin_auv3_build_dir "$1")/ImageControlAUv3_artefacts/$1/Standalone/ImageControl AUv3.app"
}

# Configures the Xcode workspace that builds the AUv3 and its Standalone container app.
# The arguments are the directory and the build type. The unit tests stay in the Ninja workspace.
plugin_configure_auv3() {
    cmake -S "$REPO" -B "$1" -G Xcode -DCMAKE_BUILD_TYPE="$2" -DIMAGE_CONTROL_BUILD_TESTS=OFF -DIMAGE_CONTROL_AUV3=ON
}

# Rejects malformed pluginval strictness levels before any build or install side effects.
plugin_check_validation_level() {
    case "$1" in
        5 | 6 | 7 | 8 | 9 | 10) ;;
        *) print_error_and_exit "--validation-level must be an integer from 5 to 10." ;;
    esac
}

# Validates a built or installed VST3 with pluginval, building the pinned version if it is absent from PATH.
# The arguments are the artifact path and strictness level. AU validation requires an installed, registered component.
plugin_validate_vst3() {
    local vst3="$1"
    local level="$2"
    plugin_check_validation_level "$level"
    if [ "$BASH_PLATFORM" = "windows" ]; then
        vst3=$(cygpath -w "$vst3")
    fi
    if ! command -v pluginval > /dev/null 2>&1; then
        require_command cmake
        print_magenta "pluginval not found in PATH, building the pinned version for VST3 validation"
        cmake "-DSTRICTNESS=$level" "-DPLUGIN=$vst3" -P "$REPO_ROOT/cpp/cmake/RunPluginval.cmake"
        return
    fi
    print_magenta "Validating the VST3 with pluginval at level $level"
    pluginval --strictness-level "$level" --validate "$vst3"
}

# Runs the plugin's unit suites with bounded discovery and execution, failing when no test is registered.
plugin_run_tests() {
    ctest --test-dir "$1" --build-config "$2" --output-on-failure --no-tests=error --timeout 180
}

# Print the plugin version from plugins/CMakeLists.txt.
get_plugin_version() {
    awk '/^project\(/,/\)/ { if ($1 == "VERSION") { print $2; exit } }' "$REPO/CMakeLists.txt"
}

# Print the MS Control version from plugins/ms-control/MSControl.cmake, which is independent of ImageControl's.
get_ms_control_version() {
    awk '$1 == "set(MS_CONTROL_VERSION" { sub(/\)$/, "", $2); print $2; exit }' "$REPO/ms-control/MSControl.cmake"
}
