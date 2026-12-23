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
