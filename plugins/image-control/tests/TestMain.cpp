/// Runs the ImageControl unit tests with GoogleTest inside an initialised JUCE environment,
/// so tests can create processors, value trees, and threads.

#include "shared/ui/ThemePreference.h"

#include <gtest/gtest.h>

#include <juce_core/juce_core.h>
#include <juce_events/juce_events.h>

/// Initialises JUCE, then runs every registered test.
int main(int argc, char** argv)
{
    const juce::ScopedJuceInitialiser_GUI juce;
    // Editors under test keep the theme in the process, so the user's preference file is neither read nor written.
    esgrove::plugin_shared::ThemePreference::setSharedFile(juce::File());
    testing::InitGoogleTest(&argc, argv);
    return RUN_ALL_TESTS();
}
