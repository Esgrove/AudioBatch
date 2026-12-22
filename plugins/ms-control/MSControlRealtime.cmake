# The MS Control RealtimeSanitizer callback scenarios, included from the realtime sanitizer section of CMakeLists.txt,
# after ImageControl's scenarios, which define IMAGE_CONTROL_UV_EXECUTABLE.
# Every direct scenario runs in its own process through the shared bounded runner.

add_executable(MSControlRealtimeTests "${MS_CONTROL_DIR}/tests/RealtimeTests.cpp")
target_link_libraries(MSControlRealtimeTests PRIVATE MSControl fmt::fmt)
target_link_options(MSControlRealtimeTests PRIVATE -fsanitize=realtime)
set_source_files_properties(
    "${MS_CONTROL_DIR}/tests/RealtimeTests.cpp" TARGET_DIRECTORY MSControlRealtimeTests
    PROPERTIES COMPILE_OPTIONS "${IMAGE_CONTROL_WARNINGS}"
)

foreach(
    kind IN
    ITEMS
        neutral
        active
        transitions
        scope
        linear-neutral
        linear-active
        linear-transitions
        linear-scope
)
    foreach(layout IN ITEMS mono stereo mono-to-stereo)
        set(case_name "direct-${kind}-${layout}")
        add_test(
            NAME MSControlRealtime.${case_name}
            COMMAND
                "${IMAGE_CONTROL_UV_EXECUTABLE}" run --script
                "${CMAKE_CURRENT_SOURCE_DIR}/../tests/realtime_sanitizer.py" --executable
                "$<TARGET_FILE:MSControlRealtimeTests>" --case "${case_name}" --artifacts
                "${CMAKE_CURRENT_BINARY_DIR}/realtime-artifacts/ms-control" --require-output
                "^MS Control RTSan scenario completed: ${case_name}$"
        )
        set_tests_properties(MSControlRealtime.${case_name} PROPERTIES LABELS "realtime;realtime-clean" TIMEOUT 45)
    endforeach()
endforeach()
