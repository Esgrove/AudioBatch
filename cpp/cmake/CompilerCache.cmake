# Compiler output that ccache can store, shared by the application, the plugins, and the test plugin.
# Include it after project() and before any targets are created, so it also covers JUCE and the fetched dependencies.

# ccache rejects /Zi, because it writes the debug information of every file to one shared program database.
# Embedding it in the object files, as /Z7 does, keeps each compilation self-contained.
# The linker still writes the same program database for debuggers.
if(NOT DEFINED CMAKE_MSVC_DEBUG_INFORMATION_FORMAT)
    set(CMAKE_MSVC_DEBUG_INFORMATION_FORMAT "$<$<CONFIG:Debug,RelWithDebInfo>:Embedded>")
endif()
# JUCE requires an older CMake version, and adds /Zi itself unless this policy is new there.
set(CMAKE_POLICY_DEFAULT_CMP0141 NEW)

# Only Ninja and Makefile generators run a compiler launcher.
# Xcode and Visual Studio need a special setup that is not worth its complexity here.
if(CMAKE_GENERATOR MATCHES "Ninja|Unix Makefiles" AND NOT CMAKE_CXX_COMPILER_LAUNCHER)
    find_program(CCACHE_PROGRAM ccache)
    if(CCACHE_PROGRAM)
        # Paths relative to the repository root and an ignored working directory let every worktree
        # and build directory share the objects.
        # Debug information can then name the worktree that compiled a file first.
        # Set CCACHE_DISABLE=1 for a build where that matters.
        cmake_path(SET ccache_base_dir NORMALIZE "${CMAKE_CURRENT_LIST_DIR}/../..")
        string(REGEX REPLACE "/$" "" ccache_base_dir "${ccache_base_dir}")
        set(CMAKE_C_COMPILER_LAUNCHER "${CCACHE_PROGRAM}" "base_dir=${ccache_base_dir}" "hash_dir=false")
        set(CMAKE_CXX_COMPILER_LAUNCHER ${CMAKE_C_COMPILER_LAUNCHER})
        # JUCE builds its juceaide tool during configuration and passes on only the first launcher argument.
        set(ENV{CCACHE_BASEDIR} "${ccache_base_dir}")
        set(ENV{CCACHE_NOHASHDIR} 1)
        message(STATUS "Using ccache: ${CCACHE_PROGRAM}")
    endif()
endif()
