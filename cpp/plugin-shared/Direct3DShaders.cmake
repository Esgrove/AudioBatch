# Direct3D particle shaders
# Compiles the HLSL sources of the Direct3D particle backend to bytecode with fxc
# and embeds it as one generated header per entry point in the PluginDirect3DShaders target.

set(DIRECT3D_SHADER_DIR "${PLUGIN_SHARED_DIR}/ui/particles/direct3d/shaders")
set(DIRECT3D_SHADER_OUTPUT "${CMAKE_CURRENT_BINARY_DIR}/generated/direct3d")

# A developer prompt has fxc on PATH. The Visual Studio generator only knows the version of the Windows SDK.
find_program(
    FXC_EXECUTABLE fxc
    HINTS
        "$ENV{WindowsSdkVerBinPath}/x64"
        "$ENV{ProgramFiles\(x86\)}/Windows Kits/10/bin/${CMAKE_VS_WINDOWS_TARGET_PLATFORM_VERSION}/x64"
        "$ENV{ProgramFiles\(x86\)}/Windows Kits/10/bin/${CMAKE_SYSTEM_VERSION}/x64" REQUIRED
)

# Compiles one entry point into ParticleShaders/<header>.h, which defines its bytecode as an array.
function(
    add_direct3d_shader
    source
    profile
    entry
    header
    array
)
    set(output "${DIRECT3D_SHADER_OUTPUT}/ParticleShaders/${header}.h")
    add_custom_command(
        OUTPUT "${output}"
        COMMAND "${FXC_EXECUTABLE}" /nologo /WX /Ges /O3 /Qstrip_debug /Qstrip_reflect /T ${profile} /E ${entry} /Vn
                ${array} /Fh "${output}" "${DIRECT3D_SHADER_DIR}/${source}"
        MAIN_DEPENDENCY "${DIRECT3D_SHADER_DIR}/${source}"
        COMMENT "Compiling ${source} ${entry}"
        VERBATIM
    )
    set_property(GLOBAL APPEND PROPERTY DIRECT3D_SHADER_HEADERS "${output}")
endfunction()

file(MAKE_DIRECTORY "${DIRECT3D_SHADER_OUTPUT}/ParticleShaders")
add_direct3d_shader(
    Screen.hlsl
    vs_5_0
    screenVertex
    ScreenVertex
    SCREEN_VERTEX_SHADER
)
add_direct3d_shader(
    Screen.hlsl
    ps_5_0
    fadePixel
    FadePixel
    FADE_PIXEL_SHADER
)
add_direct3d_shader(
    Screen.hlsl
    ps_5_0
    copyPixel
    CopyPixel
    COPY_PIXEL_SHADER
)
add_direct3d_shader(
    Particle.hlsl
    vs_5_0
    particleVertex
    ParticleVertex
    PARTICLE_VERTEX_SHADER
)
add_direct3d_shader(
    Particle.hlsl
    ps_5_0
    particlePixel
    ParticlePixel
    PARTICLE_PIXEL_SHADER
)
add_direct3d_shader(
    Glow.hlsl
    ps_5_0
    downsamplePixel
    DownsamplePixel
    DOWNSAMPLE_PIXEL_SHADER
)
add_direct3d_shader(
    Glow.hlsl
    ps_5_0
    upsamplePixel
    UpsamplePixel
    UPSAMPLE_PIXEL_SHADER
)
add_direct3d_shader(
    Composite.hlsl
    ps_5_0
    compositeParticlesPixel
    CompositeParticlesPixel
    COMPOSITE_PARTICLES_PIXEL_SHADER
)
add_direct3d_shader(
    Composite.hlsl
    ps_5_0
    compositeSolidPixel
    CompositeSolidPixel
    COMPOSITE_SOLID_PIXEL_SHADER
)

get_property(direct3d_shader_headers GLOBAL PROPERTY DIRECT3D_SHADER_HEADERS)
# Generates the shader headers without compiling any C++, for clang-tidy.
add_custom_target(PluginParticleShaderHeaders DEPENDS ${direct3d_shader_headers})
add_library(PluginDirect3DShaders INTERFACE)
add_dependencies(PluginDirect3DShaders PluginParticleShaderHeaders)
target_include_directories(PluginDirect3DShaders SYSTEM INTERFACE "${DIRECT3D_SHADER_OUTPUT}")
