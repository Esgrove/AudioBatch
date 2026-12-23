# Particle backend
# Selects the graphics API that draws the particles of ImageControl's spectrogram and MS Control's stereo scope.
# It sets the sources, libraries, definitions, and tests of the backend for every target that compiles the renderer.

set(PLUGIN_PARTICLE_BACKEND "opengl" CACHE STRING "Graphics API of the particle renderer: opengl")
set_property(CACHE PLUGIN_PARTICLE_BACKEND PROPERTY STRINGS opengl)

# The renderer and its queue, which no backend changes.
# They are listed apart from the shared sources, because the render benchmark compiles them without the editors.
set(PLUGIN_PARTICLE_SOURCES
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticleBenchmark.h"
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticleLook.h"
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticlePresenter.h"
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticleQueue.cpp"
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticleQueue.h"
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticleRenderer.cpp"
    "${PLUGIN_SHARED_DIR}/ui/particles/ParticleRenderer.h"
)

if(PLUGIN_PARTICLE_BACKEND STREQUAL "opengl")
    # The GLSL sources, embedded in every target that compiles the renderer.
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
    list(
        APPEND
        PLUGIN_PARTICLE_SOURCES
        "${PLUGIN_SHARED_DIR}/ui/gl/OpenGLParticlePresenter.cpp"
        "${PLUGIN_SHARED_DIR}/ui/gl/OpenGLParticleRenderer.cpp"
        "${PLUGIN_SHARED_DIR}/ui/gl/OpenGLParticleRenderer.h"
        "${PLUGIN_SHARED_DIR}/ui/gl/OpenGLParticleTargets.cpp"
        "${PLUGIN_SHARED_DIR}/ui/gl/OpenGLParticleTargets.h"
    )
    set(PLUGIN_PARTICLE_DEFINITIONS PLUGIN_PARTICLES_OPENGL=1)
    set(PLUGIN_PARTICLE_LIBRARIES juce::juce_opengl PluginShaders)
    set(PLUGIN_PARTICLE_TEST_SOURCES "${IMAGE_CONTROL_DIR}/tests/OpenGLParticleTests.cpp"
        "${IMAGE_CONTROL_DIR}/tests/ShaderSourceTests.cpp"
    )
else()
    message(FATAL_ERROR "Unknown PLUGIN_PARTICLE_BACKEND '${PLUGIN_PARTICLE_BACKEND}'")
endif()

# The Metal passes, which draw into any texture. The tests compare their picture with independent expectations.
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
    list(
        APPEND
        PLUGIN_PARTICLE_TEST_SOURCES
        "${PLUGIN_METAL_DIR}/MetalParticlePasses.h"
        "${PLUGIN_METAL_DIR}/MetalParticlePasses.mm"
        "${PLUGIN_METAL_DIR}/ParticleShaderInputs.h"
        "${PLUGIN_SHARED_DIR}/tests/MetalParticlePicture.mm"
        "${PLUGIN_SHARED_DIR}/tests/ParticlePictureSupport.h"
        "${IMAGE_CONTROL_DIR}/tests/ParticlePictureTests.cpp"
    )
    set(PLUGIN_PARTICLE_ARC_SOURCES "${PLUGIN_METAL_DIR}/MetalParticlePasses.mm"
        "${PLUGIN_SHARED_DIR}/tests/MetalParticlePicture.mm"
    )
    set(PLUGIN_PARTICLE_TEST_LIBRARIES PluginMetalShaders "-framework Metal")
endif()
