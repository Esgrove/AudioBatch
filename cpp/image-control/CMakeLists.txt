# ImageControl and MS Control
# ImageControl is a multiband mid/side stereo imaging effect, as a VST3 and, on macOS, an Audio Unit,
# with a spatial spectrogram editor. IMAGE_CONTROL_AUV3 also builds an AUv3 on macOS.
# MS Control, in ms-control/MSControl.cmake, is its zero-latency Mid/Side companion for single tracks.
# Both compile the shared code in shared/ and build with the JUCE submodule of the AudioBatch C++ project.

cmake_minimum_required(VERSION 4.2)

if(CMAKE_HOST_APPLE AND NOT CMAKE_OSX_DEPLOYMENT_TARGET)
    set(CMAKE_OSX_DEPLOYMENT_TARGET "15.0" CACHE STRING "Minimum macOS version")
endif()

project(
    "ImageControl"
    VERSION 1.1.0
    DESCRIPTION "Multiband stereo imaging plugin with mid/side, width, and pan controls"
    LANGUAGES CXX C
)

set(CMAKE_CXX_STANDARD 23)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)
set(CMAKE_CXX_SCAN_FOR_MODULES OFF)
set(CMAKE_EXPORT_COMPILE_COMMANDS ON)

# ImageControl keeps its sources, tests, benchmarks, and Rust experiment in its own directory.
set(IMAGE_CONTROL_DIR "${CMAKE_CURRENT_SOURCE_DIR}/image-control")
# Code that both plugins compile, included as shared/<path> from this directory.
set(PLUGIN_SHARED_DIR "${CMAKE_CURRENT_SOURCE_DIR}/shared")

option(IMAGE_CONTROL_BUILD_TESTS "Build the ImageControl unit tests and benchmark" ${PROJECT_IS_TOP_LEVEL})
option(IMAGE_CONTROL_HARDENING "Enable standard library hardening, as the AudioBatch build does" ON)
option(
    IMAGE_CONTROL_AUV3 "Also build the AUv3 app extension in its Standalone container app (macOS, Xcode generator)" OFF
)

# The same compilation cache setup as AudioBatch, which must be set before any targets are added.
include("${CMAKE_CURRENT_SOURCE_DIR}/../cpp/cmake/CompilerCache.cmake")

# Plugin-only sanitizer and coverage flags must be set before JUCE or any other targets are added.
include("${CMAKE_CURRENT_SOURCE_DIR}/cmake/Verification.cmake")

# The same CPU targets and optimizations as AudioBatch:
# Release link-time optimization, fused multiply-adds, the local CPU in local Release builds but never in CI,
# and an AVX2 baseline on Windows. macOS builds for the host architecture, which is arm64 with NEON on Apple Silicon.
include("${CMAKE_CURRENT_SOURCE_DIR}/../cpp/cmake/Optimizations.cmake")

# Visible-editor benchmark telemetry records the plugin's effective build, not the host executable's profile.
add_compile_definitions(
    "IMAGE_CONTROL_BUILD_RELEASE=$<IF:$<CONFIG:Release>,1,0>"
    "IMAGE_CONTROL_BUILD_NATIVE_CPU=$<IF:$<AND:$<CONFIG:Release>,$<BOOL:${use_native}>>,1,0>"
)

# The settings panel footer shows the version, the configure date, and the short commit hash.
# Missing git information shows as "unknown" instead of failing the build.
execute_process(
    COMMAND git rev-parse --short HEAD
    WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}"
    OUTPUT_VARIABLE IMAGE_CONTROL_GIT_COMMIT
    OUTPUT_STRIP_TRAILING_WHITESPACE ERROR_QUIET
)
if(NOT IMAGE_CONTROL_GIT_COMMIT)
    set(IMAGE_CONTROL_GIT_COMMIT "unknown")
endif()
string(TIMESTAMP IMAGE_CONTROL_BUILD_DATE "%Y-%m-%d" UTC)

# The commit is only read when CMake configures, so reconfigure when HEAD moves or the current branch gets a commit.
# The paths come from git, so they also resolve in a worktree, where .git is a file.
execute_process(
    COMMAND git symbolic-ref -q HEAD
    WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}"
    OUTPUT_VARIABLE IMAGE_CONTROL_GIT_HEAD_REF
    OUTPUT_STRIP_TRAILING_WHITESPACE ERROR_QUIET
)
foreach(git_path HEAD packed-refs ${IMAGE_CONTROL_GIT_HEAD_REF})
    execute_process(
        COMMAND git rev-parse --path-format=absolute --git-path ${git_path}
        WORKING_DIRECTORY "${CMAKE_CURRENT_SOURCE_DIR}"
        OUTPUT_VARIABLE git_file
        OUTPUT_STRIP_TRAILING_WHITESPACE ERROR_QUIET
    )
    if(git_file
       AND EXISTS "${git_file}"
       AND NOT IS_DIRECTORY "${git_file}"
    )
        set_property(
            DIRECTORY
            APPEND
            PROPERTY CMAKE_CONFIGURE_DEPENDS "${git_file}"
        )
    endif()
endforeach()

# A generated header instead of compile definitions, so a new commit or date only rebuilds the files that include it.
set(IMAGE_CONTROL_GENERATED_DIR "${CMAKE_CURRENT_BINARY_DIR}/generated")
configure_file("${IMAGE_CONTROL_DIR}/src/BuildInfo.h.in" "${IMAGE_CONTROL_GENERATED_DIR}/BuildInfo.h" @ONLY)

add_subdirectory("${CMAKE_CURRENT_SOURCE_DIR}/../cpp/JUCE" JUCE)

# VST3 everywhere, and an Audio Unit on macOS from the same code.
set(IMAGE_CONTROL_DEFAULT_FORMATS VST3)
if(APPLE)
    list(APPEND IMAGE_CONTROL_DEFAULT_FORMATS AU)
endif()
set(IMAGE_CONTROL_FORMATS "${IMAGE_CONTROL_DEFAULT_FORMATS}" CACHE STRING "Plugin formats to build (VST3;AU)")

# The plugin settings that every plugin target of ImageControl and MS Control shares.
# Each plugin passes its own VERSION, since the plugins release on their own versions.
set(PLUGIN_COMMON_OPTIONS
    COMPANY_NAME
    "Esgrove"
    PLUGIN_MANUFACTURER_CODE
    Esgr
    AU_MAIN_TYPE
    kAudioUnitType_Effect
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
    Spatial
    NEEDS_WEB_BROWSER
    FALSE
    NEEDS_CURL
    FALSE
)

# install.sh copies the bundles to the user's plugin folders, so the build itself never does.
juce_add_plugin(
    ImageControl
    ${PLUGIN_COMMON_OPTIONS}
    VERSION
    ${PROJECT_VERSION}
    BUNDLE_ID
    com.esgrove.imagecontrol
    PLUGIN_CODE
    Egic
    FORMATS
    ${IMAGE_CONTROL_FORMATS}
    PRODUCT_NAME
    "ImageControl"
)

