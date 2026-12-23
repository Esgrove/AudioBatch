# The AUv2 of a Rust plugin subclasses Apple's AudioUnitSDK and statically links the plugin's Rust callback table.
# IMAGE_CONTROL_AU_PRODUCT selects the plugin, and each plugin needs a build directory of its own.
# Nothing here installs or registers the component.
cmake_minimum_required(VERSION 4.2)

set(CMAKE_OSX_DEPLOYMENT_TARGET "15.0" CACHE STRING "Minimum macOS version")
project(ImageControlRSAU LANGUAGES C CXX OBJC OBJCXX)

if(NOT APPLE OR NOT CMAKE_SYSTEM_NAME STREQUAL "Darwin")
    message(FATAL_ERROR "ImageControlRSAU requires macOS")
endif()
if(NOT CMAKE_OSX_DEPLOYMENT_TARGET VERSION_EQUAL "15.0")
    message(FATAL_ERROR "The AU and Rust archive must both target macOS 15.0")
endif()
if(NOT CMAKE_BUILD_TYPE MATCHES "^(Debug|Release)$" OR CMAKE_CONFIGURATION_TYPES)
    message(FATAL_ERROR "Use a single-configuration generator with Debug or Release matching the Rust profile")
endif()
if(NOT CMAKE_OSX_ARCHITECTURES MATCHES "^(arm64|x86_64)$")
    message(FATAL_ERROR "Set CMAKE_OSX_ARCHITECTURES to the single architecture of the Rust archive")
endif()

set(IMAGE_CONTROL_AU_PRODUCT "image-control" CACHE STRING "Rust plugin to build: image-control or ms-control")
set_property(CACHE IMAGE_CONTROL_AU_PRODUCT PROPERTY STRINGS image-control ms-control)
# The magic, table function, and bypass parameter are those of the plugin's Rust description.
# The class stem and the four-character subtype identify the component to hosts, and the state key its saved state.
if(IMAGE_CONTROL_AU_PRODUCT STREQUAL "image-control")
    set(IMAGE_CONTROL_AU_NAME "ImageControl RS")
    set(IMAGE_CONTROL_AU_DESCRIPTION "Multiband mid/side stereo imager")
    set(IMAGE_CONTROL_AU_BUNDLE_IDENTIFIER com.esgrove.imagecontrol-rs.au)
    set(IMAGE_CONTROL_AU_SUBTYPE Egir)
    set(IMAGE_CONTROL_AU_TABLE_MAGIC 0x45676972)
    set(IMAGE_CONTROL_AU_TABLE_FUNCTION image_control_au_table)
    set(IMAGE_CONTROL_AU_STATE_KEY ImageControlRSState)
    set(IMAGE_CONTROL_AU_BYPASS_PARAMETER 28)
    set(IMAGE_CONTROL_AU_CLASS_STEM ImageControlRS)
    set(IMAGE_CONTROL_AU_ARCHIVE_NAME libimage_control_plugin_rs.a)
elseif(IMAGE_CONTROL_AU_PRODUCT STREQUAL "ms-control")
    set(IMAGE_CONTROL_AU_NAME "MS Control RS")
    set(IMAGE_CONTROL_AU_DESCRIPTION "Mid/Side control for single tracks")
    set(IMAGE_CONTROL_AU_BUNDLE_IDENTIFIER com.esgrove.mscontrol-rs.au)
    set(IMAGE_CONTROL_AU_SUBTYPE Emsr)
    set(IMAGE_CONTROL_AU_TABLE_MAGIC 0x456D7372)
    set(IMAGE_CONTROL_AU_TABLE_FUNCTION ms_control_au_table)
    set(IMAGE_CONTROL_AU_STATE_KEY MSControlRSState)
    set(IMAGE_CONTROL_AU_BYPASS_PARAMETER 23)
    set(IMAGE_CONTROL_AU_CLASS_STEM MSControlRS)
    set(IMAGE_CONTROL_AU_ARCHIVE_NAME libms_control_plugin_rs.a)
