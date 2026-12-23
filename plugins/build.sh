#!/bin/bash
set -eo pipefail

DIR=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
# shellcheck source=plugins/common.sh
source "$DIR/common.sh"

# Builds the ImageControl and MS Control VST3 plugins, and on macOS their Audio Units,
# defaulting to Release mode in plugins/cmake-build-release.
# Optionally runs unit tests and validates the built VST3s with pluginval. install.sh installs and validates bundles.
# On macOS, --auv3 also builds the AUv3 and its Standalone container app in a separate Xcode workspace.
# Needs the JUCE submodule in cpp/JUCE: git submodule update --init cpp/JUCE

USAGE="Usage: $0 [OPTIONS]

Build the ImageControl and MS Control VST3 plugins, and on macOS their Audio Units.
On Windows, Ninja with MSVC is used by default. Pass --visual-studio to use the Visual Studio generator instead.
Release builds go into cmake-build-release/, Debug into cmake-build-debug/,
and other build types into cmake-build-<type>/. The Visual Studio workspace uses cmake-build-vs-<type>/.
Use install.sh to install the bundles into the plugin folders.

OPTIONS: All options are optional
    -h | --help
        Display these instructions.

    -p | --print
        Only print the paths of the VST3 bundles without building, one per line, ImageControl first.

    -n | --ninja
        Use Ninja as the build system, which is the default on both platforms.

    -s | --visual-studio
        Use Visual Studio as the build system (Windows only, default is Ninja).

    -r | --reuse
        Skip CMake generation and reuse the existing build directory.

    -c | --clean
        Delete the selected build directory before configuring.
        Cannot be used with --reuse.

    -b | --build-type <type>
        Specify build type for CMake. Default is 'Release'.

    -d | --debug
        Select Debug, equivalent to --build-type Debug.
        When combined with --build-type, the last selection wins.

    -t | --test
        Also build and run the unit tests.

    -V | --validate
        Validate the built VST3s with pluginval, without installing the plugins.
        Use pluginval from PATH, or fetch and build the pinned version in ../.deps/ if missing.
        Audio Unit validation with auval requires install.sh --validate.

    -L | --validation-level <5-10>
        Set pluginval strictness and enable validation. Default is 5.

    -a | --auv3
        Also build the AUv3 app extension in its Standalone container app (macOS only).
        JUCE builds AUv3 only with the Xcode generator, so it uses cmake-build-xcode-<type>/.

    -v | --verbose
        Display commands being executed."

# Parses the build options before any build work.
parse_arguments() {
    BUILD_AUV3=false
    PRINT_ONLY=false
    USE_NINJA=true
    REUSE_BUILD_DIR=false
    CLEAN_BUILD_DIR=false
    RUN_TESTS=false
    VALIDATE=false
    VALIDATION_LEVEL=5
    BUILD_TYPE="Release"

    while [ $# -gt 0 ]; do
        case "$1" in
            -h | --help)
                print_usage_and_exit 0
                ;;
            -p | --print)
                PRINT_ONLY=true
                ;;
            -n | --ninja)
                USE_NINJA=true
                ;;
            -s | --visual-studio)
                if [ "$BASH_PLATFORM" != "windows" ]; then
                    print_error_and_exit "--visual-studio is only supported on Windows."
                fi
                USE_NINJA=false
                ;;
            -r | --reuse)
                REUSE_BUILD_DIR=true
                ;;
            -c | --clean)
                CLEAN_BUILD_DIR=true
                ;;
            -b | --build-type)
                if [ $# -lt 2 ]; then
                    print_error_and_exit "Missing value for $1."
                fi
                BUILD_TYPE="$2"
                shift
                ;;
            -d | --debug)
                BUILD_TYPE="Debug"
                ;;
            -t | --test)
                RUN_TESTS=true
                ;;
            -V | --validate)
                VALIDATE=true
                ;;
            -L | --validation-level)
                if [ $# -lt 2 ]; then
                    print_error_and_exit "Missing value for --validation-level."
                fi
                VALIDATION_LEVEL="$2"
                VALIDATE=true
                shift
                ;;
            -a | --auv3)
                BUILD_AUV3=true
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

    plugin_check_validation_level "$VALIDATION_LEVEL"
    if [ "$CLEAN_BUILD_DIR" = true ] && [ "$REUSE_BUILD_DIR" = true ]; then
        print_error_and_exit "--clean and --reuse cannot be used together."
    fi
    if [ "$BUILD_AUV3" = true ] && [ "$BASH_PLATFORM" != "mac" ]; then
        print_error_and_exit "--auv3 is only supported on macOS."
    fi
    case "$BUILD_TYPE" in
        "" | *[!a-zA-Z0-9_-]*)
            print_error_and_exit "Build type must contain only letters, numbers, underscores, or hyphens."
            ;;
    esac

    BUILD_DIR=$(plugin_build_dir "$BUILD_TYPE" "$USE_NINJA")
    BUNDLES=()
    AU_BUNDLES=()
    local product
    for product in "${PLUGIN_PRODUCTS[@]}"; do
        plugin_read_product "$product"
        BUNDLES+=("$(plugin_vst3_bundle "$BUILD_DIR" "$BUILD_TYPE" "$PRODUCT_TARGET" "$PRODUCT_NAME")")
        AU_BUNDLES+=("$(plugin_au_bundle "$BUILD_DIR" "$BUILD_TYPE" "$PRODUCT_TARGET" "$PRODUCT_NAME")")
    done
    AUV3_BUILD_DIR=$(plugin_auv3_build_dir "$BUILD_TYPE")
    AUV3_APP=$(plugin_auv3_app "$BUILD_TYPE")
}

