# Particle backend
# Selects the graphics API that draws the particles of ImageControl's spectrogram and MS Control's stereo scope,
# Direct3D 11 on Windows and Metal on macOS.
# It sets the sources, libraries, definitions, tests, and benchmark of the backend for every target
# that compiles the renderer.

# The renderer, its queue, and its render thread, which no backend changes.
# They are listed apart from the shared sources, because the render benchmark compiles them without the editors.
set(PLUGIN_PARTICLE_SOURCES
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticleBenchmark.h"
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticleLook.h"
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticlePresenter.h"
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticleQueue.cpp"
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticleQueue.h"
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticleRenderer.cpp"
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticleRenderer.h"
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticleRenderThread.cpp"
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticleRenderThread.h"
)
# Test libraries of the backend, if it has any.
set(PLUGIN_PARTICLE_TEST_LIBRARIES)

if(APPLE)
    enable_language(OBJCXX)
    set(CMAKE_OBJCXX_STANDARD ${CMAKE_CXX_STANDARD})
    set(CMAKE_OBJCXX_STANDARD_REQUIRED ON)
    set(CMAKE_OBJCXX_EXTENSIONS OFF)

    set(PLUGIN_METAL_DIR "${PLUGIN_SHARED_DIR}/ui/particles/metal")
    set(PLUGIN_METAL_LIBRARY "${CMAKE_CURRENT_BINARY_DIR}/metal/particles.metallib")
    # Xcode installs the Metal compiler as a separate component: xcodebuild -downloadComponent MetalToolchain
    add_custom_command(
        OUTPUT "${PLUGIN_METAL_LIBRARY}"
        COMMAND "${CMAKE_COMMAND}" -E make_directory "${CMAKE_CURRENT_BINARY_DIR}/metal"
        COMMAND
            xcrun -sdk macosx metal -mmacosx-version-min=${CMAKE_OSX_DEPLOYMENT_TARGET} -Wall -Wextra -Werror
            # The inputs share the nested namespaces of the C++ code, which Metal 3 accepts as an extension.
            -Wno-c++17-extensions -o "${PLUGIN_METAL_LIBRARY}" "${PLUGIN_METAL_DIR}/particles.metal"
        DEPENDS "${PLUGIN_METAL_DIR}/particles.metal" "${PLUGIN_METAL_DIR}/ParticleShaderInputs.h"
        COMMENT "Compiling the Metal particle shaders"
        VERBATIM
    )
    juce_add_binary_data(
        PluginMetalShaders
        HEADER_NAME PluginMetalShadersData.h
        NAMESPACE PluginMetalShadersData
        SOURCES "${PLUGIN_METAL_LIBRARY}"
    )
    # Generates the shader header without compiling any C++, for clang-tidy.
    add_custom_target(
        PluginParticleShaderHeaders
        DEPENDS
            "${CMAKE_CURRENT_BINARY_DIR}/juce_binarydata_PluginMetalShaders/JuceLibraryCode/PluginMetalShadersData.h"
    )
    list(
        APPEND
        PLUGIN_PARTICLE_SOURCES
        "${PLUGIN_METAL_DIR}/MetalParticlePasses.h"
        "${PLUGIN_METAL_DIR}/MetalParticlePasses.mm"
        "${PLUGIN_METAL_DIR}/MetalParticlePresenter.mm"
        "${PLUGIN_METAL_DIR}/ParticleShaderInputs.h"
    )
    set(PLUGIN_PARTICLE_BENCHMARK_SOURCES "${PLUGIN_METAL_DIR}/MetalParticleBenchmark.mm")
    set(PLUGIN_PARTICLE_DEFINITIONS PLUGIN_PARTICLES_METAL=1)
    set(PLUGIN_PARTICLE_LIBRARIES
        PluginMetalShaders
        "-framework AppKit"
        "-framework Metal"
        "-framework QuartzCore"
    )
    set(PLUGIN_PARTICLE_PICTURE_SOURCES "${PLUGIN_SHARED_DIR}/tests/MetalParticlePicture.mm"
        "${PLUGIN_SHARED_DIR}/tests/ParticlePictureSupport.h"
    )
    set(PLUGIN_PARTICLE_TEST_SOURCES
        ${PLUGIN_PARTICLE_PICTURE_SOURCES}
        "${IMAGE_CONTROL_DIR}/tests/ParticlePictureTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ParticlePresenterTests.cpp"
    )
elseif(WIN32)
    include("${PLUGIN_SHARED_DIR}/Direct3DShaders.cmake")
    list(
        APPEND
        PLUGIN_PARTICLE_SOURCES
        "${PLUGIN_SHARED_DIR}/ui/particles/direct3d/Direct3DParticlePasses.cpp"
        "${PLUGIN_SHARED_DIR}/ui/particles/direct3d/Direct3DParticlePasses.h"
        "${PLUGIN_SHARED_DIR}/ui/particles/direct3d/Direct3DParticlePresenter.cpp"
        "${PLUGIN_SHARED_DIR}/ui/particles/direct3d/Direct3DParticlePresenter.h"
        "${PLUGIN_SHARED_DIR}/ui/particles/direct3d/Direct3DParticleTimer.cpp"
        "${PLUGIN_SHARED_DIR}/ui/particles/direct3d/Direct3DParticleTimer.h"
        "${PLUGIN_SHARED_DIR}/ui/particles/direct3d/Direct3DSupport.h"
    )
    set(PLUGIN_PARTICLE_BENCHMARK_SOURCES "${PLUGIN_SHARED_DIR}/ui/particles/direct3d/Direct3DParticleBenchmark.cpp")
    set(PLUGIN_PARTICLE_DEFINITIONS PLUGIN_PARTICLES_DIRECT3D=1)
    set(PLUGIN_PARTICLE_LIBRARIES PluginDirect3DShaders d3d11 dxgi)
    set(PLUGIN_PARTICLE_PICTURE_SOURCES "${PLUGIN_SHARED_DIR}/tests/Direct3DParticlePicture.cpp"
        "${PLUGIN_SHARED_DIR}/tests/ParticlePictureSupport.h"
    )
    set(PLUGIN_PARTICLE_TEST_SOURCES "${IMAGE_CONTROL_DIR}/tests/Direct3DParticleTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/Direct3DPresenterTests.cpp"
    )
    # The interface ids of the debug layer.
    set(PLUGIN_PARTICLE_TEST_LIBRARIES dxguid)
else()
    message(FATAL_ERROR "The particle renderer supports only macOS and Windows")
endif()

# JUCE draws the editors on the GPU with its own Metal renderer, whose window can show the particles behind it.
# The setting is here because the picture needs it in every target that shows an editor.
if(APPLE)
    list(APPEND PLUGIN_PARTICLE_DEFINITIONS JUCE_METAL_RENDERER=1)
endif()

# Turns on automatic reference counting for the backend's own Objective-C++ sources in a target.
# JUCE compiles its modules into the same target, and those manage their references by hand.
# Call it after setting the warnings of the sources, which replaces their options.
function(plugin_particle_reference_counting target)
    set(sources ${ARGN})
    list(FILTER sources INCLUDE REGEX "\\.mm$")
    if(sources)
        set_property(
            SOURCE ${sources} TARGET_DIRECTORY ${target}
            APPEND
            PROPERTY COMPILE_OPTIONS -fobjc-arc
        )
    endif()
endfunction()
