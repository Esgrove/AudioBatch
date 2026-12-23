# AudioBatch Test MS
# A minimal JUCE VST3 effect hosted by the C++ and the Rust test suites.
# Builds on its own with the JUCE submodule of the C++ project, or as a subdirectory of the C++ project.

cmake_minimum_required(VERSION 4.2)

project(
    "AudioBatchTestPlugin"
    VERSION 2.1.3
    DESCRIPTION "Mid/side and gain test plugin for the AudioBatch tests"
    LANGUAGES CXX C
)

if(NOT COMMAND juce_add_plugin)
    set(CMAKE_CXX_STANDARD 23)
    set(CMAKE_CXX_STANDARD_REQUIRED ON)
    set(CMAKE_CXX_EXTENSIONS OFF)
    set(CMAKE_CXX_SCAN_FOR_MODULES OFF)
    if(APPLE)
        set(CMAKE_OSX_DEPLOYMENT_TARGET "15.0" CACHE STRING "Minimum macOS version")
    endif()
    include("${CMAKE_CURRENT_SOURCE_DIR}/../cpp/cmake/CompilerCache.cmake")
    add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cpp/JUCE" JUCE)
endif()

# The plugin is never copied to a system plugin folder, so it only shows up where a test points to it.
# Legacy parameter ids make the VST3 parameter ids the parameter indices, which the tests rely on.
juce_add_plugin(
    AudioBatchTestPlugin
    COMPANY_NAME
    "AudioBatch Tests"
    BUNDLE_ID
    com.esgrove.audiobatch.testplugin
    PLUGIN_MANUFACTURER_CODE
    Abts
    PLUGIN_CODE
    Abms
    FORMATS
    VST3
    PRODUCT_NAME
    "AudioBatch Test MS"
    VERSION
    ${PROJECT_VERSION}
    IS_SYNTH
    FALSE
    NEEDS_MIDI_INPUT
    FALSE
    NEEDS_MIDI_OUTPUT
    FALSE
    IS_MIDI_EFFECT
    FALSE
    EDITOR_WANTS_KEYBOARD_FOCUS
    FALSE
    COPY_PLUGIN_AFTER_BUILD
    FALSE
    VST3_CATEGORIES
    Fx
    NEEDS_WEB_BROWSER
    FALSE
    NEEDS_CURL
    FALSE
)

target_sources(
    AudioBatchTestPlugin PRIVATE "${CMAKE_CURRENT_SOURCE_DIR}/src/MidSideTestProcessor.cpp"
                                 "${CMAKE_CURRENT_SOURCE_DIR}/src/MidSideTestProcessor.h"
)

target_compile_definitions(
    AudioBatchTestPlugin
    PUBLIC
        JUCE_DISABLE_JUCE_VERSION_PRINTING=1
        JUCE_FORCE_USE_LEGACY_PARAM_IDS=1
        JUCE_USE_CURL=0
        JUCE_VST3_CAN_REPLACE_VST2=0
        JUCE_WEB_BROWSER=0
)

# The expected outputs in the fixtures are computed with separate float multiplies and adds,
# so the compiler must not fuse them into fused multiply-adds.
if(NOT MSVC)
    target_compile_options(AudioBatchTestPlugin PRIVATE -ffp-contract=off)
endif()

# The plugin's own source gets strict warnings as errors, like the application sources.
# JUCE headers are written to JUCE's own rules, so they are treated as system or external headers.
# The JUCE module sources keep JUCE's recommended warnings, promoted to errors in application sanitizer builds.
set(AUDIOBATCH_TEST_PLUGIN_JUCE_MODULES "${CMAKE_CURRENT_SOURCE_DIR}/../cpp/JUCE/modules")
if(MSVC)
    set(AUDIOBATCH_TEST_PLUGIN_WARNINGS
        /W4
        /WX
        /permissive-
        /utf-8
        /external:I
        "${AUDIOBATCH_TEST_PLUGIN_JUCE_MODULES}"
        /external:W0
    )
else()
    set(AUDIOBATCH_TEST_PLUGIN_WARNINGS
        -isystem
        "${AUDIOBATCH_TEST_PLUGIN_JUCE_MODULES}"
        -Wall
        -Wextra
        -Wpedantic
        -Wshadow
        -Wconversion
        -Wsign-conversion
        -Wdouble-promotion
        -Wold-style-cast
        -Wnon-virtual-dtor
        -Wimplicit-fallthrough
        -Werror
    )
endif()
set_source_files_properties(
    "${CMAKE_CURRENT_SOURCE_DIR}/src/MidSideTestProcessor.cpp" TARGET_DIRECTORY AudioBatchTestPlugin
    PROPERTIES COMPILE_OPTIONS "${AUDIOBATCH_TEST_PLUGIN_WARNINGS}"
)

target_link_libraries(
    AudioBatchTestPlugin
    PRIVATE juce::juce_audio_processors
    PUBLIC juce::juce_recommended_config_flags juce::juce_recommended_warning_flags
)

# The AudioBatchTestPlugin_pluginval target validates the VST3, when configured with -DAUDIOBATCH_PLUGINVAL=ON.
# Only in the standalone build: as a subdirectory of the C++ project it would inherit that project's global flags.
if(PROJECT_IS_TOP_LEVEL)
    include("${CMAKE_CURRENT_SOURCE_DIR}/../cpp/cmake/Pluginval.cmake")
    audiobatch_add_pluginval(AudioBatchTestPlugin)
endif()

# Include the test plugin's JUCE modules and format wrapper in the sanitizer warning gate.
if(AUDIOBATCH_SANITIZE)
    get_property(
        test_plugin_targets
        DIRECTORY
        PROPERTY BUILDSYSTEM_TARGETS
    )
    foreach(target IN LISTS test_plugin_targets)
        set_property(TARGET ${target} PROPERTY COMPILE_WARNING_AS_ERROR YES)
    endforeach()
endif()

# Path of the built VST3 bundle, for the C++ tests that load it.
# JUCE stores the path as a generator expression itself, so it is evaluated once more for the plugin target.
set(AUDIOBATCH_TEST_PLUGIN_BUNDLE
    "$<TARGET_GENEX_EVAL:AudioBatchTestPlugin_VST3,$<TARGET_PROPERTY:AudioBatchTestPlugin_VST3,JUCE_PLUGIN_ARTEFACT_FILE>>"
)
if(NOT PROJECT_IS_TOP_LEVEL)
    set(AUDIOBATCH_TEST_PLUGIN_BUNDLE "${AUDIOBATCH_TEST_PLUGIN_BUNDLE}" PARENT_SCOPE)
endif()
