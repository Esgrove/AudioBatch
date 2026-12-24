# MS Control
# A zero-latency Mid/Side companion to ImageControl for single tracks, as a VST3 and, on macOS, an Audio Unit.
# CMakeLists.txt includes this file after the ImageControl plugin, so it reuses the shared plugin options,
# the plugin formats, the warnings, the fonts, the particle backend, and the shared sources.

# MS Control releases on its own version, independent of ImageControl's project version.
set(MS_CONTROL_VERSION 1.0.0)
set(MS_CONTROL_DIR "${CPP_ROOT}/ms-control")

# A generated header as for ImageControl, in a directory of its own, so each plugin includes its own BuildInfo.h.
set(MS_CONTROL_GENERATED_DIR "${CMAKE_CURRENT_BINARY_DIR}/generated/ms-control")
configure_file("${MS_CONTROL_DIR}/src/BuildInfo.h.in" "${MS_CONTROL_GENERATED_DIR}/BuildInfo.h" @ONLY)

juce_add_plugin(
    MSControl
    ${PLUGIN_COMMON_OPTIONS}
    VERSION
    ${MS_CONTROL_VERSION}
    BUNDLE_ID
    com.esgrove.mscontrol
    PLUGIN_CODE
    Egms
    FORMATS
    ${IMAGE_CONTROL_FORMATS}
    PRODUCT_NAME
    "MS Control"
)

set(MS_CONTROL_SOURCES
    ${PLUGIN_SHARED_SOURCES}
    ${PLUGIN_PARTICLE_SOURCES}
    "${MS_CONTROL_DIR}/src/dsp/LinearPhaseStrip.cpp"
    "${MS_CONTROL_DIR}/src/dsp/LinearPhaseStrip.h"
    "${MS_CONTROL_DIR}/src/dsp/MidSideStrip.cpp"
    "${MS_CONTROL_DIR}/src/dsp/MidSideStrip.h"
    "${MS_CONTROL_DIR}/src/dsp/StripControls.cpp"
    "${MS_CONTROL_DIR}/src/dsp/StripControls.h"
    "${MS_CONTROL_DIR}/src/scope/ScopeAnalysis.cpp"
    "${MS_CONTROL_DIR}/src/scope/ScopeAnalysis.h"
    "${MS_CONTROL_DIR}/src/scope/ScopeChoices.cpp"
    "${MS_CONTROL_DIR}/src/scope/ScopeChoices.h"
    "${MS_CONTROL_DIR}/src/scope/ScopeColours.cpp"
    "${MS_CONTROL_DIR}/src/scope/ScopeColours.h"
    "${MS_CONTROL_DIR}/src/scope/ScopeEngine.cpp"
    "${MS_CONTROL_DIR}/src/scope/ScopeEngine.h"
    "${MS_CONTROL_DIR}/src/scope/ScopeGain.cpp"
    "${MS_CONTROL_DIR}/src/scope/ScopeGain.h"
    "${MS_CONTROL_DIR}/src/scope/ScopeHistogram.cpp"
    "${MS_CONTROL_DIR}/src/scope/ScopeHistogram.h"
    "${MS_CONTROL_DIR}/src/scope/ScopeHistory.cpp"
    "${MS_CONTROL_DIR}/src/scope/ScopeHistory.h"
    "${MS_CONTROL_DIR}/src/scope/ScopeParticles.cpp"
    "${MS_CONTROL_DIR}/src/scope/ScopeParticles.h"
    "${MS_CONTROL_DIR}/src/scope/ScopePlot.cpp"
    "${MS_CONTROL_DIR}/src/scope/ScopePlot.h"
    "${MS_CONTROL_DIR}/src/scope/ScopeProjection.cpp"
    "${MS_CONTROL_DIR}/src/scope/ScopeProjection.h"
    "${MS_CONTROL_DIR}/src/scope/ScopeSettings.h"
    "${MS_CONTROL_DIR}/src/scope/ScopeSettingsSection.cpp"
    "${MS_CONTROL_DIR}/src/scope/ScopeSettingsSection.h"
    "${MS_CONTROL_DIR}/src/scope/ScopeSpectralParticles.cpp"
    "${MS_CONTROL_DIR}/src/scope/ScopeSpectralParticles.h"
    "${MS_CONTROL_DIR}/src/scope/ScopeView.cpp"
    "${MS_CONTROL_DIR}/src/scope/ScopeView.h"
    "${MS_CONTROL_DIR}/src/BuildInfo.h.in"
    "${MS_CONTROL_DIR}/src/MSControlEditor.cpp"
    "${MS_CONTROL_DIR}/src/MSControlEditor.h"
    "${MS_CONTROL_DIR}/src/MSControlEditorLayout.cpp"
    "${MS_CONTROL_DIR}/src/MSControlEditorMenus.cpp"
    "${MS_CONTROL_DIR}/src/MSControlEditorScope.cpp"
    "${MS_CONTROL_DIR}/src/MSControlEditorWindows.cpp"
    "${MS_CONTROL_DIR}/src/MSControlGuide.cpp"
    "${MS_CONTROL_DIR}/src/MSControlGuide.h"
    "${MS_CONTROL_DIR}/src/MSControlProcessor.cpp"
    "${MS_CONTROL_DIR}/src/MSControlProcessor.h"
    "${MS_CONTROL_DIR}/src/Parameters.cpp"
    "${MS_CONTROL_DIR}/src/Parameters.h"
    "${MS_CONTROL_DIR}/src/SettingsPanel.cpp"
    "${MS_CONTROL_DIR}/src/SettingsPanel.h"
)

