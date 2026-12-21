/// Runs the MS Control unit tests with GoogleTest inside an initialised JUCE environment,
/// so tests can create processors, value trees, and editors.
/// With `--snapshots <directory>` it writes pictures of the editor instead, for looking at a design by eye.

#include "MSControlEditor.h"
#include "MSControlProcessor.h"
#include "Parameters.h"
#include "shared/tests/SnapshotSupport.h"
#include "shared/tests/ThemeTestSupport.h"
#include "shared/ui/Theme.h"
#include "shared/ui/ThemePreference.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>
#include <juce_events/juce_events.h>

#include <cstddef>
#include <span>

namespace esgrove::ms_control::test
{
namespace
{
/// Writes the editor for every band count in both themes, and returns whether all were written.
bool writeSnapshots(const juce::File& directory)
{
    bool written = true;
    for (const auto theme : {plugin_shared::Theme::dark, plugin_shared::Theme::light}) {
        const plugin_shared::test::ScopedTheme scoped(theme);
        const juce::String suffix = theme == plugin_shared::Theme::dark ? "-dark" : "-light";
        MSControlProcessor processor;
        // The plain value of the band count choice is its index, one less than the number of bands.
        for (const int bands : {1, 2, 3}) {
            auto* bandCount = processor.getParameters().getParameter(BAND_COUNT_ID);
            bandCount->setValueNotifyingHost(bandCount->convertTo0to1(static_cast<float>(bands - 1)));
            MSControlEditor editor(processor);
            editor.refresh();
            const auto name = "ms-control-editor-" + juce::String(bands) + (bands == 1 ? "-band" : "-bands") + suffix;
            written = plugin_shared::test::writeSnapshot(editor, directory, name) && written;
        }
    }
    return written;
}
}  // namespace
}  // namespace esgrove::ms_control::test

/// Initialises JUCE, then writes the snapshots when asked to, and otherwise runs every registered test.
int main(int argc, char** argv)
{
    const juce::ScopedJuceInitialiser_GUI juce;
    // Editors under test keep the theme in the process, so the user's preference file is neither read nor written.
    esgrove::plugin_shared::ThemePreference::setSharedFile(juce::File());
    const std::span arguments(argv, static_cast<std::size_t>(argc));
    if (const auto exitCode
        = esgrove::plugin_shared::test::runSnapshotMode(arguments, esgrove::ms_control::test::writeSnapshots))
    {
        return *exitCode;
    }
    testing::InitGoogleTest(&argc, argv);
    return RUN_ALL_TESTS();
}
