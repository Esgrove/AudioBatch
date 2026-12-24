/// Declares BuildInfoButton, the footer of both plugins' settings that shows the version,
/// build date, and commit, and copies them for a bug report.

#pragma once

#include <juce_events/juce_events.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <functional>

namespace esgrove::plugin_shared
{
/// One line of secondary text that a click or the keyboard copies.
/// It shows for a moment that the line was copied.
class BuildInfoButton final : public juce::Button, private juce::Timer
{
public:
    BuildInfoButton(
        const juce::String& pluginName,
        const juce::String& version,
        const juce::String& buildDate,
        const juce::String& commit
    );

    [[nodiscard]] static juce::Font getFont();

    [[nodiscard]] juce::String getText() const;

    /// Receives the copied line, the system clipboard unless a test replaces it.
    std::function<void(const juce::String& text)> copyText;

protected:
    void clicked() override;
    void paintButton(juce::Graphics& graphics, bool highlighted, bool down) override;

private:
    void timerCallback() override;

    /// Shown line, such as "Version 1.0.2 · 2026-12-19 · 1a2b3c4d".
    const juce::String text;
    /// Copied line, which starts with the name of the plugin.
    const juce::String copiedText;
};
}  // namespace esgrove::plugin_shared