target_sources(MSControl PRIVATE ${MS_CONTROL_SOURCES})
target_include_directories(MSControl PUBLIC "${MS_CONTROL_DIR}/src" "${CPP_ROOT}" "${MS_CONTROL_GENERATED_DIR}")
target_compile_definitions(
    MSControl
    PUBLIC
        ${PLUGIN_PARTICLE_DEFINITIONS}
        JUCE_DISABLE_JUCE_VERSION_PRINTING=1
        JUCE_USE_CURL=0
        JUCE_VST3_CAN_REPLACE_VST2=0
        JUCE_WEB_BROWSER=0
        JUCE_WIN_PER_MONITOR_DPI_AWARE=1
)
if(IMAGE_CONTROL_HARDENING)
    if(APPLE)
        target_compile_definitions(
            MSControl
            PUBLIC
                _LIBCPP_HARDENING_MODE=$<IF:$<CONFIG:Debug>,_LIBCPP_HARDENING_MODE_EXTENSIVE,_LIBCPP_HARDENING_MODE_FAST>
        )
    elseif(MSVC)
        target_compile_definitions(MSControl PUBLIC _MSVC_STL_HARDENING=1)
    endif()
endif()
# The user guide that the plugin opens from its settings, built and checked by cargo xtask guides.
juce_add_binary_data(
    MSControlGuide
    HEADER_NAME MSControlGuideData.h
    NAMESPACE MSControlGuideData
    SOURCES "${REPOSITORY_ROOT}/docs/user-guide/html/MS-Control-User-Guide.html"
)

target_link_libraries(
    MSControl
    PRIVATE
        juce::juce_audio_processors
        juce::juce_audio_utils
        juce::juce_dsp
        ${PLUGIN_PARTICLE_LIBRARIES}
        PluginFonts
        MSControlGuide
    PUBLIC juce::juce_recommended_config_flags juce::juce_recommended_warning_flags
)

set(MS_CONTROL_COMPILED_SOURCES ${MS_CONTROL_SOURCES})
list(FILTER MS_CONTROL_COMPILED_SOURCES INCLUDE REGEX "\\.(cpp|mm)$")
set_source_files_properties(
    ${MS_CONTROL_COMPILED_SOURCES} TARGET_DIRECTORY MSControl PROPERTIES COMPILE_OPTIONS "${IMAGE_CONTROL_WARNINGS}"
)
plugin_particle_reference_counting(MSControl ${MS_CONTROL_COMPILED_SOURCES})

# Sign both bundles with Hardened Runtime after resource and moduleinfo generation, as for ImageControl.
if(APPLE)
    foreach(format_target MSControl_VST3 MSControl_AU)
        if(TARGET ${format_target})
            set_target_properties(
                ${format_target} PROPERTIES XCODE_ATTRIBUTE_CODE_SIGNING_ALLOWED NO
                                            XCODE_ATTRIBUTE_CODE_SIGNING_REQUIRED NO
            )
            add_custom_target(
                ${format_target}Sign ALL
                COMMAND /bin/bash "${REPOSITORY_ROOT}/common.sh" sign_mac_plugin_bundle
                        "$<TARGET_BUNDLE_DIR:${format_target}>"
                DEPENDS ${format_target}
                VERBATIM
            )
        endif()
    endforeach()
endif()

# The MSControl_pluginval target validates the VST3, when configured with -DAUDIOBATCH_PLUGINVAL=ON.
audiobatch_add_pluginval(MSControl)
