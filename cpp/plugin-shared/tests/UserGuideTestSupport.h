/// Shares the checks of the embedded user guides between the tests of both plugins.

#pragma once

#include "plugin-shared/ui/UserGuide.h"

#include <gtest/gtest.h>

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_core/juce_core.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <functional>
#include <vector>

namespace esgrove::plugin_shared::test
{
/// Returns the text of a guide with the characters that HTML escapes.
inline juce::String guideText(const UserGuide& guide)
{
    return juce::String::fromUTF8(guide.page.data(), static_cast<int>(guide.page.size())).replace("&amp;", "&");
}

/// Expects the guide to name every parameter, without the band that starts the name, such as "Band 2: ".
inline void expectGuideNamesParameters(const UserGuide& guide, const juce::AudioProcessor& processor)
{
    const auto text = guideText(guide);
    ASSERT_FALSE(processor.getParameters().isEmpty());
    for (const auto* parameter : processor.getParameters()) {
        const auto name = parameter->getName(100).fromLastOccurrenceOf(": ", false, false);
        EXPECT_TRUE(text.containsIgnoreCase(name)) << name;
    }
}

/// Expects the guide to name every label, toggle, and option that shows below a component, in any case.
/// Options that are numbers are left out, because the guide gives their range.
inline void expectGuideNamesControls(const UserGuide& guide, const juce::Component& component)
{
    const auto text = guideText(guide);
    std::vector<std::reference_wrapper<const juce::Component>> pending {component};
    while (!pending.empty()) {
        const juce::Component& current = pending.back();
        pending.pop_back();
        juce::String name;
        if (const auto* label = dynamic_cast<const juce::Label*>(&current)) {
            name = label->getText();
        } else if (const auto* toggle = dynamic_cast<const juce::ToggleButton*>(&current)) {
            name = toggle->getButtonText();
        }
        if (!name.containsAnyOf("0123456789")) {
            EXPECT_TRUE(text.containsIgnoreCase(name)) << name;
        }
        for (const auto* child : current.getChildren()) {
            if (child->isVisible()) {
                pending.emplace_back(*child);
            }
        }
    }
}

/// Expects the guide to be written whole below a new directory, and an earlier copy to be replaced.
inline void expectGuideWrites(const UserGuide& guide, const juce::String& fileName)
{
    const juce::TemporaryFile root("user-guide");
    const auto& directory = root.getFile();
    const auto expected = directory.getChildFile(fileName);
    ASSERT_TRUE(directory.createDirectory().wasOk());
    ASSERT_TRUE(expected.replaceWithText("earlier"));
    const auto written = writeUserGuide(guide, directory).value_or(juce::File());
    ASSERT_EQ(written.getFullPathName(), expected.getFullPathName());
    EXPECT_EQ(written.loadFileAsString().replace("&amp;", "&"), guideText(guide));
    EXPECT_FALSE(writeUserGuide(guide, expected).has_value()) << "A file is no directory";
    EXPECT_TRUE(directory.deleteRecursively());
}
}  // namespace esgrove::plugin_shared::test
