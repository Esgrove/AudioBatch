# The MS Control unit tests, included from the tests section of CMakeLists.txt,
# after GoogleTest and RapidCheck are available.

set(MS_CONTROL_TEST_SOURCES
    "${MS_CONTROL_DIR}/tests/AuditionTests.cpp"
    "${MS_CONTROL_DIR}/tests/BandTests.cpp"
    "${MS_CONTROL_DIR}/tests/EditorMenuTests.cpp"
    "${MS_CONTROL_DIR}/tests/EditorScaleTests.cpp"
    "${MS_CONTROL_DIR}/tests/EditorTests.cpp"
    "${MS_CONTROL_DIR}/tests/EditorWindowTests.cpp"
    "${MS_CONTROL_DIR}/tests/EditorTestSupport.h"
    "${MS_CONTROL_DIR}/tests/HostContractTests.cpp"
    "${MS_CONTROL_DIR}/tests/LinearPhaseTests.cpp"
    "${MS_CONTROL_DIR}/tests/MeterTests.cpp"
    "${MS_CONTROL_DIR}/tests/ParameterTests.cpp"
    "${MS_CONTROL_DIR}/tests/ProcessingTests.cpp"
    "${MS_CONTROL_DIR}/tests/RecoveryTests.cpp"
    "${MS_CONTROL_DIR}/tests/ScopeColourTests.cpp"
    "${MS_CONTROL_DIR}/tests/ScopeEditorTests.cpp"
    "${MS_CONTROL_DIR}/tests/ScopeHistogramTests.cpp"
    "${MS_CONTROL_DIR}/tests/ScopeHistoryTests.cpp"
    "${MS_CONTROL_DIR}/tests/ScopeParticleTests.cpp"
    "${MS_CONTROL_DIR}/tests/ScopePictureTests.cpp"
    "${MS_CONTROL_DIR}/tests/ScopeProjectionTests.cpp"
    "${MS_CONTROL_DIR}/tests/ScopeSpectralParticleTests.cpp"
    "${MS_CONTROL_DIR}/tests/ScopeTapTests.cpp"
    "${MS_CONTROL_DIR}/tests/SettingsTests.cpp"
    "${MS_CONTROL_DIR}/tests/StateFormatTests.cpp"
    "${MS_CONTROL_DIR}/tests/StateTests.cpp"
    "${MS_CONTROL_DIR}/tests/StripTests.cpp"
    "${MS_CONTROL_DIR}/tests/TestSignals.h"
    "${MS_CONTROL_DIR}/tests/TestMain.cpp"
    "${MS_CONTROL_DIR}/tests/UserGuideTests.cpp"
    "${PLUGIN_SHARED_DIR}/tests/ContextMenuTestSupport.h"
    "${PLUGIN_SHARED_DIR}/tests/DesktopTestSupport.h"
    "${PLUGIN_SHARED_DIR}/tests/PresetWorkflowTestSupport.h"
    "${PLUGIN_SHARED_DIR}/tests/SnapshotSupport.h"
    "${PLUGIN_SHARED_DIR}/tests/SystemErrorTestSupport.h"
    "${PLUGIN_SHARED_DIR}/tests/ThemeTestSupport.h"
    "${PLUGIN_SHARED_DIR}/tests/TooltipTestSupport.h"
    "${PLUGIN_SHARED_DIR}/tests/UserGuideTestSupport.h"
    ${PLUGIN_PARTICLE_PICTURE_SOURCES}
)
add_executable(MSControlTests ${MS_CONTROL_TEST_SOURCES})
target_link_libraries(
    MSControlTests
    PRIVATE
        MSControl
        ${PLUGIN_PARTICLE_LIBRARIES}
        GTest::gtest
        rapidcheck
        fmt::fmt
)
target_include_directories(MSControlTests PRIVATE "${MS_CONTROL_DIR}")
if(WIN32)
    # windows.h defines min and max macros that break std::min and std::max in the tests,
    # and its full form defines small, which breaks RapidCheck in the files that also pump native events.
    target_compile_definitions(MSControlTests PRIVATE NOMINMAX WIN32_LEAN_AND_MEAN)
endif()
set_source_files_properties(
    ${MS_CONTROL_TEST_SOURCES} TARGET_DIRECTORY MSControlTests PROPERTIES COMPILE_OPTIONS "${IMAGE_CONTROL_WARNINGS}"
)
# ImageControlTests compiles the same picture source in this directory, so the options set above apply to both targets.
plugin_particle_reference_counting(MSControlTests ${MS_CONTROL_TEST_SOURCES})
gtest_discover_tests(
    MSControlTests
    DISCOVERY_MODE
    PRE_TEST
    DISCOVERY_TIMEOUT
    60
    PROPERTIES
    TIMEOUT 180 LABELS unit
)