else()
    message(FATAL_ERROR "IMAGE_CONTROL_AU_PRODUCT must be image-control or ms-control")
endif()

set(IMAGE_CONTROL_RUST_LIBRARY "" CACHE FILEPATH "Absolute matching-profile Rust static library exporting the AU table")
set(IMAGE_CONTROL_VERSION "" CACHE STRING "Semantic version of the selected plugin")
if(NOT IS_ABSOLUTE "${IMAGE_CONTROL_RUST_LIBRARY}" OR NOT EXISTS "${IMAGE_CONTROL_RUST_LIBRARY}")
    message(
        FATAL_ERROR "IMAGE_CONTROL_RUST_LIBRARY must name an existing absolute ${IMAGE_CONTROL_AU_ARCHIVE_NAME} path"
    )
endif()
get_filename_component(IMAGE_CONTROL_RUST_LIBRARY_NAME "${IMAGE_CONTROL_RUST_LIBRARY}" NAME)
if(NOT IMAGE_CONTROL_RUST_LIBRARY_NAME STREQUAL IMAGE_CONTROL_AU_ARCHIVE_NAME)
    message(FATAL_ERROR "IMAGE_CONTROL_RUST_LIBRARY must be ${IMAGE_CONTROL_AU_ARCHIVE_NAME}")
endif()
if(NOT IMAGE_CONTROL_VERSION MATCHES "^[0-9]+\\.[0-9]+\\.[0-9]+$")
    message(FATAL_ERROR "IMAGE_CONTROL_VERSION must be the Rust package's numeric major.minor.patch version")
endif()

# Architecture is inspectable in the archive. The caller owns matching Cargo's profile and deployment target.
execute_process(
    COMMAND /usr/bin/lipo -archs "${IMAGE_CONTROL_RUST_LIBRARY}"
    OUTPUT_VARIABLE IMAGE_CONTROL_ARCHIVE_ARCHITECTURES
    OUTPUT_STRIP_TRAILING_WHITESPACE COMMAND_ERROR_IS_FATAL ANY
)
if(NOT IMAGE_CONTROL_ARCHIVE_ARCHITECTURES STREQUAL CMAKE_OSX_ARCHITECTURES)
    message(FATAL_ERROR "Rust archive architecture ${IMAGE_CONTROL_ARCHIVE_ARCHITECTURES} does not match CMake")
endif()

set(CMAKE_CXX_STANDARD 23)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_OBJCXX_STANDARD 23)
set(CMAKE_OBJCXX_STANDARD_REQUIRED ON)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)
set(CMAKE_POSITION_INDEPENDENT_CODE ON)
set(CMAKE_SKIP_INSTALL_RULES ON)

include(FetchContent)
# AudioUnitSDK 1.4.0. The full commit was resolved with the GitHub API from the annotated Apple release tag.
FetchContent_Declare(
    image_control_audio_unit_sdk
    GIT_REPOSITORY https://github.com/apple/AudioUnitSDK.git
    GIT_TAG bd98b31feff57a15989fcfab4cd86dc63382b1ac GIT_SUBMODULES ""
    SOURCE_SUBDIR image-control-no-subdirectory
)
FetchContent_MakeAvailable(image_control_audio_unit_sdk)

