# The C++ projects of the repository
# CPP_PROJECT selects the one that a build directory builds, because their global compiler flags differ:
#  - app: the AudioBatch application and CLI, with the test plugin when tests are enabled
#  - plugins: ImageControl and MS Control
#  - test-plugin: the AudioBatch Test MS VST3 on its own, for the Rust tests

cmake_minimum_required(VERSION 4.2)

set(CPP_PROJECT "app" CACHE STRING "Project to build: app, plugins, or test-plugin")
set_property(CACHE CPP_PROJECT PROPERTY STRINGS app plugins test-plugin)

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

project("CppProjects" LANGUAGES CXX C)

# Directories that the projects share, such as the JUCE submodule in CPP_ROOT and the assets in REPOSITORY_ROOT.
set(CPP_ROOT "${CMAKE_CURRENT_SOURCE_DIR}")
cmake_path(GET CPP_ROOT PARENT_PATH REPOSITORY_ROOT)

# CTest only finds the tests of a subdirectory when the top directory enables testing too.
enable_testing()

if(CPP_PROJECT STREQUAL "app")
    add_subdirectory(audiobatch)
elseif(CPP_PROJECT STREQUAL "plugins")
    # The ImageControl project also builds MS Control.
    add_subdirectory(image-control)
elseif(CPP_PROJECT STREQUAL "test-plugin")
    add_subdirectory(test-plugin)
else()
    message(FATAL_ERROR "Unknown CPP_PROJECT ${CPP_PROJECT}, expected app, plugins, or test-plugin")
endif()