# The AUv3 is an app extension inside a Standalone container app, built from the same sources.
# JUCE builds AUv3 only with the Xcode generator, so cargo xtask build --auv3 uses a separate Xcode workspace.
# The AUv3 has its own plugin code, so it can be installed and compared beside the AUv2 component,
# which has the same manufacturer code. Logic and auval cannot tell apart two components with the same codes.
# JUCE always sandboxes the macOS AUv3 extension.
# Explicitly enabling the sandbox adds access to files chosen in the preset import and export panels,
# and audio input for the Standalone app.
if(IMAGE_CONTROL_AUV3)
    if(NOT APPLE OR NOT CMAKE_GENERATOR STREQUAL "Xcode")
        message(FATAL_ERROR "IMAGE_CONTROL_AUV3 requires macOS and the Xcode generator.")
    endif()
    juce_add_plugin(
        ImageControlAUv3
        ${PLUGIN_COMMON_OPTIONS}
        VERSION
        ${PROJECT_VERSION}
        BUNDLE_ID
        com.esgrove.imagecontrol.auv3
        PLUGIN_CODE
        Egi3
        FORMATS
        AUv3
        Standalone
        PRODUCT_NAME
        "ImageControl AUv3"
        APP_SANDBOX_ENABLED
        TRUE
        APP_SANDBOX_OPTIONS
        com.apple.security.files.user-selected.read-write
        com.apple.security.device.audio-input
        MICROPHONE_PERMISSION_ENABLED
        TRUE
    )
    # Local builds sign ad hoc, like the VST3 and AUv2 bundles, so no development team is needed.
    # Xcode signs each bundle with the entitlements that JUCE generates.
    foreach(signed_target ImageControlAUv3_Standalone ImageControlAUv3_AUv3 ImageControlAUv3_AUv3_Framework)
        set_target_properties(
            ${signed_target}
            PROPERTIES
                XCODE_ATTRIBUTE_CODE_SIGN_IDENTITY "-"
                XCODE_ATTRIBUTE_CODE_SIGN_STYLE Manual
                XCODE_ATTRIBUTE_DEVELOPMENT_TEAM ""
        )
    endforeach()
    # Xcode requires the framework's build setting to match the identifier in its JUCE-generated Info.plist.
    set_target_properties(
        ImageControlAUv3_AUv3_Framework PROPERTIES XCODE_ATTRIBUTE_PRODUCT_BUNDLE_IDENTIFIER
                                                   com.esgrove.imagecontrol.auv3.internal
    )
endif()

# Ninja's linker signature seals only the plugin executable, not its completed bundle or generated moduleinfo.json.
# Sign both bundles with Hardened Runtime after resource and moduleinfo generation.
if(APPLE)
    if(TARGET ImageControl_VST3)
        set_target_properties(
            ImageControl_VST3 PROPERTIES XCODE_ATTRIBUTE_CODE_SIGNING_ALLOWED NO XCODE_ATTRIBUTE_CODE_SIGNING_REQUIRED
                                                                                 NO
        )
        add_custom_target(
            ImageControl_VST3Sign ALL
            COMMAND /bin/bash "${CMAKE_CURRENT_SOURCE_DIR}/../common.sh" sign_mac_plugin_bundle
                    "$<TARGET_BUNDLE_DIR:ImageControl_VST3>"
            DEPENDS ImageControl_VST3
            VERBATIM
        )
    endif()
    if(TARGET ImageControl_AU)
        set_target_properties(
            ImageControl_AU PROPERTIES XCODE_ATTRIBUTE_CODE_SIGNING_ALLOWED NO XCODE_ATTRIBUTE_CODE_SIGNING_REQUIRED NO
        )
        add_custom_target(
            ImageControl_AUSign ALL
            COMMAND /bin/bash "${CMAKE_CURRENT_SOURCE_DIR}/../common.sh" sign_mac_plugin_bundle
                    "$<TARGET_BUNDLE_DIR:ImageControl_AU>"
            DEPENDS ImageControl_AU
            VERBATIM
        )
    endif()
endif()