# Only the SDK parts an effect uses. The SDK keeps its own warning policy, so it is a separate library.
set(IMAGE_CONTROL_AU_SDK_SOURCE_DIR "${image_control_audio_unit_sdk_SOURCE_DIR}/src/AudioUnitSDK")
add_library(
    ImageControlAudioUnitSDK STATIC
    "${IMAGE_CONTROL_AU_SDK_SOURCE_DIR}/AUBase.cpp"
    "${IMAGE_CONTROL_AU_SDK_SOURCE_DIR}/AUBuffer.cpp"
    "${IMAGE_CONTROL_AU_SDK_SOURCE_DIR}/AUBufferAllocator.cpp"
    "${IMAGE_CONTROL_AU_SDK_SOURCE_DIR}/AUEffectBase.cpp"
    "${IMAGE_CONTROL_AU_SDK_SOURCE_DIR}/AUInputElement.cpp"
    "${IMAGE_CONTROL_AU_SDK_SOURCE_DIR}/AUOutputElement.cpp"
    "${IMAGE_CONTROL_AU_SDK_SOURCE_DIR}/AUPlugInDispatch.cpp"
    "${IMAGE_CONTROL_AU_SDK_SOURCE_DIR}/AUScopeElement.cpp"
    "${IMAGE_CONTROL_AU_SDK_SOURCE_DIR}/ComponentBase.cpp"
)
target_include_directories(ImageControlAudioUnitSDK SYSTEM PUBLIC "${image_control_audio_unit_sdk_SOURCE_DIR}/include")
target_link_libraries(
    ImageControlAudioUnitSDK PUBLIC "-framework AudioToolbox" "-framework AudioUnit" "-framework CoreAudio"
                                    "-framework CoreFoundation"
)

add_library(ImageControlRust STATIC IMPORTED GLOBAL)
set_target_properties(ImageControlRust PROPERTIES IMPORTED_LOCATION "${IMAGE_CONTROL_RUST_LIBRARY}")

# libobjc keeps one class per name across every component in a host process.
# A configure-time suffix keeps the view classes distinct from other builds of this plugin.
if(NOT IMAGE_CONTROL_AU_VIEW_SUFFIX)
    string(
        RANDOM
        LENGTH 12
        ALPHABET 0123456789abcdef suffix
    )
    set(IMAGE_CONTROL_AU_VIEW_SUFFIX "${suffix}" CACHE INTERNAL "Build-unique Cocoa view class suffix")
endif()
string(REPLACE "." "_" IMAGE_CONTROL_AU_VIEW_VERSION "${IMAGE_CONTROL_VERSION}")
set(IMAGE_CONTROL_AU_VIEW_STEM
    "${IMAGE_CONTROL_AU_CLASS_STEM}_Esgr_${IMAGE_CONTROL_AU_SUBTYPE}_${IMAGE_CONTROL_AU_VIEW_VERSION}_${IMAGE_CONTROL_AU_VIEW_SUFFIX}"
)
string(REPLACE "." ";" IMAGE_CONTROL_VERSION_PARTS "${IMAGE_CONTROL_VERSION}")
list(GET IMAGE_CONTROL_VERSION_PARTS 0 IMAGE_CONTROL_VERSION_MAJOR)
list(GET IMAGE_CONTROL_VERSION_PARTS 1 IMAGE_CONTROL_VERSION_MINOR)
list(GET IMAGE_CONTROL_VERSION_PARTS 2 IMAGE_CONTROL_VERSION_PATCH)
math(
    EXPR IMAGE_CONTROL_AU_COMPONENT_VERSION
    "(${IMAGE_CONTROL_VERSION_MAJOR} << 16) | (${IMAGE_CONTROL_VERSION_MINOR} << 8) | ${IMAGE_CONTROL_VERSION_PATCH}"
)
configure_file(Info.plist.in "${CMAKE_BINARY_DIR}/ImageControlRSAU-Info.plist" @ONLY)
file(WRITE "${CMAKE_BINARY_DIR}/ImageControlRSAU-exports.txt" "_ImageControlRSAUFactory\n")

