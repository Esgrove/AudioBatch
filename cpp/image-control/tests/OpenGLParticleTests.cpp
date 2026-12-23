/// Tests the OpenGL backend of the particle renderer:
/// which contexts it accepts, and the context that ImageControl's editor attaches.

#include "ImageControlEditor.h"
#include "ImageControlProcessor.h"
#include "plugin-shared/tests/DesktopTestSupport.h"
#include "plugin-shared/ui/DesktopOverlay.h"
#include "plugin-shared/ui/gl/OpenGLParticleRenderer.h"
#include "tests/ControlLayoutTestSupport.h"
#include "ui/SpatialSpectrogramView.h"

#include <gtest/gtest.h>

#include <juce_gui_basics/juce_gui_basics.h>
#include <juce_opengl/juce_opengl.h>

namespace esgrove::image_control::test
{
using plugin_shared::ParticleContextCapabilities;
using plugin_shared::supportsParticleRendering;

TEST(OpenGLParticles, RequiresDesktopOpenGl33WithShadersAndEveryEntryPoint)
{
    const ParticleContextCapabilities capable {
        .desktopOpenGL = true,
        .shadersAvailable = true,
        .majorVersion = 3,
        .minorVersion = 3,
        .requiredFunctionsLoaded = true,
    };
    EXPECT_TRUE(supportsParticleRendering(capable));
    EXPECT_TRUE(supportsParticleRendering({
        .desktopOpenGL = true,
        .shadersAvailable = true,
        .majorVersion = 4,
        .minorVersion = 1,
        .requiredFunctionsLoaded = true,
    }));

    // A legacy software context reports GL 1.1 without shaders and leaves the later entry points null.
    auto legacy = capable;
    legacy.shadersAvailable = false;
    legacy.majorVersion = 1;
    legacy.minorVersion = 1;
    legacy.requiredFunctionsLoaded = false;
    EXPECT_FALSE(supportsParticleRendering(legacy));

    auto noShaders = capable;
    noShaders.shadersAvailable = false;
    EXPECT_FALSE(supportsParticleRendering(noShaders));
    auto oldVersion = capable;
    oldVersion.minorVersion = 2;
    EXPECT_FALSE(supportsParticleRendering(oldVersion));
    auto missingFunctions = capable;
    missingFunctions.requiredFunctionsLoaded = false;
    EXPECT_FALSE(supportsParticleRendering(missingFunctions));
    auto embedded = capable;
    embedded.desktopOpenGL = false;
    EXPECT_FALSE(supportsParticleRendering(embedded));
}

/// The context requests a core profile on the component OPENGL_SURFACE names,
/// which on Windows is the spectrogram alone, so the editor's other components paint natively.
TEST(OpenGLParticles, CoreProfileRequested)
{
    ImageControlProcessor processor;
    ImageControlEditor editor(processor);
    plugin_shared::test::showOnDesktop(editor);
    editor.setVisible(true);
    auto* view = childOfType<SpatialSpectrogramView>(editor);
    ASSERT_NE(view, nullptr);
    const bool spectrogramSurface = plugin_shared::OPENGL_SURFACE == plugin_shared::OpenGLSurface::spectrogram;
    EXPECT_EQ(juce::OpenGLContext::getContextAttachedTo(editor) == nullptr, spectrogramSurface);
    EXPECT_EQ(juce::OpenGLContext::getContextAttachedTo(*view) == nullptr, !spectrogramSurface);
    const auto* context
        = juce::OpenGLContext::getContextAttachedTo(spectrogramSurface ? static_cast<juce::Component&>(*view) : editor);
    ASSERT_NE(context, nullptr);
    EXPECT_EQ(context->getPreferredAPI(), juce::OpenGLAPI::openGL);
    EXPECT_EQ(context->getPreferredVersion(), (juce::OpenGLVersion {4, 1}));
    EXPECT_EQ(context->getPreferredProfile(), juce::OpenGLProfile::core);
}
}  // namespace esgrove::image_control::test