# The shared sources compile into each plugin target rather than a static library,
# because a library of its own would compile the JUCE modules a second time.
set(PLUGIN_SHARED_SOURCES
    "${PLUGIN_SHARED_DIR}/ParameterSupport.cpp"
    "${PLUGIN_SHARED_DIR}/ParameterSupport.h"
    "${PLUGIN_SHARED_DIR}/analysis/SpatialAnalyzer.cpp"
    "${PLUGIN_SHARED_DIR}/analysis/SpatialAnalyzer.h"
    "${PLUGIN_SHARED_DIR}/analysis/StereoPositionCurve.cpp"
    "${PLUGIN_SHARED_DIR}/analysis/StereoPositionCurve.h"
    "${PLUGIN_SHARED_DIR}/analysis/StereoSampleFifo.h"
    "${PLUGIN_SHARED_DIR}/dsp/CrossoverDesign.cpp"
    "${PLUGIN_SHARED_DIR}/dsp/CrossoverDesign.h"
    "${PLUGIN_SHARED_DIR}/dsp/LinearPhaseBank.cpp"
    "${PLUGIN_SHARED_DIR}/dsp/LinearPhaseBank.h"
    "${PLUGIN_SHARED_DIR}/dsp/LinkwitzRileySplitter.cpp"
    "${PLUGIN_SHARED_DIR}/dsp/LinkwitzRileySplitter.h"
    "${PLUGIN_SHARED_DIR}/dsp/PartitionedConvolver.cpp"
    "${PLUGIN_SHARED_DIR}/dsp/PartitionedConvolver.h"
    "${PLUGIN_SHARED_DIR}/dsp/PhaseSwitch.cpp"
    "${PLUGIN_SHARED_DIR}/dsp/PhaseSwitch.h"
    "${PLUGIN_SHARED_DIR}/dsp/QuadratureAllpass.cpp"
    "${PLUGIN_SHARED_DIR}/dsp/QuadratureAllpass.h"
    "${PLUGIN_SHARED_DIR}/dsp/SmoothedGain.h"
    "${PLUGIN_SHARED_DIR}/dsp/StereoMoments.cpp"
    "${PLUGIN_SHARED_DIR}/dsp/StereoMoments.h"
    "${PLUGIN_SHARED_DIR}/state/EditableProcessor.cpp"
    "${PLUGIN_SHARED_DIR}/state/EditableProcessor.h"
    "${PLUGIN_SHARED_DIR}/state/ParameterHistory.cpp"
    "${PLUGIN_SHARED_DIR}/state/ParameterHistory.h"
    "${PLUGIN_SHARED_DIR}/state/PresetLibrary.cpp"
    "${PLUGIN_SHARED_DIR}/state/PresetLibrary.h"
    "${PLUGIN_SHARED_DIR}/state/ProcessingState.cpp"
    "${PLUGIN_SHARED_DIR}/state/ProcessingState.h"
    "${PLUGIN_SHARED_DIR}/state/SoundSchema.h"
    "${PLUGIN_SHARED_DIR}/ui/ContextMenu.cpp"
    "${PLUGIN_SHARED_DIR}/ui/ContextMenu.h"
    "${PLUGIN_SHARED_DIR}/ui/ContextMenuSections.cpp"
    "${PLUGIN_SHARED_DIR}/ui/ContextMenuSections.h"
    "${PLUGIN_SHARED_DIR}/ui/ControlSlider.cpp"
    "${PLUGIN_SHARED_DIR}/ui/ControlSlider.h"
    "${PLUGIN_SHARED_DIR}/ui/CorrelationMeter.cpp"
    "${PLUGIN_SHARED_DIR}/ui/CorrelationMeter.h"
    "${PLUGIN_SHARED_DIR}/ui/DesktopOverlay.cpp"
    "${PLUGIN_SHARED_DIR}/ui/DesktopOverlay.h"
    "${PLUGIN_SHARED_DIR}/ui/DisplayDisclosure.cpp"
    "${PLUGIN_SHARED_DIR}/ui/DisplayDisclosure.h"
    "${PLUGIN_SHARED_DIR}/ui/EditorScale.cpp"
    "${PLUGIN_SHARED_DIR}/ui/EditorScale.h"
    "${PLUGIN_SHARED_DIR}/ui/gl/Particle.h"
    "${PLUGIN_SHARED_DIR}/ui/gl/ParticleColours.cpp"
    "${PLUGIN_SHARED_DIR}/ui/gl/ParticleColours.h"
    "${PLUGIN_SHARED_DIR}/ui/HistoryAttachments.cpp"
    "${PLUGIN_SHARED_DIR}/ui/HistoryAttachments.h"
    "${PLUGIN_SHARED_DIR}/ui/HistorySeries.h"
    "${PLUGIN_SHARED_DIR}/ui/MeterRange.cpp"
    "${PLUGIN_SHARED_DIR}/ui/MeterRange.h"
    "${PLUGIN_SHARED_DIR}/ui/PeakMeter.cpp"
    "${PLUGIN_SHARED_DIR}/ui/PeakMeter.h"
    "${PLUGIN_SHARED_DIR}/ui/PluginLookAndFeel.cpp"
    "${PLUGIN_SHARED_DIR}/ui/PluginLookAndFeel.h"
    "${PLUGIN_SHARED_DIR}/ui/ProcessingToolbar.cpp"
    "${PLUGIN_SHARED_DIR}/ui/ProcessingToolbar.h"
    "${PLUGIN_SHARED_DIR}/ui/ProcessingToolbarContent.h"
    "${PLUGIN_SHARED_DIR}/ui/ProcessingToolbarPresets.cpp"
    "${PLUGIN_SHARED_DIR}/ui/RadioChoice.cpp"
    "${PLUGIN_SHARED_DIR}/ui/RadioChoice.h"
    "${PLUGIN_SHARED_DIR}/ui/SettingsChoices.cpp"
    "${PLUGIN_SHARED_DIR}/ui/SettingsChoices.h"
    "${PLUGIN_SHARED_DIR}/ui/SettingsControls.cpp"
    "${PLUGIN_SHARED_DIR}/ui/SettingsControls.h"
    "${PLUGIN_SHARED_DIR}/ui/SoloButton.cpp"
    "${PLUGIN_SHARED_DIR}/ui/SoloButton.h"
    "${PLUGIN_SHARED_DIR}/ui/Theme.cpp"
    "${PLUGIN_SHARED_DIR}/ui/Theme.h"
    "${PLUGIN_SHARED_DIR}/ui/ThemePreference.cpp"
    "${PLUGIN_SHARED_DIR}/ui/ThemePreference.h"
    "${PLUGIN_SHARED_DIR}/ui/TooltipOverlay.cpp"
    "${PLUGIN_SHARED_DIR}/ui/TooltipOverlay.h"
)

# Shared code that needs juce_opengl, listed apart because the render benchmark compiles it without the other sources.
set(PLUGIN_SHARED_GL_SOURCES
    "${PLUGIN_SHARED_DIR}/ui/gl/ParticleRenderer.cpp"
    "${PLUGIN_SHARED_DIR}/ui/gl/ParticleRenderer.h"
    "${PLUGIN_SHARED_DIR}/ui/gl/ParticleRendererTargets.cpp"
    "${PLUGIN_SHARED_DIR}/ui/gl/ParticleRendererTargets.h"
)

set(IMAGE_CONTROL_SOURCES
    ${PLUGIN_SHARED_SOURCES}
    ${PLUGIN_SHARED_GL_SOURCES}
    "${IMAGE_CONTROL_DIR}/src/ImageControlEditor.cpp"
    "${IMAGE_CONTROL_DIR}/src/ImageControlEditorControls.cpp"
    "${IMAGE_CONTROL_DIR}/src/ImageControlEditorLayout.cpp"
    "${IMAGE_CONTROL_DIR}/src/ImageControlEditorMenus.cpp"
    "${IMAGE_CONTROL_DIR}/src/ImageControlEditorWindows.cpp"
    "${IMAGE_CONTROL_DIR}/src/ImageControlEditor.h"
    "${IMAGE_CONTROL_DIR}/src/ImageControlProcessor.cpp"
    "${IMAGE_CONTROL_DIR}/src/ImageControlProcessor.h"
    "${IMAGE_CONTROL_DIR}/src/Parameters.cpp"
    "${IMAGE_CONTROL_DIR}/src/Parameters.h"
    "${IMAGE_CONTROL_DIR}/src/ProcessingState.cpp"
    "${IMAGE_CONTROL_DIR}/src/ProcessingState.h"
    "${IMAGE_CONTROL_DIR}/src/UserPresets.cpp"
    "${IMAGE_CONTROL_DIR}/src/UserPresets.h"
    "${IMAGE_CONTROL_DIR}/src/dsp/BandCorrelation.cpp"
    "${IMAGE_CONTROL_DIR}/src/dsp/BandCorrelation.h"
    "${IMAGE_CONTROL_DIR}/src/dsp/BandResponse.cpp"
    "${IMAGE_CONTROL_DIR}/src/dsp/BandResponse.h"
    "${IMAGE_CONTROL_DIR}/src/dsp/MinimumPhaseSplit.cpp"
    "${IMAGE_CONTROL_DIR}/src/dsp/MinimumPhaseSplit.h"
    "${IMAGE_CONTROL_DIR}/src/dsp/MultibandImager.cpp"
    "${IMAGE_CONTROL_DIR}/src/dsp/MultibandImager.h"
    "${IMAGE_CONTROL_DIR}/src/dsp/MultibandImagerPartition.cpp"
    "${IMAGE_CONTROL_DIR}/src/ui/BandStrip.cpp"
    "${IMAGE_CONTROL_DIR}/src/ui/BandStrip.h"
    "${IMAGE_CONTROL_DIR}/src/ui/FullBandPanel.cpp"
    "${IMAGE_CONTROL_DIR}/src/ui/FullBandPanel.h"
    "${IMAGE_CONTROL_DIR}/src/ui/SettingsChoices.cpp"
    "${IMAGE_CONTROL_DIR}/src/ui/SettingsChoices.h"
    "${IMAGE_CONTROL_DIR}/src/ui/SettingsPanel.cpp"
    "${IMAGE_CONTROL_DIR}/src/ui/SettingsPanel.h"
    "${IMAGE_CONTROL_DIR}/src/ui/KeyboardShortcutsPanel.cpp"
    "${IMAGE_CONTROL_DIR}/src/ui/KeyboardShortcutsPanel.h"
    "${IMAGE_CONTROL_DIR}/src/ui/PositionProfile.cpp"
    "${IMAGE_CONTROL_DIR}/src/ui/PositionProfile.h"
    "${IMAGE_CONTROL_DIR}/src/ui/SpatialSpectrogramView.cpp"
    "${IMAGE_CONTROL_DIR}/src/ui/SpatialSpectrogramViewInput.cpp"
    "${IMAGE_CONTROL_DIR}/src/ui/SpatialSpectrogramView.h"
    "${IMAGE_CONTROL_DIR}/src/ui/SpectrogramParticles.cpp"
    "${IMAGE_CONTROL_DIR}/src/ui/SpectrogramParticles.h"
    "${IMAGE_CONTROL_DIR}/src/ui/SpectrogramWorker.cpp"
    "${IMAGE_CONTROL_DIR}/src/ui/SpectrogramWorker.h"
    "${IMAGE_CONTROL_DIR}/src/ui/RenderBenchmark.h"
    "${IMAGE_CONTROL_DIR}/src/ui/SplitDivider.cpp"
    "${IMAGE_CONTROL_DIR}/src/ui/SplitDivider.h"
    "${IMAGE_CONTROL_DIR}/src/ui/StereoHistory.cpp"
    "${IMAGE_CONTROL_DIR}/src/ui/StereoHistory.h"
    "${IMAGE_CONTROL_DIR}/src/ui/StereoHistoryLane.cpp"
    "${IMAGE_CONTROL_DIR}/src/ui/StereoHistoryLane.h"
)
# Every plugin target compiles the same sources with the same definitions and libraries.
set(IMAGE_CONTROL_PLUGIN_TARGETS ImageControl)
if(TARGET ImageControlAUv3)
    list(APPEND IMAGE_CONTROL_PLUGIN_TARGETS ImageControlAUv3)
