/// Tests that the embedded user guide of ImageControl describes its controls and can be written to a file.

#include "ImageControlGuide.h"
#include "ImageControlProcessor.h"
#include "plugin-shared/tests/UserGuideTestSupport.h"
#include "ui/SettingsPanel.h"

#include <gtest/gtest.h>

namespace esgrove::image_control
{
/// The guide names every parameter of the plugin, so a new control needs its description.
TEST(UserGuide, NamesEveryParameter)
{
    const ImageControlProcessor processor;
    plugin_shared::test::expectGuideNamesParameters(userGuide(), processor);
}

/// The guide names every setting and its options as Settings labels them.
TEST(UserGuide, NamesEverySetting)
{
    ImageControlProcessor processor;
    const SettingsPanel panel(processor.getParameters(), processor.getHistory(), processor.getEditorState());
    plugin_shared::test::expectGuideNamesControls(userGuide(), panel);
}

/// The page is written under the name and version of the plugin.
TEST(UserGuide, WritesThePage)
{
    const auto guide = userGuide();
    plugin_shared::test::expectGuideWrites(guide, "ImageControl-User-Guide-" + guide.version + ".html");
}
}  // namespace esgrove::image_control
