# AudioBatch
# Akseli Lukkarila
# 2023-2026

cmake_minimum_required(VERSION 4.2)

# Select the same SDK for compiler detection and dependency discovery, including builds without a preset.
# Keep explicit SDK choices, including SDKROOT from the environment.
if(CMAKE_HOST_APPLE
   AND NOT CMAKE_OSX_SYSROOT
   AND "$ENV{SDKROOT}" STREQUAL ""
)
    set(CMAKE_OSX_SYSROOT macosx CACHE STRING "macOS SDK" FORCE)
endif()
if(CMAKE_HOST_APPLE AND NOT CMAKE_OSX_DEPLOYMENT_TARGET)
    set(CMAKE_OSX_DEPLOYMENT_TARGET "15.0" CACHE STRING "Minimum macOS version")
endif()

project(
    "AudioBatch"
    VERSION 2.1.3
    DESCRIPTION "Batch analyze and process audio files"
    HOMEPAGE_URL "https://github.com/Esgrove/AudioBatch"
    LANGUAGES CXX C
)

include(FetchContent)
include(GNUInstallDirs)
option(BUILD_TESTING "Build AudioBatch tests" ON)

set(CMAKE_CXX_STANDARD 23)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_CXX_SCAN_FOR_MODULES OFF)
# Export compile commands for clang-tidy
# Note: only works with makefile and ninja generators
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

message(STATUS "CMake Version: ${CMAKE_VERSION}")
message(STATUS "CMake source dir: ${CMAKE_SOURCE_DIR}")

# Git hash
execute_process(
    COMMAND git rev-parse --short HEAD
    WORKING_DIRECTORY "${CMAKE_SOURCE_DIR}"
    OUTPUT_VARIABLE GIT_HASH
    OUTPUT_STRIP_TRAILING_WHITESPACE
)
# Git branch
execute_process(
    COMMAND git branch --show-current
    WORKING_DIRECTORY "${CMAKE_SOURCE_DIR}"
    OUTPUT_VARIABLE GIT_BRANCH
    OUTPUT_STRIP_TRAILING_WHITESPACE
)
# Latest version tag, such as v1.0.0, annotated or not
execute_process(
    COMMAND git describe --tags --abbrev=0 --match "v[0-9]*"
    WORKING_DIRECTORY "${CMAKE_SOURCE_DIR}"
    OUTPUT_VARIABLE GIT_TAG
    OUTPUT_STRIP_TRAILING_WHITESPACE ERROR_QUIET
)
# Build number: the commits since the latest version tag, or all commits when there is no tag yet
if(GIT_TAG)
    set(BUILD_NUMBER_RANGE "${GIT_TAG}..HEAD")
else()
    set(BUILD_NUMBER_RANGE "HEAD")
endif()
execute_process(
    COMMAND git rev-list --count ${BUILD_NUMBER_RANGE}
    WORKING_DIRECTORY "${CMAKE_SOURCE_DIR}"
    OUTPUT_VARIABLE BUILD_NUMBER
    OUTPUT_STRIP_TRAILING_WHITESPACE
)
if(NOT BUILD_NUMBER)
    set(BUILD_NUMBER 0)
endif()

# The git values above are only read when CMake configures,
# so reconfigure when HEAD moves, the current branch gets a new commit, or a tag is added or moved.
# Without this, an existing build directory keeps the commit and build number it was first configured with.
# The paths come from git, so they also resolve in a worktree, where .git is a file.
execute_process(
    COMMAND git symbolic-ref -q HEAD
    WORKING_DIRECTORY "${CMAKE_SOURCE_DIR}"
    OUTPUT_VARIABLE GIT_HEAD_REF
    OUTPUT_STRIP_TRAILING_WHITESPACE ERROR_QUIET
)
foreach(git_path HEAD packed-refs refs/tags ${GIT_HEAD_REF})
    execute_process(
        COMMAND git rev-parse --path-format=absolute --git-path ${git_path}
        WORKING_DIRECTORY "${CMAKE_SOURCE_DIR}"
        OUTPUT_VARIABLE git_file
        OUTPUT_STRIP_TRAILING_WHITESPACE ERROR_QUIET
    )
    # The Visual Studio generators only accept files as custom build dependencies and warn (MSB8064) about a directory.
    if(git_file
       AND EXISTS "${git_file}"
       AND NOT (IS_DIRECTORY "${git_file}" AND CMAKE_GENERATOR MATCHES "Visual Studio")
    )
        set_property(
            DIRECTORY
            APPEND
            PROPERTY CMAKE_CONFIGURE_DEPENDS "${git_file}"
        )
    endif()
endforeach()

# Date and time
string(TIMESTAMP DATE "%Y-%m-%d" UTC)
string(
    TIMESTAMP
    TIMESTAMP "%Y-%m-%d_%H%M"
    UTC
)

set(APP_BUILD_VERSION "${CMAKE_PROJECT_VERSION}.${BUILD_NUMBER}")
set(APP_BUILD_NAME "${CMAKE_PROJECT_NAME}_${APP_BUILD_VERSION}_${GIT_HASH}_${TIMESTAMP}")

# Version text printed by --version: version, date, commit, and branch.
# The branch is left out when it is empty, for example on a detached HEAD in CI.
set(APP_VERSION_STRING "${APP_BUILD_VERSION} ${DATE} ${GIT_HASH}")
if(GIT_BRANCH)
    string(APPEND APP_VERSION_STRING " ${GIT_BRANCH}")
endif()

message(STATUS "Build name: ${APP_BUILD_NAME}")

# The version constants go into a generated header instead of compile definitions,
# so a new commit or date only rebuilds the files that include it.
# configure_file leaves the header untouched when its content does not change.
set(AUDIOBATCH_GENERATED_DIR "${CMAKE_CURRENT_BINARY_DIR}/generated")
configure_file("src/utils/version.h.in" "${AUDIOBATCH_GENERATED_DIR}/utils/version.h" @ONLY)

# The icons, fonts and test fixtures live at the repository root, shared with the Rust port.
cmake_path(SET AUDIOBATCH_ASSETS_DIR NORMALIZE "${CMAKE_SOURCE_DIR}/../assets")
cmake_path(SET AUDIOBATCH_FIXTURES_DIR NORMALIZE "${CMAKE_SOURCE_DIR}/../fixtures")

if(WIN32)
    set(ICON_FILE "${AUDIOBATCH_ASSETS_DIR}/icon_win.png")
else()
    # macOS settings
    set(CMAKE_OSX_DEPLOYMENT_TARGET "15.0" CACHE STRING "Minimum macOS version")
    # Xcode: Disable automatic build scheme generation.
    # Instead, explicitly specify which targets require schemes.
    set(CMAKE_XCODE_GENERATE_SCHEME OFF)
    set(CMAKE_XCODE_ATTRIBUTE_DEAD_CODE_STRIPPING YES)
    set(ICON_FILE "${AUDIOBATCH_ASSETS_DIR}/icon_mac.png")
endif()

if(APPLE)
    # Keep the PNG fallback for older macOS versions alongside the layered Icon Composer artwork.
    set(ICON_COMPOSER_BUNDLE "${AUDIOBATCH_ASSETS_DIR}/icon_mac.icon")
endif()

# Use ccache for compilation caching when available.
# Must be set before any targets are created so it also covers JUCE and the fetched dependencies.
# Only enabled for Ninja and Makefile generators,
# since Xcode and Visual Studio generators need special setup that is not worth the complexity here.
if(CMAKE_GENERATOR MATCHES "Ninja|Unix Makefiles" AND NOT CMAKE_CXX_COMPILER_LAUNCHER)
    find_program(CCACHE_PROGRAM ccache)
    if(CCACHE_PROGRAM)
        message(STATUS "Using ccache: ${CCACHE_PROGRAM}")
        set(CMAKE_C_COMPILER_LAUNCHER "${CCACHE_PROGRAM}")
        set(CMAKE_CXX_COMPILER_LAUNCHER "${CCACHE_PROGRAM}")
    endif()
endif()

# Comma separated sanitizer list such as "address,undefined", empty to disable.
# The flags are global so JUCE and the fetched dependencies are instrumented the same way as project code.
# Must be set before any targets are made. LeakSanitizer is not supported on Apple Silicon.
set(AUDIOBATCH_SANITIZE "" CACHE STRING "Comma separated list of sanitizers to enable, for example address,undefined")