endif()

foreach(plugin_target IN LISTS IMAGE_CONTROL_PLUGIN_TARGETS)
    target_sources(${plugin_target} PRIVATE ${IMAGE_CONTROL_SOURCES})
    target_include_directories(
        ${plugin_target} PUBLIC "${IMAGE_CONTROL_DIR}/src" "${CMAKE_CURRENT_SOURCE_DIR}"
                                "${IMAGE_CONTROL_GENERATED_DIR}"
    )

    target_compile_definitions(
        ${plugin_target}
        PUBLIC
            JUCE_DISABLE_JUCE_VERSION_PRINTING=1
            JUCE_USE_CURL=0
            JUCE_VST3_CAN_REPLACE_VST2=0
            JUCE_WEB_BROWSER=0
            JUCE_WIN_PER_MONITOR_DPI_AWARE=1
    )

    # The spectrogram draws its particles with OpenGL through a context attached to the editor,
    # which also paints the editor's components over the GL picture.
    # On macOS, the editor also presents through JUCE's Metal layer renderer while no GL context is attached,
    # with Core Graphics painting each changed region into a Metal texture instead of one merged region.
    if(APPLE)
        target_compile_definitions(${plugin_target} PUBLIC JUCE_COREGRAPHICS_RENDER_WITH_MULTIPLE_PAINT_CALLS=1)
    endif()

    # Standard library hardening, as in the AudioBatch build:
    # an out-of-range container access or an empty optional stops the host at the bug
    # instead of silently corrupting its memory.
    # Release builds use the fast mode, whose checks cost little, and Debug builds the extensive one.
    # The benchmark measures its cost on the hot paths, built once with and once without IMAGE_CONTROL_HARDENING.
    if(IMAGE_CONTROL_HARDENING)
        if(APPLE)
            target_compile_definitions(
                ${plugin_target}
                PUBLIC
                    _LIBCPP_HARDENING_MODE=$<IF:$<CONFIG:Debug>,_LIBCPP_HARDENING_MODE_EXTENSIVE,_LIBCPP_HARDENING_MODE_FAST>
            )
        elseif(MSVC)
            target_compile_definitions(${plugin_target} PUBLIC _MSVC_STL_HARDENING=1)
        endif()
    endif()
endforeach()

# The plugin's own sources get strict warnings as errors, like the AudioBatch sources.
# JUCE headers are written to JUCE's own rules, so they are treated as system or external headers.
# The JUCE module sources keep JUCE's recommended warnings, promoted to errors in sanitizer builds.
set(IMAGE_CONTROL_JUCE_MODULES "${CMAKE_CURRENT_SOURCE_DIR}/../cpp/JUCE/modules")
if(MSVC)
    set(IMAGE_CONTROL_WARNINGS
        /W4
        /WX
        /permissive-
        /utf-8
        /external:I
        "${IMAGE_CONTROL_JUCE_MODULES}"
        /external:W0
    )