add_library(ImageControlRSAU MODULE src/ImageControlAU.mm src/ImageControlAUView.mm)
target_include_directories(ImageControlRSAU PRIVATE include src)
target_compile_definitions(
    ImageControlRSAU
    PRIVATE
        IMAGE_CONTROL_AU_BUNDLE_IDENTIFIER="${IMAGE_CONTROL_AU_BUNDLE_IDENTIFIER}"
        IMAGE_CONTROL_AU_BYPASS_PARAMETER=${IMAGE_CONTROL_AU_BYPASS_PARAMETER}
        IMAGE_CONTROL_AU_NAME="${IMAGE_CONTROL_AU_NAME}"
        IMAGE_CONTROL_AU_STATE_KEY="${IMAGE_CONTROL_AU_STATE_KEY}"
        IMAGE_CONTROL_AU_TABLE_FUNCTION=${IMAGE_CONTROL_AU_TABLE_FUNCTION}
        IMAGE_CONTROL_AU_TABLE_MAGIC=${IMAGE_CONTROL_AU_TABLE_MAGIC}
        IMAGE_CONTROL_AU_VIEW_FACTORY=${IMAGE_CONTROL_AU_VIEW_STEM}_ViewFactory
        IMAGE_CONTROL_AU_VIEW_FACTORY_NAME="${IMAGE_CONTROL_AU_VIEW_STEM}_ViewFactory"
        IMAGE_CONTROL_AU_VIEW_CONTAINER=${IMAGE_CONTROL_AU_VIEW_STEM}_View
)
target_compile_options(
    ImageControlRSAU
    PRIVATE
        -fobjc-arc
        -Wall
        -Wextra
        -Wpedantic
        -Wshadow
        -Wconversion
        -Wsign-conversion
        -Wdouble-promotion
        -Wfloat-equal
        -Wold-style-cast
        -Wnon-virtual-dtor
        -Wimplicit-fallthrough
        -Wfunction-effects
        -Werror
)
target_link_libraries(ImageControlRSAU PRIVATE ImageControlAudioUnitSDK ImageControlRust)
# The factory is the only export. Dead stripping drops the archive's unused VST3 and CLAP entry points.
target_link_options(
    ImageControlRSAU PRIVATE "LINKER:-exported_symbols_list,${CMAKE_BINARY_DIR}/ImageControlRSAU-exports.txt"
    "LINKER:-dead_strip"
)
set_target_properties(
    ImageControlRSAU
    PROPERTIES
        BUNDLE TRUE
        BUNDLE_EXTENSION component
        OUTPUT_NAME "${IMAGE_CONTROL_AU_NAME}"
        MACOSX_BUNDLE_INFO_PLIST "${CMAKE_BINARY_DIR}/ImageControlRSAU-Info.plist"
        LIBRARY_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}"
        XCODE_ATTRIBUTE_CODE_SIGNING_ALLOWED NO
        XCODE_ATTRIBUTE_CODE_SIGNING_REQUIRED NO
)
# Rust's native dependencies are system frameworks, not another plugin or a build-tree dylib.
target_link_libraries(
    ImageControlRSAU
    PRIVATE
        "-framework Accelerate"
        "-framework AppKit"
        "-framework AudioToolbox"
        "-framework AudioUnit"
        "-framework CoreAudio"
        "-framework CoreGraphics"
        "-framework CoreVideo"
        "-framework IOKit"
        "-framework Metal"
        "-framework QuartzCore"
        "-framework Security"
        "-framework SystemConfiguration"
        "-lobjc"
        "-liconv"
)
# CMake writes the bundle plist during configuration. Signing runs on every packaging or qualification build.
add_custom_target(
    ImageControlRSAUFinalize
    COMMAND "${CMAKE_COMMAND}" -E copy "${CMAKE_BINARY_DIR}/ImageControlRSAU-Info.plist"
            "$<TARGET_BUNDLE_DIR:ImageControlRSAU>/Contents/Info.plist"
    COMMAND /usr/bin/codesign --force --sign - --timestamp=none "$<TARGET_BUNDLE_DIR:ImageControlRSAU>"
    COMMAND /usr/bin/codesign --verify --deep --strict "$<TARGET_BUNDLE_DIR:ImageControlRSAU>"
    DEPENDS ImageControlRSAU
    VERBATIM
)