if(AUDIOBATCH_SANITIZE MATCHES "realtime")
    if(NOT AUDIOBATCH_SANITIZE STREQUAL "realtime")
        message(FATAL_ERROR "RealtimeSanitizer cannot be combined with other sanitizers")
    endif()
    if(NOT APPLE
       OR NOT CMAKE_CXX_COMPILER_ID STREQUAL "Clang"
       OR CMAKE_CROSSCOMPILING
    )
        message(FATAL_ERROR "RealtimeSanitizer needs a native macOS Homebrew LLVM build")
    endif()
    if(NOT BUILD_TESTING)
        message(FATAL_ERROR "RealtimeSanitizer requires BUILD_TESTING=ON")
    endif()
    include(CheckCXXSourceRuns)
    set(CMAKE_REQUIRED_FLAGS "-fsanitize=realtime -fno-omit-frame-pointer -Werror=unknown-attributes")
    set(CMAKE_REQUIRED_LINK_OPTIONS "-fsanitize=realtime")
    check_cxx_source_runs(
        "#if !__has_feature(realtime_sanitizer) || !__has_cpp_attribute(clang::nonblocking)
         #error RealtimeSanitizer instrumentation and nonblocking attribute are required
         #endif
         void callback() [[clang::nonblocking]] {}
         int main() { callback(); return 0; }"
        AUDIOBATCH_RTSAN_RUNTIME_WORKS
    )
    unset(CMAKE_REQUIRED_FLAGS)
    unset(CMAKE_REQUIRED_LINK_OPTIONS)
    if(NOT AUDIOBATCH_RTSAN_RUNTIME_WORKS)
        message(FATAL_ERROR "Clang cannot compile, link, and start the RealtimeSanitizer runtime")
    endif()
endif()

if(AUDIOBATCH_SANITIZE)
    if(MSVC)
        if(NOT AUDIOBATCH_SANITIZE STREQUAL "address")
            message(FATAL_ERROR "MSVC only supports AUDIOBATCH_SANITIZE=address")
        endif()
        add_compile_options(/fsanitize=address)
        # AddressSanitizer cannot be combined with incremental linking
        # or with the runtime checks that Debug builds enable by default.
        set(CMAKE_MSVC_RUNTIME_CHECKS "")
        add_link_options(/INCREMENTAL:NO)
        # Instrumented executables load the AddressSanitizer runtime supplied by the active compiler.
        cmake_path(GET CMAKE_CXX_COMPILER PARENT_PATH msvcBinaryDirectory)
        if(CMAKE_CXX_COMPILER_ID STREQUAL "Clang")
            set(CMAKE_MSVC_RUNTIME_LIBRARY "MultiThreadedDLL")
            execute_process(
                COMMAND "${CMAKE_CXX_COMPILER}" /clang:--print-resource-dir
                OUTPUT_VARIABLE clangResourceDirectory
                OUTPUT_STRIP_TRAILING_WHITESPACE COMMAND_ERROR_IS_FATAL ANY
            )
            file(TO_CMAKE_PATH "${clangResourceDirectory}/lib/windows" msvcBinaryDirectory)
            link_libraries("${msvcBinaryDirectory}/clang_rt.asan_dynamic-x86_64.lib")
            add_link_options("/WHOLEARCHIVE:${msvcBinaryDirectory}/clang_rt.asan_dynamic_runtime_thunk-x86_64.lib")
        endif()
        file(GLOB AUDIOBATCH_ASAN_RUNTIME "${msvcBinaryDirectory}/clang_rt.asan*_dynamic-x86_64.dll")
        if(NOT AUDIOBATCH_ASAN_RUNTIME)
            message(FATAL_ERROR "Could not find the AddressSanitizer runtime in ${msvcBinaryDirectory}")
        endif()
    else()
        # Without -fno-sanitize-recover, UndefinedBehaviorSanitizer prints a finding and continues,
        # so the test run would still pass.
        add_compile_options(-fsanitize=${AUDIOBATCH_SANITIZE} -fno-omit-frame-pointer -fno-sanitize-recover=all)
        add_link_options(-fsanitize=${AUDIOBATCH_SANITIZE})
    endif()
endif()

# Source based code coverage with the Clang instrumentation, for the coverage.sh report.
# The flags are global so every target is instrumented the same way, and the report filters the sources it lists.
# Sanitizers are left out because their runtimes change the code the coverage mapping describes.
option(AUDIOBATCH_COVERAGE "Instrument the build for source based code coverage" OFF)

if(AUDIOBATCH_COVERAGE)
    if(NOT CMAKE_CXX_COMPILER_ID MATCHES "Clang")
        message(FATAL_ERROR "AUDIOBATCH_COVERAGE needs Clang")
    endif()
    if(AUDIOBATCH_SANITIZE)
        message(FATAL_ERROR "AUDIOBATCH_COVERAGE cannot be combined with AUDIOBATCH_SANITIZE")
    endif()
    add_compile_options(-fprofile-instr-generate -fcoverage-mapping)
    add_link_options(-fprofile-instr-generate)
endif()

# libc++ hardening turns out of range access through std::span, std::optional, std::vector and similar into a trap.
# Debug builds use the extensive checks,
# and the other configurations keep the cheap checks that are suitable for release builds.
# MSVC STL hardening adds the same cheap checks to every configuration,
# on top of the iterator debugging that Debug builds already have.
# The mode is global so JUCE and the fetched dependencies use the same checks as project code.
if(APPLE)
    add_compile_definitions(
        _LIBCPP_HARDENING_MODE=$<IF:$<CONFIG:Debug>,_LIBCPP_HARDENING_MODE_EXTENSIVE,_LIBCPP_HARDENING_MODE_FAST>
    )
elseif(MSVC)
    add_compile_definitions(_MSVC_STL_HARDENING=1)
    add_compile_options($<$<COMPILE_LANGUAGE:CXX>:/EHsc>)
endif()

# Adds all the module sources so they appear correctly in the IDE
# Must be set before JUCE is added as a sub-dir (or any targets are made)
# https://github.com/juce-framework/JUCE/commit/6b1b4cf7f6b1008db44411f2c8887d71a3348889
set_property(GLOBAL PROPERTY USE_FOLDERS YES)

include(cmake/Optimizations.cmake)

# Create a "/Modules" directory in the IDE with the JUCE Module code
option(JUCE_ENABLE_MODULE_SOURCE_GROUPS "Show all module sources in IDE projects" ON)

add_subdirectory(JUCE)

find_package(SQLite3 QUIET)

if(SQLite3_FOUND)
    set(AUDIOBATCH_SQLITE_TARGET SQLite3::SQLite3)
else()
    # The amalgamation has no CMakeLists.txt, so FetchContent_MakeAvailable only downloads and extracts it.
    FetchContent_Declare(
        sqlite3
        URL https://www.sqlite.org/2026/sqlite-amalgamation-3510300.zip
        URL_HASH SHA256=acb1e6f5d832484bf6d32b681e858c38add8b2acdfd42ac5df24b8afb46552b4
        DOWNLOAD_EXTRACT_TIMESTAMP TRUE
    )
    FetchContent_MakeAvailable(sqlite3)

    add_library(AudioBatchSQLite STATIC ${sqlite3_SOURCE_DIR}/sqlite3.c)

    target_compile_definitions(AudioBatchSQLite PRIVATE SQLITE_DQS=0 SQLITE_OMIT_LOAD_EXTENSION=1 SQLITE_THREADSAFE=1)

    target_include_directories(AudioBatchSQLite SYSTEM PUBLIC ${sqlite3_SOURCE_DIR})

    set(AUDIOBATCH_SQLITE_TARGET AudioBatchSQLite)
endif()

# On Windows, prefer the static zlib import library
# so taglib does not introduce a runtime dependency on zlib.dll.
# This must be set before taglib is configured, since taglib calls find_package(ZLIB).
# On macOS the system provides no static zlib, so requiring one would make find_package(ZLIB) fail
# and taglib would silently lose support for compressed ID3v2 frames.
# Linking the system libz dynamically is the standard approach there.
if(WIN32)
    set(ZLIB_USE_STATIC_LIBS ON)
endif()
find_package(ZLIB QUIET)

# Windows has no system zlib, and without one TagLib builds with only a status message
# and treats compressed ID3v2 frames as unsupported, which makes metadata copying refuse the whole file.
# Fetch zlib when none is installed, so every build reads the same tags.
if(NOT ZLIB_FOUND)
    # OVERRIDE_FIND_PACKAGE makes TagLib's own find_package(ZLIB) succeed with this copy.
    FetchContent_Declare(
        ZLIB
        GIT_REPOSITORY https://github.com/madler/zlib.git
        # v1.4
        GIT_TAG 99623ef7097352da7993ba614161fd6a311e046e
        EXCLUDE_FROM_ALL OVERRIDE_FIND_PACKAGE
    )
    block()
    set(ZLIB_BUILD_SHARED OFF)
    set(ZLIB_BUILD_TESTING OFF)
    set(ZLIB_INSTALL OFF)
    FetchContent_MakeAvailable(ZLIB)
    endblock()

    # zlib names its static target ZLIB::ZLIBSTATIC, while TagLib links ZLIB::ZLIB.
    # An imported target is used instead of an alias,
    # because TagLib's install export rejects a linked target that no export set contains.
    add_library(ZLIB::ZLIB INTERFACE IMPORTED)
    target_link_libraries(ZLIB::ZLIB INTERFACE zlibstatic)