else()
    set(IMAGE_CONTROL_WARNINGS
        -isystem
        "${IMAGE_CONTROL_JUCE_MODULES}"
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
endif()
set(IMAGE_CONTROL_COMPILED_SOURCES ${IMAGE_CONTROL_SOURCES})
list(FILTER IMAGE_CONTROL_COMPILED_SOURCES INCLUDE REGEX "\\.cpp$")
set_source_files_properties(
    ${IMAGE_CONTROL_COMPILED_SOURCES} TARGET_DIRECTORY ImageControl
    PROPERTIES COMPILE_OPTIONS "${IMAGE_CONTROL_WARNINGS}"
)

# Both editors embed the same Roboto fonts as AudioBatch, from the shared assets.
juce_add_binary_data(
    PluginFonts
    HEADER_NAME PluginFontsData.h
    NAMESPACE PluginFontsData
    SOURCES
        "${CMAKE_CURRENT_SOURCE_DIR}/../assets/Roboto-Regular.ttf"
        "${CMAKE_CURRENT_SOURCE_DIR}/../assets/Roboto-SemiBold.ttf"
        "${CMAKE_CURRENT_SOURCE_DIR}/../assets/RobotoMono-Regular.ttf"
        "${CMAKE_CURRENT_SOURCE_DIR}/../assets/RobotoMono-SemiBold.ttf"
)

# The GLSL sources of the shared particle renderer, embedded in every target that compiles it.
juce_add_binary_data(
    PluginShaders
    HEADER_NAME PluginShadersData.h
    NAMESPACE PluginShadersData
    SOURCES
        "${PLUGIN_SHARED_DIR}/ui/gl/shaders/composite.frag"
        "${PLUGIN_SHARED_DIR}/ui/gl/shaders/downsample.frag"
        "${PLUGIN_SHARED_DIR}/ui/gl/shaders/fade.frag"
        "${PLUGIN_SHARED_DIR}/ui/gl/shaders/particle.frag"
        "${PLUGIN_SHARED_DIR}/ui/gl/shaders/particle.vert"
        "${PLUGIN_SHARED_DIR}/ui/gl/shaders/screen.vert"
        "${PLUGIN_SHARED_DIR}/ui/gl/shaders/upsample.frag"
)

foreach(plugin_target IN LISTS IMAGE_CONTROL_PLUGIN_TARGETS)
    target_link_libraries(
        ${plugin_target}
        PRIVATE
            juce::juce_audio_processors
            juce::juce_audio_utils
            juce::juce_dsp
            juce::juce_opengl
            PluginShaders
            PluginFonts
        PUBLIC juce::juce_recommended_config_flags juce::juce_recommended_warning_flags
    )
endforeach()

# The ImageControl_pluginval target validates the VST3, when configured with -DAUDIOBATCH_PLUGINVAL=ON.
include("${CMAKE_CURRENT_SOURCE_DIR}/../cpp/cmake/Pluginval.cmake")
audiobatch_add_pluginval(ImageControl)

include("${CMAKE_CURRENT_SOURCE_DIR}/ms-control/MSControl.cmake")

if(IMAGE_CONTROL_BUILD_TESTS)
    include(CTest)
    # IMAGE_CONTROL_BUILD_TESTS owns this project's tests, even in a cache with BUILD_TESTING=OFF.
    enable_testing()

    # {fmt} prints the console output of the benchmark, the preset writer, and the RTSan host.
    # The plugin and its format wrappers never link it, since plugin code does not print.
    # The pin matches the AudioBatch application in ../cpp/CMakeLists.txt.
    # SYSTEM exempts its headers from the warnings-as-errors flags.
    include(FetchContent)
    FetchContent_Declare(
        fmt
        GIT_REPOSITORY https://github.com/fmtlib/fmt.git
        # 12.2.1
        GIT_TAG 208219daff58f2a7438f6931cc2ddc358acf33ef
        SYSTEM
    )
    set(FMT_DOC OFF CACHE BOOL "" FORCE)
    set(FMT_INSTALL OFF CACHE BOOL "" FORCE)
    set(FMT_TEST OFF CACHE BOOL "" FORCE)
    set(FMT_FUZZ OFF CACHE BOOL "" FORCE)
    set(FMT_MODULE OFF CACHE BOOL "" FORCE)
    FetchContent_MakeAvailable(fmt)

    # The independent parity host compiles its own JUCE modules. Production plugin targets never host plugins.
    get_filename_component(IMAGE_CONTROL_PARITY_REPOSITORY "${CMAKE_CURRENT_SOURCE_DIR}" DIRECTORY)
    juce_add_console_app(ImageControlParity PRODUCT_NAME "ImageControlParity")
    target_sources(
        ImageControlParity
        PRIVATE
            "${IMAGE_CONTROL_DIR}/tests/PluginParity.cpp" "${IMAGE_CONTROL_DIR}/tests/PluginParityScenarios.cpp"
            "${IMAGE_CONTROL_DIR}/tests/PluginParityScenarios.h"
            "${IMAGE_CONTROL_DIR}/tests/MSControlParityScenarios.cpp"
    )
    target_include_directories(ImageControlParity PRIVATE "${IMAGE_CONTROL_DIR}")
    target_compile_definitions(
        ImageControlParity
        PRIVATE
            JUCE_PLUGINHOST_VST3=1
            JUCE_USE_CURL=0
            JUCE_WEB_BROWSER=0
            JUCE_DISABLE_JUCE_VERSION_PRINTING=1
            IMAGE_CONTROL_PARITY_REPOSITORY="${IMAGE_CONTROL_PARITY_REPOSITORY}"
    )
    target_link_libraries(
        ImageControlParity
        PRIVATE juce::juce_audio_processors juce::juce_audio_utils fmt::fmt
        PUBLIC juce::juce_recommended_config_flags juce::juce_recommended_warning_flags
    )
    if(IMAGE_CONTROL_HARDENING)
        if(APPLE)
            target_compile_definitions(
                ImageControlParity
                PRIVATE
                    _LIBCPP_HARDENING_MODE=$<IF:$<CONFIG:Debug>,_LIBCPP_HARDENING_MODE_EXTENSIVE,_LIBCPP_HARDENING_MODE_FAST>
            )
        elseif(MSVC)
            target_compile_definitions(ImageControlParity PRIVATE _MSVC_STL_HARDENING=1)
        endif()
    endif()
    set_source_files_properties(
        "${IMAGE_CONTROL_DIR}/tests/PluginParity.cpp"
        "${IMAGE_CONTROL_DIR}/tests/PluginParityScenarios.cpp"
        "${IMAGE_CONTROL_DIR}/tests/MSControlParityScenarios.cpp"
        TARGET_DIRECTORY
        ImageControlParity
        PROPERTIES COMPILE_OPTIONS "${IMAGE_CONTROL_WARNINGS}"
    )
    set(IMAGE_CONTROL_PARITY_RUST_BUNDLE "" CACHE PATH
                                                  "Explicit Rust build-tree VST3 for CTest cross-implementation parity"
    )
    if(IMAGE_CONTROL_PARITY_RUST_BUNDLE)
        add_test(
            NAME ImageControlParity.Plugins
            COMMAND ImageControlParity --cpp "$<TARGET_BUNDLE_DIR:ImageControl_VST3>" --rust
                    "${IMAGE_CONTROL_PARITY_RUST_BUNDLE}" --report "${CMAKE_CURRENT_BINARY_DIR}/plugin-parity.json"
        )
        set_tests_properties(ImageControlParity.Plugins PROPERTIES LABELS "parity;integration" TIMEOUT 300)
    endif()

    if(IMAGE_CONTROL_SANITIZE STREQUAL "realtime")
        # This process hosts the instrumented build-tree bundle with the same startup-linked RTSan runtime.
        add_executable(ImageControlRealtimeTests "${IMAGE_CONTROL_DIR}/tests/RealtimeTests.cpp")
        target_link_libraries(ImageControlRealtimeTests PRIVATE ImageControl fmt::fmt)
        # Compile the host implementation into shared JUCE code only in this isolated verification tree.
        target_compile_definitions(ImageControl PRIVATE JUCE_PLUGINHOST_VST3=1)
        target_compile_definitions(
            ImageControlRealtimeTests PRIVATE JUCE_PLUGINHOST_VST3=1
                                              IMAGE_CONTROL_REALTIME_VST3_PATH="$<TARGET_BUNDLE_DIR:ImageControl_VST3>"
        )
        target_link_options(ImageControlRealtimeTests PRIVATE -fsanitize=realtime)
        if(APPLE AND TARGET ImageControl_VST3Sign)
            add_dependencies(ImageControlRealtimeTests ImageControl_VST3Sign)
        else()
            add_dependencies(ImageControlRealtimeTests ImageControl_VST3)
        endif()
        set_source_files_properties(
            "${IMAGE_CONTROL_DIR}/tests/RealtimeTests.cpp" TARGET_DIRECTORY ImageControlRealtimeTests
            PROPERTIES COMPILE_OPTIONS "${IMAGE_CONTROL_WARNINGS}"
        )
        find_program(IMAGE_CONTROL_UV_EXECUTABLE uv REQUIRED)

        # Each callback scenario gets its own process, report directory, and bounded shared runner.
        function(image_control_add_realtime_case case_name)
            set(case_arguments ${ARGN})
            # Successful and continuing scenarios must reach their own completion marker, not just exit quietly.
            # Fail-fast detector controls and blocked audits terminate before that marker by design.
            if(NOT "--expect" IN_LIST case_arguments OR "--diagnostic" IN_LIST case_arguments)
                list(APPEND case_arguments --require-output "^ImageControl RTSan scenario completed: ${case_name}$")
            endif()
            add_test(
                NAME ImageControlRealtime.${case_name}
                COMMAND
                    "${IMAGE_CONTROL_UV_EXECUTABLE}" run --script
                    "${CMAKE_CURRENT_SOURCE_DIR}/../tests/realtime_sanitizer.py" --executable
                    "$<TARGET_FILE:ImageControlRealtimeTests>" --case "${case_name}" --artifacts
                    "${CMAKE_CURRENT_BINARY_DIR}/realtime-artifacts" ${case_arguments}
            )
            set_tests_properties(ImageControlRealtime.${case_name} PROPERTIES LABELS "realtime" TIMEOUT 45)
        endfunction()

        image_control_add_realtime_case(control-clean)
        image_control_add_realtime_case(
            control-allocate
            --control
            --expect
            malloc
            --stack
            allocateControl
        )
        image_control_add_realtime_case(
            control-free
            --control
            --expect
            free
            --stack
            freeControl
        )
        image_control_add_realtime_case(
            control-mutex
            --control
            --expect
            pthread_mutex_lock
            --stack
            mutexControl
        )
        set_tests_properties(
            ImageControlRealtime.control-clean ImageControlRealtime.control-allocate ImageControlRealtime.control-free
            ImageControlRealtime.control-mutex PROPERTIES LABELS "realtime;realtime-control"
        )
        foreach(
            case_name IN
            ITEMS
                direct-neutral-mono
                direct-neutral-stereo
                direct-active-mono
                direct-active-stereo
                direct-transitions
                direct-minimum-mono
                direct-minimum-stereo
                direct-phase-transitions
                imager-handoff-neutral
                imager-handoff-active
        )
            image_control_add_realtime_case(${case_name})
            set_tests_properties(ImageControlRealtime.${case_name} PROPERTIES LABELS "realtime;realtime-clean")
        endforeach()
        # Observed on arm64 macOS with Homebrew LLVM 23: the host locks its MIDI event list before entering the bundle.
        # Optimized builds inline MidiEventList::clear into associateWith, so match the enclosing host operation.
        # These fail-fast audits are BLOCKED, not a claim that the hosted path is real-time safe.
        foreach(case_name IN ITEMS hosted-first-callback hosted-cached-parameters)
            image_control_add_realtime_case(
                ${case_name}
                "--argument=--case"
                "--argument=${case_name}"
                "--argument=--plugin"
                "--argument=$<TARGET_BUNDLE_DIR:ImageControl_VST3>"
                --expect
                pthread_mutex_lock
                --stack
                "juce::VST3PluginInstanceHeadless::associateWith"
                --stack
                processHosted
            )
            set_tests_properties(
                ImageControlRealtime.${case_name} PROPERTIES LABELS "realtime;realtime-known-regression"
            )
        endforeach()

        # Continuing probes reach the bundle without suppressing the host's earlier findings.
        # The unchanged path has 8 reports: host clear/count lock-unlock pairs and the bundle callback lock-unlock.
        # A changed cached parameter adds one Darwin thread-local initialization calloc beneath parameter delivery.
        # Require the exact call/owner pair in each report, not an arbitrary mutex or allocator anywhere in the stack.
        set(IMAGE_CONTROL_HOSTED_LOCK_STACK
            "(?s:unsafe function .pthread_mutex_(lock|unlock). .*juce::(MidiEventList::(clear|getEventCount)|VST3PluginInstanceHeadless::associateWith|JuceVST3Component::processAudio))"
        )
        set(IMAGE_CONTROL_HOSTED_PARAMETER_STACK
            "(?s:unsafe function .calloc. .*juce::JuceVST3Component::processParameterChanges)"
        )
        image_control_add_realtime_case(
            hosted-first-callback-diagnostic
            "--argument=--case"
            "--argument=hosted-first-callback-diagnostic"
            "--argument=--plugin"
            "--argument=$<TARGET_BUNDLE_DIR:ImageControl_VST3>"
            --diagnostic
            --expect
            pthread_mutex_lock
            --expect
            pthread_mutex_unlock
            --stack
            "${IMAGE_CONTROL_HOSTED_LOCK_STACK}"
            --stack
            processHosted
            --require-output
            "^[ ]*Unique error count: 8[ ]*$"
        )
        image_control_add_realtime_case(
            hosted-cached-parameters-diagnostic
            "--argument=--case"
            "--argument=hosted-cached-parameters-diagnostic"
            "--argument=--plugin"
            "--argument=$<TARGET_BUNDLE_DIR:ImageControl_VST3>"
            --diagnostic
            --expect
            pthread_mutex_lock
            --expect
            pthread_mutex_unlock
            --expect
            calloc
            --stack
            "${IMAGE_CONTROL_HOSTED_LOCK_STACK}|${IMAGE_CONTROL_HOSTED_PARAMETER_STACK}"
            --stack
            processHosted
            --require-output
            "^[ ]*Unique error count: 9[ ]*$"
        )
        set_tests_properties(
            ImageControlRealtime.hosted-first-callback-diagnostic
            ImageControlRealtime.hosted-cached-parameters-diagnostic
            PROPERTIES LABELS "realtime;realtime-known-regression;realtime-diagnostic"
        )
        include("${MS_CONTROL_DIR}/MSControlRealtime.cmake")
    endif()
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

    # Property checks of the versioned state codecs, at the same pin as the C++ application.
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

    set(IMAGE_CONTROL_TEST_SOURCES
        "${IMAGE_CONTROL_DIR}/tests/AnalyzerTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ProcessingStateTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/StateFormatTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ParameterHistoryTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ComparisonPresetTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ComparisonTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ComparisonTestSupport.h"
        "${IMAGE_CONTROL_DIR}/tests/UserPresetsTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/HistoryControlTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/EditorScaleTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/EditingWorkflowTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/FullBandPanelTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/MeterRangeTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/SettingsControlsTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ContextMenuTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/EditorContextMenuTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/CompactEditingWorkflowTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/PresetWorkflowTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/PresetResultTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/PresetWorkflowTestSupport.h"
        "${PLUGIN_SHARED_DIR}/tests/ContextMenuTestSupport.h"
        "${PLUGIN_SHARED_DIR}/tests/DesktopTestSupport.h"
        "${PLUGIN_SHARED_DIR}/tests/PresetWorkflowTestSupport.h"
        "${PLUGIN_SHARED_DIR}/tests/SystemErrorTestSupport.h"
        "${IMAGE_CONTROL_DIR}/tests/ControlLayoutTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ControlLayoutTestSupport.h"
        "${IMAGE_CONTROL_DIR}/tests/BandStripTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/KeyboardShortcutsTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/CompactBandGeometryTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/CompactBandInputTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/CompactBandNumericTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/CompactBandTestSupport.h"
        "${IMAGE_CONTROL_DIR}/tests/CompactLayoutTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ConvolverTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/CorrelationMeterTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/CorrelationTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/CrossoverTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/SpectrogramOverlayTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ShaderSourceTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/HistorySeriesTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ImageControlEditorTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/HostContractsTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ImagerTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/FullBandTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/MinimumPhaseTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ProcessorTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ProcessorStateTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ProcessorTestSupport.h"
        "${IMAGE_CONTROL_DIR}/tests/RecoveryTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/SpectrogramViewTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/SpectrogramParticlesTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ViewInteractionTestSupport.h"
        "${IMAGE_CONTROL_DIR}/tests/SpectrogramWorkerTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/StateThreadingTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/StereoSampleFifoTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/MeterDisplayTestSupport.h"
        "${IMAGE_CONTROL_DIR}/tests/StereoHistoryEditorTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/StereoHistoryTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ThemeTests.cpp"
        "${PLUGIN_SHARED_DIR}/tests/SnapshotSupport.h"
        "${PLUGIN_SHARED_DIR}/tests/ThemeTestSupport.h"
        "${IMAGE_CONTROL_DIR}/tests/TestMain.cpp"
    )
    add_executable(ImageControlTests ${IMAGE_CONTROL_TEST_SOURCES})
    target_link_libraries(
        ImageControlTests
        PRIVATE
            ImageControl
            PluginShaders
            GTest::gtest
            rapidcheck
            fmt::fmt
    )
    target_include_directories(ImageControlTests PRIVATE "${IMAGE_CONTROL_DIR}")
    target_compile_definitions(
        ImageControlTests PRIVATE IMAGE_CONTROL_SHADER_SOURCE_ROOT="${PLUGIN_SHARED_DIR}/ui/gl/shaders"
    )
    if(WIN32)
        # windows.h defines min and max macros that break std::min and std::max in the tests,
        # and its full form defines small, which breaks RapidCheck in the files that also pump native events.
        target_compile_definitions(ImageControlTests PRIVATE NOMINMAX WIN32_LEAN_AND_MEAN)
    endif()
    set_source_files_properties(
        ${IMAGE_CONTROL_TEST_SOURCES} TARGET_DIRECTORY ImageControlTests
        PROPERTIES COMPILE_OPTIONS "${IMAGE_CONTROL_WARNINGS}"
    )
    include(GoogleTest)
    gtest_discover_tests(
        ImageControlTests
        DISCOVERY_MODE
        PRE_TEST
        DISCOVERY_TIMEOUT
        60
        PROPERTIES
        TIMEOUT 180 LABELS unit
    )
    include("${MS_CONTROL_DIR}/MSControlTests.cmake")

    # Times the audio processing and the spectrogram rendering. It is not a test, so CTest does not run it.
    add_executable(
        ImageControlBenchmark
        "${IMAGE_CONTROL_DIR}/benchmarks/Benchmark.cpp" "${IMAGE_CONTROL_DIR}/benchmarks/BenchmarkSupport.h"
        "${IMAGE_CONTROL_DIR}/benchmarks/CallbackBenchmarks.cpp"
        "${IMAGE_CONTROL_DIR}/benchmarks/ComponentBenchmarks.cpp"
    )
    target_link_libraries(ImageControlBenchmark PRIVATE ImageControl fmt::fmt)
    target_include_directories(ImageControlBenchmark PRIVATE "${IMAGE_CONTROL_DIR}")
    set_source_files_properties(
        "${IMAGE_CONTROL_DIR}/benchmarks/Benchmark.cpp"
        "${IMAGE_CONTROL_DIR}/benchmarks/CallbackBenchmarks.cpp"
        "${IMAGE_CONTROL_DIR}/benchmarks/ComponentBenchmarks.cpp"
        TARGET_DIRECTORY
        ImageControlBenchmark
        PROPERTIES COMPILE_OPTIONS "${IMAGE_CONTROL_WARNINGS}"
    )

    # Isolated renderer benchmark compiles the production passes with optional Release GPU queries.
    # Its native helper owns a real context, while explicit offscreen batches exclude swap and presentation pacing.
    juce_add_console_app(ImageControlRenderBenchmark PRODUCT_NAME "ImageControlRenderBenchmark")
    target_sources(
        ImageControlRenderBenchmark
        PRIVATE
            "${IMAGE_CONTROL_DIR}/benchmarks/RenderBenchmark.cpp"
            "${IMAGE_CONTROL_DIR}/src/Parameters.cpp"
            ${PLUGIN_SHARED_GL_SOURCES}
            "${PLUGIN_SHARED_DIR}/ParameterSupport.cpp"
            "${PLUGIN_SHARED_DIR}/ui/Theme.cpp"
    )
    target_include_directories(
        ImageControlRenderBenchmark PRIVATE "${IMAGE_CONTROL_DIR}/src" "${CMAKE_CURRENT_SOURCE_DIR}"
    )
    target_compile_definitions(
        ImageControlRenderBenchmark
        PRIVATE
            IMAGE_CONTROL_RENDER_BENCHMARK=1
            JUCE_USE_CURL=0
            JUCE_WEB_BROWSER=0
            JUCE_DISABLE_JUCE_VERSION_PRINTING=1
            JUCE_WIN_PER_MONITOR_DPI_AWARE=1
    )
    target_link_libraries(
        ImageControlRenderBenchmark
        PRIVATE
            juce::juce_audio_processors
            juce::juce_gui_basics
            juce::juce_opengl
            PluginShaders
            fmt::fmt
        PUBLIC juce::juce_recommended_config_flags juce::juce_recommended_warning_flags
    )
    if(IMAGE_CONTROL_HARDENING)
        if(APPLE)
            target_compile_definitions(
                ImageControlRenderBenchmark
                PRIVATE
                    _LIBCPP_HARDENING_MODE=$<IF:$<CONFIG:Debug>,_LIBCPP_HARDENING_MODE_EXTENSIVE,_LIBCPP_HARDENING_MODE_FAST>
            )
        elseif(MSVC)
            target_compile_definitions(ImageControlRenderBenchmark PRIVATE _MSVC_STL_HARDENING=1)
        endif()
    endif()
    set_source_files_properties(
        "${IMAGE_CONTROL_DIR}/benchmarks/RenderBenchmark.cpp"
        "${IMAGE_CONTROL_DIR}/src/Parameters.cpp"
        ${PLUGIN_SHARED_GL_SOURCES}
        "${PLUGIN_SHARED_DIR}/ParameterSupport.cpp"
        "${PLUGIN_SHARED_DIR}/ui/Theme.cpp"
        TARGET_DIRECTORY
        ImageControlRenderBenchmark
        PROPERTIES COMPILE_OPTIONS "${IMAGE_CONTROL_WARNINGS}"
    )

    # Record the selected configuration and effective native policy, not the requested cache option alone.
    # Debug and CI builds still compile these tools for help-only smoke checks, never for measurements.
    foreach(benchmark_target IN ITEMS ImageControlBenchmark ImageControlRenderBenchmark)
        target_compile_definitions(
            ${benchmark_target}
            PRIVATE
                IMAGE_CONTROL_BENCHMARK_BUILD_TYPE="$<CONFIG>"
                IMAGE_CONTROL_BENCHMARK_OPTIMIZED_BUILD=$<CONFIG:Release>
                IMAGE_CONTROL_BENCHMARK_NATIVE_CPU=$<AND:$<CONFIG:Release>,$<BOOL:${use_native}>>
        )
    endforeach()

    # Writes AudioBatch chain presets for the installed VST3 and Audio Unit,
    # which benchmarks/compare_formats.py renders and times through the AudioBatch CLI.
    juce_add_console_app(ImageControlPresetWriter PRODUCT_NAME "ImageControlPresetWriter")
    target_sources(
        ImageControlPresetWriter
        PRIVATE "${IMAGE_CONTROL_DIR}/benchmarks/PresetWriter.cpp" "${IMAGE_CONTROL_DIR}/src/Parameters.cpp"
                "${PLUGIN_SHARED_DIR}/ParameterSupport.cpp"
    )
    target_include_directories(
        ImageControlPresetWriter PRIVATE "${IMAGE_CONTROL_DIR}/src" "${CMAKE_CURRENT_SOURCE_DIR}"
    )
    target_compile_definitions(
        ImageControlPresetWriter PRIVATE JUCE_PLUGINHOST_AU=1 JUCE_PLUGINHOST_VST3=1 JUCE_USE_CURL=0 JUCE_WEB_BROWSER=0
    )
    target_link_libraries(
        ImageControlPresetWriter
        PRIVATE juce::juce_audio_processors juce::juce_audio_utils fmt::fmt
        PUBLIC juce::juce_recommended_config_flags juce::juce_recommended_warning_flags
    )
    if(IMAGE_CONTROL_HARDENING)
        if(APPLE)
            target_compile_definitions(
                ImageControlPresetWriter
                PRIVATE
                    _LIBCPP_HARDENING_MODE=$<IF:$<CONFIG:Debug>,_LIBCPP_HARDENING_MODE_EXTENSIVE,_LIBCPP_HARDENING_MODE_FAST>
            )
        elseif(MSVC)
            target_compile_definitions(ImageControlPresetWriter PRIVATE _MSVC_STL_HARDENING=1)
        endif()
    endif()
    set_source_files_properties(
        "${IMAGE_CONTROL_DIR}/benchmarks/PresetWriter.cpp"
        "${IMAGE_CONTROL_DIR}/src/Parameters.cpp"
        "${PLUGIN_SHARED_DIR}/ParameterSupport.cpp"
        TARGET_DIRECTORY
        ImageControlPresetWriter
        PROPERTIES COMPILE_OPTIONS "${IMAGE_CONTROL_WARNINGS}"
    )
endif()

# libFuzzer harnesses for the sound, comparison, and preset provenance state codecs of both plugins,
# and for the text format of their shared theme preference file,
# built by the macos-fuzz preset.
# CTest replays each committed corpus once, and sanitize.sh --fuzz also fuzzes each for a bounded time.
if(IMAGE_CONTROL_FUZZ)
    enable_testing()
    add_executable(SoundStateFuzzer "${IMAGE_CONTROL_DIR}/tests/fuzz/SoundStateFuzzer.cpp")
    target_link_libraries(SoundStateFuzzer PRIVATE ImageControl)
    target_include_directories(SoundStateFuzzer PRIVATE "${IMAGE_CONTROL_DIR}")
    target_link_options(SoundStateFuzzer PRIVATE -fsanitize=fuzzer)
    set_source_files_properties(
        "${IMAGE_CONTROL_DIR}/tests/fuzz/SoundStateFuzzer.cpp" TARGET_DIRECTORY SoundStateFuzzer
        PROPERTIES COMPILE_OPTIONS "${IMAGE_CONTROL_WARNINGS}"
    )
    add_test(
        NAME SoundStateFuzzer.Corpus COMMAND SoundStateFuzzer -runs=0
                                             "${IMAGE_CONTROL_DIR}/tests/fuzz/corpus/SoundStateFuzzer"
    )
    set_tests_properties(SoundStateFuzzer.Corpus PROPERTIES LABELS "fuzz" TIMEOUT 120)

    add_executable(MSControlStateFuzzer "${MS_CONTROL_DIR}/tests/fuzz/MSControlStateFuzzer.cpp")
    target_link_libraries(MSControlStateFuzzer PRIVATE MSControl)
    target_include_directories(MSControlStateFuzzer PRIVATE "${MS_CONTROL_DIR}")
    target_link_options(MSControlStateFuzzer PRIVATE -fsanitize=fuzzer)
    set_source_files_properties(
        "${MS_CONTROL_DIR}/tests/fuzz/MSControlStateFuzzer.cpp" TARGET_DIRECTORY MSControlStateFuzzer
        PROPERTIES COMPILE_OPTIONS "${IMAGE_CONTROL_WARNINGS}"
    )
    add_test(
        NAME MSControlStateFuzzer.Corpus COMMAND MSControlStateFuzzer -runs=0
                                                 "${MS_CONTROL_DIR}/tests/fuzz/corpus/MSControlStateFuzzer"
    )
    set_tests_properties(MSControlStateFuzzer.Corpus PROPERTIES LABELS "fuzz" TIMEOUT 120)

    add_executable(ThemePreferenceFuzzer "${PLUGIN_SHARED_DIR}/tests/fuzz/ThemePreferenceFuzzer.cpp")
    target_link_libraries(ThemePreferenceFuzzer PRIVATE ImageControl)
    target_link_options(ThemePreferenceFuzzer PRIVATE -fsanitize=fuzzer)
    set_source_files_properties(
        "${PLUGIN_SHARED_DIR}/tests/fuzz/ThemePreferenceFuzzer.cpp" TARGET_DIRECTORY ThemePreferenceFuzzer
        PROPERTIES COMPILE_OPTIONS "${IMAGE_CONTROL_WARNINGS}"
    )
    add_test(
        NAME ThemePreferenceFuzzer.Corpus COMMAND ThemePreferenceFuzzer -runs=0
                                                  "${PLUGIN_SHARED_DIR}/tests/fuzz/corpus/ThemePreferenceFuzzer"
    )
    set_tests_properties(ThemePreferenceFuzzer.Corpus PROPERTIES LABELS "fuzz" TIMEOUT 120)
endif()

# Fail sanitizer builds on warnings from owned targets, including the JUCE modules they compile.
# Fetched dependencies retain their own warning policies.
if(IMAGE_CONTROL_SANITIZE)
    get_property(
        image_control_targets
        DIRECTORY
        PROPERTY BUILDSYSTEM_TARGETS
    )
    foreach(target IN LISTS image_control_targets)
        set_property(TARGET ${target} PROPERTY COMPILE_WARNING_AS_ERROR YES)
    endforeach()
endif()