# fmt 12.2.1 at the C++ application's pin, header-only, for the qualification hosts only.
FetchContent_Declare(
    image_control_fmt
    GIT_REPOSITORY https://github.com/fmtlib/fmt.git
    GIT_TAG 208219daff58f2a7438f6931cc2ddc358acf33ef GIT_SUBMODULES ""
    SOURCE_SUBDIR image-control-no-subdirectory
)
FetchContent_MakeAvailable(image_control_fmt)
set(IMAGE_CONTROL_FMT_INCLUDE_DIR "${image_control_fmt_SOURCE_DIR}/include")

# The exact path is stable for xtask and CTest. No registration service, plugin folders, or auval is involved.
set(IMAGE_CONTROL_AU_BUNDLE "${CMAKE_BINARY_DIR}/${IMAGE_CONTROL_AU_NAME}.component" CACHE INTERNAL
                                                                                           "Build-tree AU bundle"
)
message(STATUS "${IMAGE_CONTROL_AU_NAME} AU bundle: ${IMAGE_CONTROL_AU_BUNDLE}")
message(STATUS "Rust profile must match CMAKE_BUILD_TYPE=${CMAKE_BUILD_TYPE}")

option(IMAGE_CONTROL_AU_BUILD_TESTS "Build the isolated native AU qualification host" ON)
# The qualification and realtime hosts expect the parameters and the latency of ImageControl RS.
if(IMAGE_CONTROL_AU_BUILD_TESTS AND IMAGE_CONTROL_AU_PRODUCT STREQUAL "image-control")
    enable_testing()
    find_program(IMAGE_CONTROL_UV uv REQUIRED)
    add_executable(ImageControlRSAUHost tests/AUHost.mm)
    target_compile_definitions(
        ImageControlRSAUHost PRIVATE FMT_HEADER_ONLY IMAGE_CONTROL_VERSION="${IMAGE_CONTROL_VERSION}"
    )
    target_compile_options(ImageControlRSAUHost PRIVATE -fobjc-arc)
    target_include_directories(ImageControlRSAUHost SYSTEM PRIVATE "${IMAGE_CONTROL_FMT_INCLUDE_DIR}")
    target_link_libraries(
        ImageControlRSAUHost PRIVATE "-framework AudioToolbox" "-framework AudioUnit" "-framework AppKit"
                                     "-framework CoreFoundation"
    )
    target_compile_options(
        ImageControlRSAUHost
        PRIVATE
            -Wall
            -Wextra
            -Wpedantic
            -Wshadow
            -Wconversion
            -Wsign-conversion
            -Wdouble-promotion
            -Wfloat-equal
            -Wold-style-cast
            -Wnon-virtual-dtor
            -Wimplicit-fallthrough
            -Werror
    )
    add_dependencies(ImageControlRSAUHost ImageControlRSAUFinalize)
    add_test(NAME ImageControlRSAUHost COMMAND ImageControlRSAUHost --bundle "${IMAGE_CONTROL_AU_BUNDLE}")
    set_tests_properties(ImageControlRSAUHost PROPERTIES TIMEOUT 90 LABELS "au;qualification")
    add_test(
        NAME ImageControlRSAUUpstreamAudit
        COMMAND "${IMAGE_CONTROL_UV}" run --script "${CMAKE_CURRENT_SOURCE_DIR}/tests/audit_upstream.py" --source
                "${image_control_audio_unit_sdk_SOURCE_DIR}"
    )
    set_tests_properties(ImageControlRSAUUpstreamAudit PROPERTIES TIMEOUT 30 LABELS "au;dependency-audit")
endif()

if(IMAGE_CONTROL_AU_PRODUCT STREQUAL "image-control")
    include("${CMAKE_CURRENT_LIST_DIR}/realtime.cmake")
endif()