endif()

# Apple SDK headers are already found through the compiler's sysroot.
# FindZLIB and FindSQLite3 can return the SDK's unversioned symlink as an explicit system include,
# which puts the C headers before libc++ when the compiler uses a different SDK path.
# Omit only SDK root includes, preserving include directories for separately installed libraries.
if(APPLE)
    foreach(system_target IN ITEMS SQLite3::SQLite3 ZLIB::ZLIB)
        if(TARGET ${system_target})
            get_target_property(system_includes ${system_target} INTERFACE_INCLUDE_DIRECTORIES)
            if(system_includes)
                list(FILTER system_includes EXCLUDE REGEX "\\.sdk/usr/include/?$")
                set_target_properties(${system_target} PROPERTIES INTERFACE_INCLUDE_DIRECTORIES "${system_includes}")
            endif()
        endif()
    endforeach()
endif()

# The dependencies are pinned to the commit of their release tag, because a tag can be moved.
# A shallow clone needs a branch or tag name, so these are full clones.
# TagLib is fetched with git instead of an archive, because it has utfcpp as a submodule.
FetchContent_Declare(
    taglib
    GIT_REPOSITORY https://github.com/taglib/taglib.git
    # v2.3
    GIT_TAG 1b94b93762636ebe5733180c3e825be4621e4c7f
)

# Configure taglib build options before populating, so they apply on the first configure
# and remain in effect on subsequent re-configures (when the source is already populated).
set(BUILD_SHARED_LIBS OFF CACHE BOOL "" FORCE)
set(BUILD_EXAMPLES OFF CACHE BOOL "" FORCE)
set(BUILD_BINDINGS OFF CACHE BOOL "" FORCE)
set(VISIBILITY_HIDDEN ON CACHE BOOL "" FORCE)

# FetchContent_MakeAvailable both populates the source (when needed)
# and calls add_subdirectory every time CMake runs, so the `tag` target is always defined for the rest of this build.
block(PROPAGATE taglib_SOURCE_DIR taglib_BINARY_DIR)
set(BUILD_TESTING OFF)
FetchContent_MakeAvailable(taglib)
endblock()

# TagLib does not propagate its build-tree include directories to consumers,
# so add them explicitly so we can include its public headers.
target_include_directories(
    tag
    PUBLIC
        $<BUILD_INTERFACE:${taglib_BINARY_DIR}>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/ape>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/flac>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/mp4>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/mpeg/id3v1>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/mpeg/id3v2/frames>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/mpeg/id3v2>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/mpeg>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/ogg/flac>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/ogg/opus>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/ogg/vorbis>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/ogg>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/riff/aiff>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/riff/wav>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/riff>
        $<BUILD_INTERFACE:${taglib_SOURCE_DIR}/taglib/toolkit>
)

# Treat TagLib headers as system headers for consumers, not its own sources,
# so they are exempt from this project's warnings-as-errors flags.
set_target_properties(tag PROPERTIES SYSTEM ON)

# Only the library subdirectory is added, which leaves out the tests and the install rules of the top level project.
# The patch step turns the gates that ebur128_init writes into globals into constants,
# so analysis workers can create meters concurrently. See cmake/PatchLibebur128.cmake.
FetchContent_Declare(
    libebur128
    GIT_REPOSITORY https://github.com/jiixyj/libebur128.git
    # v1.2.6
    GIT_TAG 67b33abe1558160ed76ada1322329b0e9e058b02
    SOURCE_SUBDIR ebur128
    EXCLUDE_FROM_ALL
    PATCH_COMMAND ${CMAKE_COMMAND} -DEBUR128_SOURCE=<SOURCE_DIR>/ebur128/ebur128.c -P
                  ${CMAKE_CURRENT_SOURCE_DIR}/cmake/PatchLibebur128.cmake
)
FetchContent_MakeAvailable(libebur128)

target_include_directories(ebur128 PUBLIC ${libebur128_SOURCE_DIR}/ebur128)