# Prepares the selected targets and preserves configure/reuse/clean ordering.
prepare_plugin_build() {
    require_command cmake
    if [ ! -f "$REPO_ROOT/cpp/JUCE/CMakeLists.txt" ]; then
        print_error_and_exit "JUCE submodule not found, run: git submodule update --init cpp/JUCE"
    fi

    TARGETS=(--target ImageControl_VST3 MSControl_VST3)
    if [ "$BASH_PLATFORM" = "mac" ]; then
        TARGETS=(--target ImageControl_VST3Sign ImageControl_AUSign MSControl_VST3Sign MSControl_AUSign)
    fi
    if [ "$RUN_TESTS" = true ]; then
        TARGETS+=(ImageControlTests ImageControlParity MSControlTests)
    fi

    if [ "$CLEAN_BUILD_DIR" = true ]; then
        print_yellow "Deleting $BUILD_DIR"
        rm -rf "${BUILD_DIR:?}"
    fi

    print_magenta "Building ImageControl and MS Control into $BUILD_DIR"
    if [ "$REUSE_BUILD_DIR" = true ]; then
        if [ ! -f "$BUILD_DIR/CMakeCache.txt" ]; then
            print_error_and_exit "No CMake build directory to reuse at $BUILD_DIR"
        fi
    else
        BUILD_TESTS=OFF
        if [ "$RUN_TESTS" = true ]; then
            BUILD_TESTS=ON
        fi
        plugin_configure "$BUILD_DIR" "$BUILD_TYPE" "$USE_NINJA" "$BUILD_TESTS"
    fi
    if [ "$USE_NINJA" = true ]; then
        load_msvc_environment
    fi
    if [ "$BUILD_AUV3" = true ]; then
        prepare_auv3_build
    fi
}

# Prepares the separate Xcode workspace of the AUv3 with the same clean and reuse choices.
prepare_auv3_build() {
    if [ "$CLEAN_BUILD_DIR" = true ]; then
        print_yellow "Deleting $AUV3_BUILD_DIR"
        rm -rf "${AUV3_BUILD_DIR:?}"
    fi
    if [ "$REUSE_BUILD_DIR" = true ]; then
        if [ ! -f "$AUV3_BUILD_DIR/CMakeCache.txt" ]; then
            print_error_and_exit "No CMake build directory to reuse at $AUV3_BUILD_DIR"
        fi
    else
        plugin_configure_auv3 "$AUV3_BUILD_DIR" "$BUILD_TYPE"
    fi
}

# Builds the Standalone container app, which builds and embeds the AUv3 extension.
build_auv3() {
    print_magenta "Building the ImageControl AUv3 into $AUV3_BUILD_DIR"
    cmake --build "$AUV3_BUILD_DIR" --config "$BUILD_TYPE" --target ImageControlAUv3_Standalone
    local extension="$AUV3_APP/Contents/PlugIns/ImageControl AUv3.appex"
    if [ ! -d "$extension" ]; then
        print_error_and_exit "AUv3 extension not found after the build: $extension"
    fi
    codesign --verify --deep --strict "$AUV3_APP"
    print_green "Built: $AUV3_APP"
}

# Builds the selected formats and checks that every requested bundle exists.
build_plugin_formats() {
    cmake --build "$BUILD_DIR" --config "$BUILD_TYPE" "${TARGETS[@]}"

    local bundle
    for bundle in "${BUNDLES[@]}"; do
        if [ ! -d "$bundle" ]; then
            print_error_and_exit "Bundle not found after the build: $bundle"
        fi
        print_green "Built: $bundle"
    done
    if [ "$BASH_PLATFORM" = "mac" ]; then
        for bundle in "${AU_BUNDLES[@]}"; do
            if [ ! -d "$bundle" ]; then
                print_error_and_exit "Audio Unit not found after the build: $bundle"
            fi
            print_green "Built: $bundle"
        done
    fi
}

# Prints the VST3 bundle paths, or builds the plugins and runs the requested tests and validation.
build_plugin() {
    parse_arguments "$@"
    if [ "$PRINT_ONLY" = true ]; then
        printf '%s\n' "${BUNDLES[@]}"
        return 0
    fi
    prepare_plugin_build
    build_plugin_formats
    if [ "$BUILD_AUV3" = true ]; then
        build_auv3
    fi
    if [ "$RUN_TESTS" = true ]; then
        print_magenta "Running the unit tests"
        plugin_run_tests "$BUILD_DIR" "$BUILD_TYPE"
    fi

    local bundle
    if [ "$VALIDATE" = true ]; then
        for bundle in "${BUNDLES[@]}"; do
            plugin_validate_vst3 "$bundle" "$VALIDATION_LEVEL"
        done
    fi

    printf '%s\n' "${BUNDLES[@]}"
}

build_plugin "$@"
