/// Implements BuildInfoButton: the line it shows, copying it, and the short confirmation.

#include "plugin-shared/ui/BuildInfoButton.h"

#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/SettingsControls.h"
#include "plugin-shared/ui/ThemePreference.h"

namespace esgrove::plugin_shared
{
namespace
{
/// Height of the text.
constexpr float FONT_HEIGHT {12.0F};
/// Time the confirmation stays, in milliseconds.
constexpr int CONFIRMATION_MILLISECONDS {1500};

/// Joins the version, build date, and commit into one compact line.
juce::String buildInfoText(const juce::String& version, const juce::String& buildDate, const juce::String& commit)
{
    const juce::String separator {juce::CharPointer_UTF8(" \xc2\xb7 ")};
    return "Version " + version + separator + buildDate + separator + commit;
}
}  // namespace

/// Shows the build information of a plugin and copies it with the plugin's name.
BuildInfoButton::BuildInfoButton(
    const juce::String& pluginName,
    const juce::String& version,
    const juce::String& buildDate,
    const juce::String& commit
) :
    juce::Button("buildInfo"),
    copyText(juce::SystemClipboard::copyTextToClipboard),
    text(buildInfoText(version, buildDate, commit)),
    copiedText(pluginName + " " + text)
{
    identifySettingsControl(*this, "buildInfo", "Copy the version, build date, and commit");
    setDescription(text);
    setTooltip("Copy the version, build date, and commit, such as for a bug report.");
    setMouseCursor(juce::MouseCursor::PointingHandCursor);
}

/// Returns the font of the line.
juce::Font BuildInfoButton::getFont() const
{
    return textFont(FONT_HEIGHT);
}

/// Returns the shown text: the build information, or the confirmation right after it was copied.
juce::String BuildInfoButton::getText() const
{
    return isTimerRunning() ? "Copied" : text;
}

/// Copies the line and confirms it.
void BuildInfoButton::clicked()
{
    copyText(copiedText);
    startTimer(CONFIRMATION_MILLISECONDS);
    repaint();
}

/// Paints the line in secondary text, brighter under the pointer to show that it can be clicked.
void BuildInfoButton::paintButton(juce::Graphics& graphics, const bool highlighted, const bool /*down*/)
{
    const auto& palette = activePalette();
    graphics.setColour(juce::Colour(highlighted || isTimerRunning() ? palette.text : palette.textSecondary));
    graphics.setFont(getFont());
    graphics.drawText(getText(), getLocalBounds(), juce::Justification::centredLeft);
}

/// Shows the build information again.
void BuildInfoButton::timerCallback()
{
    stopTimer();
    repaint();
}
}  // namespace esgrove::plugin_shared