# Suppress bogus SSE2/FTZ #warning from libebur128 on ARM64
if(NOT CMAKE_SYSTEM_PROCESSOR MATCHES "x86_64|AMD64|i[3-6]86")
    target_compile_options(ebur128 PRIVATE -Wno-\#warnings)
endif()

# SYSTEM marks the fmt include directories as system includes,
# so its headers are exempt from this project's warnings-as-errors flags.
FetchContent_Declare(
    fmt
    GIT_REPOSITORY https://github.com/fmtlib/fmt.git
    # 12.2.1
    GIT_TAG 208219daff58f2a7438f6931cc2ddc358acf33ef
    SYSTEM
)

# Configure fmt build options before populating,
# so they apply on the first configure and on subsequent re-configures.
set(FMT_DOC OFF CACHE BOOL "" FORCE)
set(FMT_INSTALL OFF CACHE BOOL "" FORCE)
set(FMT_TEST OFF CACHE BOOL "" FORCE)
set(FMT_FUZZ OFF CACHE BOOL "" FORCE)
set(FMT_MODULE OFF CACHE BOOL "" FORCE)

FetchContent_MakeAvailable(fmt)

juce_add_gui_app(
    AudioBatch
    BUNDLE_ID com.esgrove.audiobatch
    COMPANY_NAME "Esgrove"
    COMPANY_WEBSITE "https://github.com/esgrove"
    ICON_BIG ${ICON_FILE} ICON_COMPOSER_BUNDLE "${ICON_COMPOSER_BUNDLE}"
    PRODUCT_NAME "AudioBatch"
    VERSION ${APP_BUILD_VERSION}
    PLIST_TO_MERGE
        "<plist version=\"1.0\">
        <dict>
            <key>LSApplicationCategoryType</key>
            <string>public.app-category.developer-tools</string>
        </dict>
        </plist>"
)

juce_add_console_app(
    AudioBatchCli
    COMPANY_NAME "Esgrove"
    COMPANY_WEBSITE "https://github.com/esgrove"
    PRODUCT_NAME "audiobatch"
    VERSION ${APP_BUILD_VERSION}
)

juce_generate_juce_header(AudioBatch)
juce_generate_juce_header(AudioBatchCli)

# Sources shared by the GUI, the CLI and the tests.
# Paths stay relative to the source directory,
# which audiobatch_set_source_warnings relies on.
set(AUDIOBATCH_CORE_SOURCES
    "src/analysis/AnalysisCache.cpp"
    "src/analysis/AnalysisCache.h"
    "src/analysis/AnalysisCacheColumns.cpp"
    "src/analysis/AnalysisCacheColumns.h"
    "src/analysis/AnalysisCacheSchema.cpp"
    "src/analysis/AnalysisCacheSpectrogram.cpp"
    "src/analysis/AnalysisCacheSql.h"
    "src/analysis/AnalysisCacheWaveform.cpp"
    "src/analysis/AnalysisCoordinator.cpp"
    "src/analysis/AnalysisCoordinatorPreview.cpp"
    "src/analysis/AnalysisPreview.h"
    "src/analysis/AnalysisCoordinator.h"
    "src/analysis/AudioAnalysis.cpp"
    "src/analysis/AudioAnalysis.h"
    "src/analysis/AudioAnalysisFormatting.cpp"
    "src/analysis/AudioAnalysisFormatting.h"
    "src/analysis/AudioAnalysisTypes.h"
    "src/analysis/AudioMeasurement.cpp"
    "src/analysis/AudioMeasurement.h"
    "src/analysis/BitDepthDetection.cpp"
    "src/analysis/BitDepthDetection.h"
    "src/analysis/DecodeFailureTracker.h"
    "src/analysis/NativeWaveformData.cpp"
    "src/analysis/NativeWaveformBuilder.cpp"
    "src/analysis/NativeWaveformBuilder.h"
    "src/analysis/NativeWaveformData.h"
    "src/analysis/OverloadHistory.cpp"
    "src/analysis/OverloadHistory.h"
    "src/analysis/RealFft.cpp"
    "src/analysis/RealFft.h"
    "src/analysis/SpectrogramBuilder.cpp"
    "src/analysis/SpectrogramBuilder.h"
    "src/analysis/SpectrogramData.cpp"
    "src/analysis/SpectrogramData.h"
    "src/analysis/Sqlite.cpp"
    "src/analysis/Sqlite.h"
    "src/analysis/SqliteTransaction.cpp"
    "src/analysis/SqliteTransaction.h"
    "src/metadata/AudioMetadata.cpp"
    "src/metadata/AudioMetadata.h"
    "src/normalization/AudioNormalization.cpp"
    "src/normalization/AudioNormalization.h"
    "src/normalization/NormalizationFormatSupport.cpp"
    "src/normalization/NormalizeCoordinator.cpp"
    "src/normalization/NormalizeCoordinator.h"
    "src/plugins/OutOfProcessPluginScanner.cpp"
    "src/plugins/OutOfProcessPluginScanner.h"
    "src/plugins/PluginScanner.cpp"
    "src/plugins/PluginScanner.h"
    "src/plugins/PluginScanWorker.cpp"
    "src/plugins/PluginScanWorker.h"
    "src/serato/SeratoBytes.h"
    "src/serato/SeratoOverview.cpp"
    "src/serato/SeratoOverview.h"
    "src/serato/SeratoTagCache.cpp"
    "src/serato/SeratoTagCache.h"
    "src/serato/SeratoTagReader.cpp"
    "src/serato/SeratoTagReader.h"
    "src/serato/SeratoTagBlocks.cpp"
    "src/serato/SeratoTagFields.h"
    "src/serato/SeratoTags.cpp"
    "src/serato/SeratoTags.h"
    "src/serato/SeratoTagTypes.h"
    "src/utils/AppInfo.cpp"
    "src/utils/AppInfo.h"
    "src/utils/AudioFormatUtils.cpp"
    "src/utils/AudioFormatUtils.h"
    "src/utils/BackgroundRunner.cpp"
    "src/utils/BackgroundRunner.h"
    "src/utils/CallbackAccess.h"
    "src/utils/ConsolePrint.cpp"
    "src/utils/ConsolePrint.h"
    "src/utils/FileUtils.cpp"
    "src/utils/FileUtils.h"
    "src/utils/GuiUtils.cpp"
    "src/utils/GuiUtils.h"
    "src/utils/Log.cpp"
    "src/utils/Log.h"
    "src/utils/MessageThreadBatcher.cpp"
    "src/utils/MessageThreadBatcher.h"
    "src/utils/OptionalRef.h"
    "src/utils/StringFormat.h"
    "src/utils/ThreadUtils.cpp"
    "src/utils/ThreadUtils.h"
    "src/utils/version.h.in"
    "src/plugins/PluginLibrary.cpp"
    "src/plugins/PluginLibrary.h"
    "src/plugins/PluginChainPreparation.cpp"
    "src/plugins/PluginChainPreparation.h"
    "src/plugins/PluginChainPresets.cpp"
    "src/plugins/PluginChainPresets.h"
    "src/plugins/PluginProcessing.cpp"
    "src/plugins/PluginProcessing.h"
    "src/plugins/PluginProcessingCoordinator.cpp"
    "src/plugins/PluginProcessingCoordinator.h"
    "src/plugins/PluginRunChains.cpp"
    "src/plugins/PluginRunChains.h"
)

# CLI front end sources, also linked into the tests.
# cmake-format: off
set(AUDIOBATCH_CLI_SOURCES
    "src/cli/AudioAnalysisCli.cpp"
    "src/cli/AudioAnalysisCli.h"
    "src/cli/AudioAnalysisCliOutput.cpp"
    "src/cli/AudioAnalysisCliOutput.h"
    "src/cli/AudioAnalysisCliParse.cpp"
    "src/cli/CliOptions.h"
    "src/cli/PluginListCli.cpp"
    "src/cli/PluginListCli.h"
    "src/cli/PluginProcessCli.cpp"
    "src/cli/PluginProcessCli.h"
    "src/cli/ShellCompletion.cpp"
    "src/cli/ShellCompletion.h"
    "src/utils/ConsoleProgress.cpp"
    "src/utils/ConsoleProgress.h"
)
# cmake-format: on

set(AUDIOBATCH_GUI_SOURCES
    "src/gui/ArtworkLoader.cpp"
    "src/gui/ArtworkLoader.h"
    "src/gui/AudioBatchComponent.cpp"
    "src/gui/AudioBatchComponent.h"
    "src/gui/AudioBatchComponentActions.cpp"
    "src/gui/AudioBatchComponentConstants.h"
    "src/gui/AudioBatchComponentLayout.cpp"
    "src/gui/AudioBatchComponentOperations.cpp"
    "src/gui/AudioBatchComponentPreview.cpp"
    "src/gui/AudioBatchComponentRoots.cpp"
    "src/gui/AudioBatchComponentState.h"
    "src/gui/AudioFileTableModel.cpp"
    "src/gui/AudioFileTableModel.h"
    "src/gui/AudioPreviewPlayer.cpp"
    "src/gui/AudioPreviewPlayer.h"
    "src/gui/BackgroundWorkController.cpp"
    "src/gui/BackgroundWorkController.h"
    "src/gui/components/AudioInfoPanel.cpp"
    "src/gui/components/AudioInfoPanel.h"
    "src/gui/components/AudioSettingsComponent.cpp"
    "src/gui/components/AudioSettingsComponent.h"
    "src/gui/components/CustomLookAndFeel.cpp"
    "src/gui/components/CustomLookAndFeel.h"
    "src/gui/components/IntervalStepSlider.h"
    "src/gui/components/NormalizationTargetControl.cpp"
    "src/gui/components/NormalizationTargetControl.h"
    "src/gui/components/PluginChainEditor.cpp"
    "src/gui/components/PluginChainEditor.h"
    "src/gui/components/PluginChainSlotRow.cpp"
    "src/gui/components/PluginChainSlotRow.h"
    "src/gui/SecondarySortTableHeader.cpp"
    "src/gui/SecondarySortTableHeader.h"
    "src/gui/components/PreviewWorkspace.cpp"
    "src/gui/components/PreviewWorkspace.h"
    "src/gui/components/StatusBar.cpp"
    "src/gui/components/StatusBar.h"
    "src/gui/components/ThumbnailComponent.cpp"
    "src/gui/components/ThumbnailComponentSpectrogram.cpp"
    "src/gui/components/ThumbnailComponentOverloads.cpp"
    "src/gui/components/PreviewPlotGeometry.h"
    "src/gui/components/ThumbnailComponent.h"
    "src/gui/FileActivity.cpp"
    "src/gui/FileActivity.h"
    "src/gui/FileActivityTracker.cpp"
    "src/gui/FileActivityTracker.h"
    "src/gui/GuiLayout.h"
    "src/gui/LiveChain.cpp"
    "src/gui/LiveChain.h"
    "src/gui/LiveChainPreview.cpp"
    "src/gui/LiveChainPresets.cpp"
    "src/gui/LiveChainWindows.cpp"
    "src/gui/LiveSlot.cpp"
    "src/gui/LiveSlot.h"
    "src/gui/PreviewArtifactDecoder.cpp"
    "src/gui/PreviewArtifactDecoder.h"
    "src/gui/PreviewController.cpp"
    "src/gui/PreviewController.h"
    "src/gui/PreviewEnrichmentScheduler.cpp"
    "src/gui/PreviewEnrichmentScheduler.h"
    "src/gui/ResultsModel.cpp"
    "src/gui/ResultsModel.h"
    "src/gui/ResultsSorting.cpp"
    "src/gui/ResultsSorting.h"
    "src/plugins/PluginPreviewSource.cpp"
    "src/plugins/PluginPreviewSource.h"
    "src/serato/SeratoPreviewLoader.cpp"
    "src/serato/SeratoPreviewLoader.h"
    "src/serato/SeratoWaveformColouring.cpp"
    "src/serato/SeratoWaveformColouring.h"
)

target_sources(
    AudioBatch
    PRIVATE
        ${AUDIOBATCH_CORE_SOURCES}
        ${AUDIOBATCH_GUI_SOURCES}
        "src/gui/Main.cpp"
        "src/gui/MainWindow.cpp"
        "src/gui/MainWindow.h"
)

target_sources(AudioBatchCli PRIVATE ${AUDIOBATCH_CORE_SOURCES} ${AUDIOBATCH_CLI_SOURCES} "src/cli/CliMain.cpp")

# Project includes are written relative to src, for example "analysis/AudioAnalysis.h".
# The generated directory mirrors that layout for "utils/version.h".
target_include_directories(AudioBatch PRIVATE "${CMAKE_SOURCE_DIR}/src" "${AUDIOBATCH_GENERATED_DIR}")
target_include_directories(AudioBatchCli PRIVATE "${CMAKE_SOURCE_DIR}/src" "${AUDIOBATCH_GENERATED_DIR}")

target_compile_definitions(
    AudioBatch
    PRIVATE
        DONT_SET_USING_JUCE_NAMESPACE=1
        JUCE_ASIO=1
        JUCE_DIRECTSOUND=0
        # Debug builds would otherwise print the JUCE version on startup,
        # which pollutes the --version output.
        JUCE_DISABLE_JUCE_VERSION_PRINTING=1
        JUCE_USE_LAME_AUDIO_FORMAT=1
        JUCE_USE_MP3AUDIOFORMAT=1
        JUCE_PLUGINHOST_VST3=1
        JUCE_PLUGINHOST_AU=1
        JUCE_STRICT_REFCOUNTEDPOINTER=1
        JUCE_USE_CURL=0
        JUCE_USE_FLAC=1
        JUCE_USE_OGGVORBIS=1
        JUCE_USE_WINDOWS_MEDIA_FORMAT=0
        JUCE_WASAPI=0
        JUCE_WEB_BROWSER=0
        JUCE_WIN_PER_MONITOR_DPI_AWARE=1
)

# Compile definitions shared by the console executables, the CLI and the tests.
set(AUDIOBATCH_CONSOLE_DEFINITIONS
    DONT_SET_USING_JUCE_NAMESPACE=1
    JUCE_DISABLE_JUCE_VERSION_PRINTING=1
    JUCE_PLUGINHOST_AU=1
    JUCE_PLUGINHOST_VST3=1
    JUCE_USE_CURL=0
    JUCE_USE_FLAC=1
    JUCE_USE_LAME_AUDIO_FORMAT=1
    JUCE_USE_MP3AUDIOFORMAT=1
    JUCE_USE_OGGVORBIS=1
    JUCE_USE_WINDOWS_MEDIA_FORMAT=0
    JUCE_WEB_BROWSER=0
)

target_compile_definitions(AudioBatchCli PRIVATE ${AUDIOBATCH_CONSOLE_DEFINITIONS})

set_target_properties(
    AudioBatch
    PROPERTIES
        COMPILE_WARNING_AS_ERROR YES
        CXX_STANDARD 23
        MACOSX_BUNDLE YES
        XCODE_GENERATE_SCHEME ON
)

set_target_properties(
    AudioBatchCli
    PROPERTIES
        COMPILE_WARNING_AS_ERROR YES
        CXX_STANDARD 23
        OUTPUT_NAME "audiobatch"
)

if(WIN32)
    # IFileOperation requires newer shell declarations than JUCE's default _WIN32_IE value.
    set_property(
        SOURCE src/utils/FileUtils.cpp
        APPEND
        PROPERTY COMPILE_DEFINITIONS _WIN32_IE=0x0700
    )
endif()

if(NOT MSVC)
    # Suppress -Wswitch-enum in vendored JUCE audio formats source (has a default case but not all enum values).
    set_source_files_properties(
        "${CMAKE_SOURCE_DIR}/JUCE/modules/juce_audio_formats/juce_audio_formats.mm"
        PROPERTIES COMPILE_OPTIONS "-Wno-switch-enum"
    )

    # Suppress -Wdeprecated-declarations in vendored JUCE audio processors source
    # (uses std::wstring_convert, deprecated in C++17 and flagged by macOS 26+ SDK).
    set_source_files_properties(
        "${CMAKE_SOURCE_DIR}/JUCE/modules/juce_audio_processors/juce_audio_processors.mm"
        "${CMAKE_SOURCE_DIR}/JUCE/modules/juce_audio_processors_headless/juce_audio_processors_headless.mm"
        PROPERTIES COMPILE_OPTIONS "-Wno-deprecated-declarations"
    )
endif()

# Applies the stricter warning set to the project's own sources only.
# JUCE module sources are compiled into the targets and are not written to these rules,
# so the options are attached per source file instead of per target.
# Every option is a front-end check, so the result does not depend on the optimization level.
function(audiobatch_set_source_warnings)
    set(project_sources "")
    foreach(target IN LISTS ARGN)
        get_target_property(target_sources ${target} SOURCES)
        foreach(source IN LISTS target_sources)
            if(source MATCHES "^(src|tests)/.*\\.cpp$")
                list(APPEND project_sources "${CMAKE_SOURCE_DIR}/${source}")
            endif()
        endforeach()
    endforeach()
    list(REMOVE_DUPLICATES project_sources)

    if(CMAKE_CXX_COMPILER_ID STREQUAL "MSVC")
        set(options
            # Standards conformance mode.
            # https://learn.microsoft.com/en-us/cpp/build/reference/permissive-standards-conformance
            /permissive-
            # Source files and string literals are UTF-8, whatever code page the build machine uses.
            /utf-8
            # JUCE headers are written to JUCE's own rules, so they are treated as external headers
            # and their warnings are not reported, even when promoted to errors below.
            /external:I
            "${CMAKE_SOURCE_DIR}/JUCE/modules"
            /external:W0
            # Implicit conversions that lose data, change sign or sign-extend.
            /we4242
            /we4254
            /we4287
            /we4388
            /we4800
            /we4826
            # A virtual function that overrides nothing, and a polymorphic class without a virtual destructor.
            /we4263
            /we4265
            # Members initialized out of declaration order.
            /we5038
            # Unannotated switch fall-through.
            /we5262
            # Pointer truncation, and string literals cast to the wrong character type.
            /we4311
            /we4905
            /we4906
            # Expressions that are always false or have no effect, and misused comma operators.
            /we4296
            /we4545
            /we4546
            /we4547
            /we4549
            /we4555
            # A loop variable used outside its loop, and an illegal copy-initialization.
            /we4289
            /we4928
        )
    else()
        if(MSVC)
            set(system_include_flag -imsvc)
            # JUCE selects /W4 for clang-cl, so enable the Clang diagnostics explicitly for project sources.
            set(clang_frontend_warnings
                /clang:-Wall
                -Wpedantic
                -Wshadow-all
                -Wconversion
                -Wsign-conversion
                -Wfloat-equal
                -Wconditional-uninitialized
                -Wswitch-enum
                -Wzero-as-null-pointer-constant
                -Woverloaded-virtual
                -Wreorder
                -Winconsistent-missing-destructor-override
                # Windows COM interfaces require the __uuidof language extension.
                -Wno-language-extension-token
            )
        else()
            set(system_include_flag -isystem)
            set(clang_frontend_warnings "")
        endif()
        set(options
            ${clang_frontend_warnings}
            # JUCE headers are written to JUCE's own rules, so they are treated as system headers.
            # Clang keeps the system classification when the same directory is also a normal include directory.
            ${system_include_flag}
            "${CMAKE_SOURCE_DIR}/JUCE/modules"
            # The JUCE recommended warning flags include -Wall and -Wpedantic but not -Wextra.
            -Wextra
            # Implicit float to double widening, which is easy to introduce in single precision audio code.
            -Wdouble-promotion
            # Casts written the C way, and casts that drop qualifiers.
            -Wold-style-cast
            -Wcast-qual
            # Class hierarchies.
            -Wnon-virtual-dtor
            -Wsuggest-override
            # Unannotated switch fall-through.
            -Wimplicit-fallthrough
            -Wformat=2
            -Wnull-dereference
            # Dead code, stray semicolons and misused comma operators.
            -Wcomma
            -Wextra-semi-stmt
            -Wunreachable-code-aggressive
            -Wredundant-decls
            -Wmissing-declarations
            # A default label in a switch that already covers every enumerator hides future enumerators from -Wswitch.
            -Wcovered-switch-default
            # Namespace scope objects that run code during static initialization.
            -Wglobal-constructors
            # Unused code that is not caught by the default set.
            -Wunused-member-function
            -Wunused-template
            -Wunused-exception-parameter
        )
    endif()

    set_property(
        SOURCE ${project_sources}
        APPEND
        PROPERTY COMPILE_OPTIONS ${options}
    )
endfunction()

# Unit and integration tests for the shared core and the CLI front end, run through CTest.
if(BUILD_TESTING)
    include(CTest)
    FetchContent_Declare(
        googletest
        GIT_REPOSITORY https://github.com/google/googletest.git
        # v1.18.0
        GIT_TAG 063de7e9578f82b369302001269680b4b1553359
        SYSTEM
    )
    set(gtest_force_shared_crt ON CACHE BOOL "" FORCE)
    set(BUILD_GMOCK OFF CACHE BOOL "" FORCE)
    set(INSTALL_GTEST OFF CACHE BOOL "" FORCE)
    FetchContent_MakeAvailable(googletest)

    # Property checks of the shared formats and rules, run inside the juce::UnitTest suites.
    FetchContent_Declare(
        rapidcheck
        GIT_REPOSITORY https://github.com/emil-e/rapidcheck.git
        GIT_TAG 2c3c4365aca21ef4e612768fdc95b1ce8b39a651
        SYSTEM
    )
    set(RC_ENABLE_TESTS OFF CACHE BOOL "" FORCE)
    set(RC_ENABLE_EXAMPLES OFF CACHE BOOL "" FORCE)
    FetchContent_MakeAvailable(rapidcheck)
    if(MSVC)
        # RapidCheck compiles its random generator with /O2, which MSVC rejects together with Debug runtime checks.
        set_property(TARGET rapidcheck PROPERTY MSVC_RUNTIME_CHECKS "")
    endif()

    # The VST3 test plugin shared with the Rust tests, which sets AUDIOBATCH_TEST_PLUGIN_BUNDLE to its bundle path.
    add_subdirectory(../test-plugin test-plugin)

    juce_add_console_app(
        AudioBatchTests
        PRODUCT_NAME "AudioBatchTests"
        VERSION ${APP_BUILD_VERSION}
    )
    juce_generate_juce_header(AudioBatchTests)

    target_sources(
        AudioBatchTests
        PRIVATE
            ${AUDIOBATCH_CORE_SOURCES}
            ${AUDIOBATCH_CLI_SOURCES}
            "src/gui/ArtworkLoader.cpp"
            "src/gui/ArtworkLoader.h"
            "src/gui/AudioPreviewPlayer.cpp"
            "src/gui/AudioPreviewPlayer.h"
            "src/gui/AudioBatchComponentState.h"
            "src/gui/BackgroundWorkController.cpp"
            "src/gui/BackgroundWorkController.h"
            "src/gui/components/AudioInfoPanel.cpp"
            "src/gui/components/AudioInfoPanel.h"
            "src/gui/components/AudioSettingsComponent.cpp"
            "src/gui/components/AudioSettingsComponent.h"
            "src/gui/components/PluginChainEditor.cpp"
            "src/gui/components/PluginChainEditor.h"
            "src/gui/components/PluginChainSlotRow.cpp"
            "src/gui/components/PluginChainSlotRow.h"
            "src/gui/SecondarySortTableHeader.cpp"
            "src/gui/SecondarySortTableHeader.h"
            "src/gui/components/CustomLookAndFeel.cpp"
            "src/gui/components/CustomLookAndFeel.h"
            "src/gui/components/StatusBar.cpp"
            "src/gui/components/StatusBar.h"
            "src/gui/components/ThumbnailComponent.cpp"
            "src/gui/components/ThumbnailComponentSpectrogram.cpp"
            "src/gui/components/ThumbnailComponentOverloads.cpp"
            "src/gui/components/PreviewPlotGeometry.h"
            "src/gui/components/ThumbnailComponent.h"
            "src/gui/FileActivity.cpp"
            "src/gui/FileActivity.h"
            "src/gui/FileActivityTracker.cpp"
            "src/gui/FileActivityTracker.h"
            "src/gui/LiveChain.cpp"
            "src/gui/LiveChain.h"
            "src/gui/LiveChainPreview.cpp"
            "src/gui/LiveChainPresets.cpp"
            "src/gui/LiveChainWindows.cpp"
            "src/gui/LiveSlot.cpp"
            "src/gui/LiveSlot.h"
            "src/gui/PreviewArtifactDecoder.cpp"
            "src/gui/PreviewArtifactDecoder.h"
            "src/gui/PreviewController.cpp"
            "src/gui/PreviewController.h"
            "src/gui/PreviewEnrichmentScheduler.cpp"
            "src/gui/PreviewEnrichmentScheduler.h"
            "src/gui/ResultsModel.cpp"
            "src/gui/ResultsModel.h"
            "src/gui/ResultsSorting.cpp"
            "src/gui/ResultsSorting.h"
            "src/plugins/PluginPreviewSource.cpp"
            "src/plugins/PluginPreviewSource.h"
            "src/serato/SeratoPreviewLoader.cpp"
            "src/serato/SeratoPreviewLoader.h"
            "src/serato/SeratoWaveformColouring.cpp"
            "src/serato/SeratoWaveformColouring.h"
            "tests/AnalysisCoordinatorTests.cpp"
            "tests/AnalysisPreviewTests.cpp"
            "tests/AnalysisTests.cpp"
            "tests/MeasurementTests.cpp"
            "tests/ArtworkTests.cpp"
            "tests/BackgroundWorkTests.cpp"
            "tests/CacheTests.cpp"
            "tests/CliTests.cpp"
            "tests/FileActivityTests.cpp"
            "tests/FormatTests.cpp"
            "tests/GuiFontTests.cpp"
            "tests/MetadataTests.cpp"
            "tests/NormalizationTests.cpp"
            "tests/NormalizeCoordinatorTests.cpp"
            "tests/OverloadHistoryTests.cpp"
            "tests/PluginCoordinatorTests.cpp"
            "tests/CallbackBenchmark.cpp"
            "tests/CallbackBenchmark.h"
            "tests/PluginBenchmark.cpp"
            "tests/PluginBenchmark.h"
            "tests/PluginPresetTests.cpp"
            "tests/PluginScanTests.cpp"
            "tests/ProcessingTestPlugins.cpp"
            "tests/ProcessingTestPlugins.h"
            "tests/PreparationTestPlugin.cpp"
            "tests/PreparationTestPlugin.h"
            "tests/TestPlugin.cpp"
            "tests/TestPlugin.h"
            "tests/ProcessingTests.cpp"
            "tests/PreviewControllerTests.cpp"
            "tests/PreviewEnrichmentTests.cpp"
            "tests/PreviewPlaybackTests.cpp"
            "tests/PreviewPlayerTests.cpp"
            "tests/PlaybackStatusTests.cpp"
            "tests/PreviewSeekTests.cpp"
            "tests/PropertyTests.cpp"
            "tests/ResultsModelTests.cpp"
            "tests/SeratoOverviewTests.cpp"
            "tests/SeratoPreviewLoaderTests.cpp"
            "tests/SeratoPreviewTests.cpp"
            "tests/SeratoTagReaderTests.cpp"
            "tests/RealMetadataTests.cpp"
            "tests/SeratoTagCacheTests.cpp"
            "tests/SeratoTagsTests.cpp"
            "tests/SortingTests.cpp"
            "tests/SpectrogramTests.cpp"
            "tests/SpectrogramFixtureTests.cpp"
            "tests/SpectrogramBenchmark.cpp"
            "tests/SpectrogramBenchmark.h"
            "tests/TestHelpers.cpp"
            "tests/TestHelpers.h"
            "tests/TestMain.cpp"
            "tests/TestSuites.h"
            "tests/UtilsTests.cpp"
    )

    target_include_directories(AudioBatchTests PRIVATE "${CMAKE_SOURCE_DIR}/src" "${AUDIOBATCH_GENERATED_DIR}")
    target_link_libraries(AudioBatchTests PRIVATE Assets)
    target_compile_definitions(
        AudioBatchTests
        PRIVATE
            ${AUDIOBATCH_CONSOLE_DEFINITIONS} AUDIOBATCH_TESTING=1
            AUDIOBATCH_TEST_FIXTURES_DIR="${AUDIOBATCH_FIXTURES_DIR}"
            AUDIOBATCH_TEST_VST3_PATH="${AUDIOBATCH_TEST_PLUGIN_BUNDLE}"
    )
    if(WIN32)
        # windows.h defines min and max macros that break std::min and std::max in the tests.
        target_compile_definitions(AudioBatchTests PRIVATE NOMINMAX)
    endif()
    add_dependencies(AudioBatchTests AudioBatchTestPlugin_VST3)
    set_target_properties(AudioBatchTests PROPERTIES COMPILE_WARNING_AS_ERROR YES CXX_STANDARD 23)

    if(APPLE)
        target_link_libraries(
            AudioBatchTests PRIVATE "$<LINK_LIBRARY:FRAMEWORK,AudioUnit>" "$<LINK_LIBRARY:FRAMEWORK,CoreAudioKit>"
        )
    endif()

    # cmake-format: off
    target_link_libraries(
        AudioBatchTests
        PRIVATE
            GTest::gtest
            rapidcheck
            ${AUDIOBATCH_SQLITE_TARGET}
            ebur128
            fmt::fmt
            tag
            juce::juce_audio_basics
            juce::juce_audio_formats
            juce::juce_audio_processors
            juce::juce_dsp
            juce::juce_audio_utils
            juce::juce_core
            juce::juce_data_structures
            juce::juce_events
        PUBLIC
            juce::juce_recommended_config_flags
            juce::juce_recommended_warning_flags
    )
    # cmake-format: on

    # Added before the discovery step below, so the runtime is in place when discovery runs the executable.
    if(AUDIOBATCH_ASAN_RUNTIME)
        add_custom_command(
            TARGET AudioBatchTests
            POST_BUILD
            COMMAND ${CMAKE_COMMAND} -E copy_if_different ${AUDIOBATCH_ASAN_RUNTIME} $<TARGET_FILE_DIR:AudioBatchTests>
            VERBATIM
        )
    endif()

    include(GoogleTest)
    # Discovery runs the freshly linked executable as a post-build step.
    # The first launch of a new binary can take longer than the default five seconds,
    # for example while macOS scans it or a sanitizer runtime starts up.
    # Each suite takes a few seconds in a debug build, so the timeout of each test only ends a suite that hangs,
    # with room for the slower sanitizer builds.
    gtest_discover_tests(
        AudioBatchTests DISCOVERY_TIMEOUT 60
        PROPERTIES RUN_SERIAL TRUE
        TIMEOUT 300 LABELS unit
    )
    juce_add_console_app(
        AudioBatchIntegrationTests
        PRODUCT_NAME "AudioBatchIntegrationTests"
        VERSION ${APP_BUILD_VERSION}
    )
    juce_generate_juce_header(AudioBatchIntegrationTests)
    target_sources(
        AudioBatchIntegrationTests
        PRIVATE
            ${AUDIOBATCH_CORE_SOURCES}
            ${AUDIOBATCH_GUI_SOURCES}
            "src/gui/MainWindow.cpp"
            "tests/GuiDriver.cpp"
            "tests/IntegrationMain.cpp"
    )
    target_include_directories(
        AudioBatchIntegrationTests PRIVATE "${CMAKE_SOURCE_DIR}/src" "${AUDIOBATCH_GENERATED_DIR}"
    )
    target_compile_definitions(
        AudioBatchIntegrationTests
        PRIVATE ${AUDIOBATCH_CONSOLE_DEFINITIONS} AUDIOBATCH_TESTING=1 JUCE_MODAL_LOOPS_PERMITTED=1
                AUDIOBATCH_TEST_FIXTURES_DIR="${AUDIOBATCH_FIXTURES_DIR}"
    )
    set_target_properties(AudioBatchIntegrationTests PROPERTIES COMPILE_WARNING_AS_ERROR YES CXX_STANDARD 23)
    target_link_libraries(
        AudioBatchIntegrationTests
        PRIVATE
            Assets
            GTest::gtest
            ${AUDIOBATCH_SQLITE_TARGET}
            ebur128
            fmt::fmt
            tag
            juce::juce_audio_utils
            juce::juce_audio_processors
            juce::juce_dsp
            juce::juce_recommended_config_flags
            juce::juce_recommended_warning_flags
    )
    if(APPLE)
        target_link_libraries(
            AudioBatchIntegrationTests PRIVATE "$<LINK_LIBRARY:FRAMEWORK,AudioUnit>"
                                               "$<LINK_LIBRARY:FRAMEWORK,CoreAudioKit>"
        )
    endif()
    if(AUDIOBATCH_ASAN_RUNTIME)
        add_custom_command(
            TARGET AudioBatchIntegrationTests
            POST_BUILD
            COMMAND ${CMAKE_COMMAND} -E copy_if_different ${AUDIOBATCH_ASAN_RUNTIME}
                    $<TARGET_FILE_DIR:AudioBatchIntegrationTests>
            VERBATIM
        )
    endif()
    # The driven GUI cases share the desktop pointer, keyboard focus, and frontmost window, so they run one at a time.
    gtest_discover_tests(
        AudioBatchIntegrationTests DISCOVERY_TIMEOUT 60
        PROPERTIES LABELS integration RUN_SERIAL TRUE
        TIMEOUT 60
    )

    find_program(AUDIOBATCH_UV_EXECUTABLE uv REQUIRED)
    add_test(
        NAME AudioBatchCliIntegration
        COMMAND
            "${AUDIOBATCH_UV_EXECUTABLE}" run --script "${CMAKE_SOURCE_DIR}/../tests/cli_integration.py" --cli
            $<TARGET_FILE:AudioBatchCli> --test-plugin "${AUDIOBATCH_TEST_PLUGIN_BUNDLE}" --artifacts
            "${CMAKE_BINARY_DIR}/integration-artifacts/cli"
    )
    set_tests_properties(AudioBatchCliIntegration PROPERTIES LABELS integration TIMEOUT 240)
    audiobatch_set_source_warnings(AudioBatchTests AudioBatchIntegrationTests)

    if(AUDIOBATCH_SANITIZE STREQUAL "realtime")
        # Reuse the production preview dependencies, not the unit runner or its unrelated suites.
        get_target_property(realtime_sources AudioBatchTests SOURCES)
        list(FILTER realtime_sources INCLUDE REGEX "^src/")
        list(FILTER realtime_sources EXCLUDE REGEX "^src/cli/")
        juce_add_console_app(AudioBatchRealtimeTests PRODUCT_NAME "AudioBatchRealtimeTests")
        juce_generate_juce_header(AudioBatchRealtimeTests)
        target_sources(
            AudioBatchRealtimeTests PRIVATE ${realtime_sources} "tests/TestHelpers.cpp" "tests/TestPlugin.cpp"
                                            "tests/RealtimeTests.cpp"
        )
        target_include_directories(
            AudioBatchRealtimeTests PRIVATE "${CMAKE_SOURCE_DIR}/src" "${AUDIOBATCH_GENERATED_DIR}"
        )
        target_compile_definitions(
            AudioBatchRealtimeTests
            PRIVATE
                ${AUDIOBATCH_CONSOLE_DEFINITIONS} AUDIOBATCH_TESTING=1
                AUDIOBATCH_TEST_FIXTURES_DIR="${AUDIOBATCH_FIXTURES_DIR}"
                AUDIOBATCH_TEST_VST3_PATH="${AUDIOBATCH_TEST_PLUGIN_BUNDLE}"
        )
        target_link_libraries(
            AudioBatchRealtimeTests
            PRIVATE
                Assets
                ${AUDIOBATCH_SQLITE_TARGET}
                ebur128
                fmt::fmt
                tag
                juce::juce_audio_utils
                juce::juce_audio_processors
                juce::juce_dsp
                juce::juce_recommended_config_flags
                juce::juce_recommended_warning_flags
                "$<LINK_LIBRARY:FRAMEWORK,AudioUnit>"
                "$<LINK_LIBRARY:FRAMEWORK,CoreAudioKit>"
        )
        add_dependencies(AudioBatchRealtimeTests AudioBatchTestPlugin_VST3)
        set_target_properties(AudioBatchRealtimeTests PROPERTIES COMPILE_WARNING_AS_ERROR YES CXX_STANDARD 23)
        audiobatch_set_source_warnings(AudioBatchRealtimeTests)

        # The shared driver isolates each process and verifies the finding and its callback stack.
        function(audiobatch_add_realtime_case name)
            set(realtime_labels realtime)
            if(name MATCHES "^control-")
                list(APPEND realtime_labels realtime-control)
            elseif("--expect" IN_LIST ARGN)
                list(APPEND realtime_labels realtime-known-regression)
            else()
                list(APPEND realtime_labels realtime-clean)
            endif()
            if("--diagnostic" IN_LIST ARGN)
                list(APPEND realtime_labels realtime-diagnostic)
            endif()
            set(completion_proof "")
            if(NOT "--expect" IN_LIST ARGN)
                set(completion_proof --require-output "^Realtime scenario ${name} completed$")
            endif()
            set(runtime_proof "")
            if(name MATCHES "wet|^renderer-native$")
                set(runtime_proof --require-output "Realtime runtime count: 1 after plugin preparation")
            endif()
            add_test(
                NAME AudioBatchRealtime.${name}
                COMMAND
                    "${AUDIOBATCH_UV_EXECUTABLE}" run --script "${CMAKE_SOURCE_DIR}/../tests/realtime_sanitizer.py"
                    --executable $<TARGET_FILE:AudioBatchRealtimeTests> --case "${name}" --artifacts
                    "${CMAKE_BINARY_DIR}/realtime-artifacts/${name}" --timeout 30 --require-output
                    "Realtime runtime count: 1 at startup" ${runtime_proof} ${completion_proof} ${ARGN}
            )
            set_tests_properties(
                AudioBatchRealtime.${name}
                PROPERTIES
                    LABELS
                    "${realtime_labels}"
                    TIMEOUT
                    45
                    RUN_SERIAL
                    TRUE
            )
        endfunction()
        foreach(
            scenario
            renderer-dry
            renderer-wet
            renderer-latency-tail
            renderer-mono-gain
            renderer-gain-ramp
            renderer-failure
            renderer-eof
            renderer-stop
            player-contention
            player-idle
            player-idle-ready
            player-memory
        )
            audiobatch_add_realtime_case(${scenario})
        endforeach()
        audiobatch_add_realtime_case(control-clean)
        audiobatch_add_realtime_case(
            control-allocation
            --control
            --expect
            malloc
            --stack
            realtimeAllocation
        )
        audiobatch_add_realtime_case(
            control-free
            --control
            --expect
            free
            --stack
            realtimeFree
        )
        audiobatch_add_realtime_case(
            control-mutex
            --control
            --expect
            pthread_mutex_lock
            --stack
            realtimeMutex
        )
        audiobatch_add_realtime_case(
            device-dry
            --expect
            pthread_mutex_lock
            --stack
            audioDeviceIOCallbackInt
        )
        audiobatch_add_realtime_case(
            device-wet
            --expect
            pthread_mutex_lock
            --stack
            audioDeviceIOCallbackInt
        )
        audiobatch_add_realtime_case(
            player-dry
            --expect
            pthread_mutex_lock
            --stack
            ResamplingAudioSource
        )
        audiobatch_add_realtime_case(
            player-wet
            --expect
            pthread_mutex_lock
            --stack
            ResamplingAudioSource
        )
        # Each continuing report must map its unsafe call to a known owner, not just a player ancestor.
        # Only dependency-owned buffering/resampling and VST3 locks are accepted by continuing diagnostics.
        set(realtime_input_owners
            "ResamplingAudioSource::getNextAudioBlock|BufferingAudioSource::(getValidBufferRange|getNextAudioBlock)"
        )
        foreach(mode dry wet)
            set(realtime_owners "${realtime_input_owners}")
            if(mode STREQUAL "wet")
                string(APPEND realtime_owners "|MidiEventList::(clear|getEventCount)|JuceVST3Component::processAudio")
            endif()
            set(realtime_owner_stack "(?s:unsafe function .pthread_mutex_(lock|unlock). .*juce::(${realtime_owners}))")
            audiobatch_add_realtime_case(
                player-${mode}-diagnostic
                --argument=--case
                --argument=player-${mode}
                --diagnostic
                --expect
                pthread_mutex_lock
                --expect
                pthread_mutex_unlock
                --stack
                "${realtime_owner_stack}"
                --stack
                AudioPreviewPlayer
                --require-output
                "^Realtime scenario player-${mode} completed$"
                --require-output
                BufferingAudioSource
            )
        endforeach()
        audiobatch_add_realtime_case(
            renderer-native
            --expect
            pthread_mutex_lock
            --stack
            VST3PluginInstance
        )
    endif()
endif()

# libFuzzer harnesses for the parsers that read untrusted input, built by the macos-fuzz preset.
# They need a Clang that ships libFuzzer, such as Homebrew LLVM, because Apple Clang does not.
# CTest runs each harness once over its committed corpus, and fuzzing is started by running a harness directly.
option(AUDIOBATCH_FUZZ "Build the libFuzzer harnesses" OFF)

if(AUDIOBATCH_FUZZ)
    enable_testing()
    set(AUDIOBATCH_FUZZERS SeratoTagFuzzer CliArgumentsFuzzer)

    foreach(fuzzer IN LISTS AUDIOBATCH_FUZZERS)
        juce_add_console_app(${fuzzer} PRODUCT_NAME ${fuzzer})
        juce_generate_juce_header(${fuzzer})
        target_sources(
            ${fuzzer} PRIVATE ${AUDIOBATCH_CORE_SOURCES} ${AUDIOBATCH_CLI_SOURCES} "tests/fuzz/${fuzzer}.cpp"
        )
        target_include_directories(${fuzzer} PRIVATE "${CMAKE_SOURCE_DIR}/src" "${AUDIOBATCH_GENERATED_DIR}")
        target_compile_definitions(${fuzzer} PRIVATE ${AUDIOBATCH_CONSOLE_DEFINITIONS})
        target_compile_options(${fuzzer} PRIVATE -fsanitize=fuzzer)
        target_link_options(${fuzzer} PRIVATE -fsanitize=fuzzer)
        set_target_properties(${fuzzer} PROPERTIES COMPILE_WARNING_AS_ERROR YES CXX_STANDARD 23)

        if(APPLE)
            target_link_libraries(
                ${fuzzer} PRIVATE "$<LINK_LIBRARY:FRAMEWORK,AudioUnit>" "$<LINK_LIBRARY:FRAMEWORK,CoreAudioKit>"
            )
        endif()

        # cmake-format: off
        target_link_libraries(
            ${fuzzer}
            PRIVATE
                ${AUDIOBATCH_SQLITE_TARGET}
                ebur128
                fmt::fmt
                tag
                juce::juce_audio_basics
                juce::juce_audio_formats
                juce::juce_audio_processors
                juce::juce_dsp
                juce::juce_core
                juce::juce_data_structures
                juce::juce_events
            PUBLIC
                juce::juce_recommended_config_flags
                juce::juce_recommended_warning_flags
        )
        # cmake-format: on

        add_test(NAME ${fuzzer}Corpus COMMAND ${fuzzer} -runs=0 "${CMAKE_SOURCE_DIR}/tests/fuzz/corpus/${fuzzer}")
    endforeach()

    audiobatch_set_source_warnings(${AUDIOBATCH_FUZZERS})
endif()

audiobatch_set_source_warnings(AudioBatch AudioBatchCli)

# Mirror the src subdirectories as folders in the Visual Studio and Xcode projects.
foreach(target IN ITEMS AudioBatch AudioBatchCli AudioBatchTests AudioBatchIntegrationTests)
    if(TARGET ${target})
        get_target_property(target_sources ${target} SOURCES)
        list(FILTER target_sources INCLUDE REGEX "^src/")
        source_group(TREE "${CMAKE_SOURCE_DIR}" FILES ${target_sources})
    endif()
endforeach()

juce_add_binary_data(
    Assets
    NAMESPACE BinaryData
    SOURCES "${AUDIOBATCH_ASSETS_DIR}/RobotoMono-Regular.ttf" "${AUDIOBATCH_ASSETS_DIR}/Roboto-Regular.ttf"
)

# The Audio Unit hosting code needs these frameworks for the plugin listing.
# The GUI gets CoreAudioKit through juce_audio_utils instead.
if(APPLE)
    target_link_libraries(
        AudioBatchCli PRIVATE "$<LINK_LIBRARY:FRAMEWORK,AudioUnit>" "$<LINK_LIBRARY:FRAMEWORK,CoreAudioKit>"
    )
endif()

# Keep one library per line, which cmake-format would otherwise join.
# cmake-format: off
target_link_libraries(
    AudioBatch
    PRIVATE
        Assets
        ${AUDIOBATCH_SQLITE_TARGET}
        ebur128
        fmt::fmt
        tag
        juce::juce_audio_basics
        juce::juce_audio_devices
        juce::juce_audio_formats
        juce::juce_audio_processors
        juce::juce_audio_utils
        juce::juce_core
        juce::juce_data_structures
        juce::juce_dsp
        juce::juce_events
        juce::juce_graphics
        juce::juce_gui_basics
        juce::juce_gui_extra
    PUBLIC
        juce::juce_recommended_config_flags
        juce::juce_recommended_warning_flags
)
# cmake-format: on

# cmake-format: off
target_link_libraries(
    AudioBatchCli
    PRIVATE
        ${AUDIOBATCH_SQLITE_TARGET}
        ebur128
        fmt::fmt
        tag
        juce::juce_audio_basics
        juce::juce_audio_formats
        juce::juce_audio_processors
        juce::juce_dsp
        juce::juce_core
        juce::juce_data_structures
        juce::juce_events
    PUBLIC
        juce::juce_recommended_config_flags
        juce::juce_recommended_warning_flags
)
# cmake-format: on

# Signing must be registered last, after JUCE's bundle resources and Icon Composer post-build steps.
include(cmake/MacSigning.cmake)
audiobatch_sign_mac_app(AudioBatch)
