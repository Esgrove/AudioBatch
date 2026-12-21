/// Declares MSControlEditor, MS Control's compact editor,
/// with its header of history, comparison, and preset controls, the Mid/Side controls,
/// the band count with the crossover Phase and Slope, the band trims,
/// the Listen choice, and the output meters, all drawn by the CPU with JUCE graphics.

#pragma once

#include "Parameters.h"
#include "shared/ui/ControlSlider.h"
#include "shared/ui/CorrelationMeter.h"
#include "shared/ui/HistoryAttachments.h"
#include "shared/ui/PeakMeter.h"
#include "shared/ui/PluginLookAndFeel.h"
#include "shared/ui/ProcessingToolbar.h"
#include "shared/ui/RadioChoice.h"
#include "shared/ui/ThemePreference.h"
#include "shared/ui/TooltipOverlay.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <memory>

namespace esgrove::ms_control
{
class MSControlProcessor;

/// Default width of the editor content in logical pixels.
constexpr int EDITOR_DEFAULT_WIDTH {800};
/// Default height of the editor content in logical pixels.
constexpr int EDITOR_DEFAULT_HEIGHT {380};
/// Smallest content width, which keeps the header, the controls, and three band rows readable.
constexpr int EDITOR_MIN_WIDTH {740};
/// Smallest content height, which fits three band rows below the main controls.
constexpr int EDITOR_MIN_HEIGHT {340};
/// Largest content width in logical pixels.
constexpr int EDITOR_MAX_WIDTH {1600};
/// Largest content height in logical pixels.
constexpr int EDITOR_MAX_HEIGHT {720};
/// Opacity of controls that have no effect in the current layout or settings.
constexpr float DIMMED_ALPHA {0.4F};
/// Component property set on dimmed controls, so tests and accessibility checks need no pixel reads.
constexpr auto DIMMED_PROPERTY {"dimmed"};

/// One parameter slider and the attachment that binds it to its parameter and records local edits.
struct ParameterSlider final {
    /// The slider, owned by the editor.
    plugin_shared::ControlSlider slider;
    /// Binds the slider to its parameter. Declared after the slider, so it detaches first.
    std::unique_ptr<plugin_shared::HistorySliderAttachment> attachment;
};

/// One parameter slider with the caption shown above it.
struct CaptionedSlider final {
    /// Caption above the slider, such as "Mid".
    juce::Label caption;
    /// The slider and its attachment.
    ParameterSlider control;
};

/// One switch parameter shown as a toggling text button.
struct ParameterToggle final {
    /// The button, which toggles its state when clicked.
    juce::TextButton button;
    /// Binds the button to its parameter. Declared after the button, so it detaches first.
    std::unique_ptr<plugin_shared::HistoryButtonAttachment> attachment;
};

/// One choice parameter shown as a row of radio buttons.
struct ParameterChoice final {
    explicit ParameterChoice(const juce::StringArray& options);

    /// The radio buttons, one per choice.
    plugin_shared::RadioChoice choice;
    /// Binds the choice to its parameter. Declared after the choice, so it detaches first.
    std::unique_ptr<plugin_shared::HistoryChoiceAttachment> attachment;
};

/// The trims of one band, in a row below the band count.
struct BandTrimRow final {
    /// Name of the band, such as "Low", which depends on the band count.
    juce::Label name;
    /// Mid trim of the band.
    ParameterSlider mid;
    /// Side trim of the band.
    ParameterSlider side;
    /// Width trim of the band.
    ParameterSlider width;
};

[[nodiscard]] juce::String widthReadoutText(float width);

/// MS Control's editor.
/// All controls live in one content component in logical pixels, which the editor scales by the chosen editor scale,
/// independently of the host's display scaling. The scale and the content size live in the editor state.
/// A VBlankAttachment refreshes the toolbar, the history buttons, the band rows, the dimmed controls, and the meters.
/// Runs on the message thread. The processor outlives the editor.
class MSControlEditor final :
    public juce::AudioProcessorEditor,
    private juce::ValueTree::Listener,
    private plugin_shared::ThemeListener
{
public:
    explicit MSControlEditor(MSControlProcessor& owner);

    ~MSControlEditor() override;

    MSControlEditor(const MSControlEditor&) = delete;
    MSControlEditor(MSControlEditor&&) = delete;
    MSControlEditor& operator=(const MSControlEditor&) = delete;
    MSControlEditor& operator=(MSControlEditor&&) = delete;

    [[nodiscard]] juce::Component& getContent() noexcept;
    [[nodiscard]] plugin_shared::TooltipOverlay& getTooltips() noexcept;
    [[nodiscard]] juce::PopupMenu settingsMenu() const;
    [[nodiscard]] int editorScale() const noexcept;
    [[nodiscard]] int shownBandCount() const noexcept;
    void refresh();
    void applyTheme();
    void setEditorScale(int percent);
    void updateMeters(double elapsedSeconds);

    bool keyPressed(const juce::KeyPress& key) override;
    void paint(juce::Graphics& graphics) override;
    void resized() override;

private:
    [[nodiscard]] std::array<float, CROSSOVER_COUNT> appliedCrossovers() const;
    [[nodiscard]] int parameterBandCount() const;
    void configureControls();
    void layoutBands(juce::Rectangle<int> area);
    void layoutContent();
    void layoutFooter(juce::Rectangle<int> area);
    void layoutHeader(juce::Rectangle<int> area);
    void layoutMainControls(juce::Rectangle<int> area);
    void applyEditorState();
    void applyMeterRange();
    void openSettings();
    void refreshFrame(double timestampSeconds);
    void toggleBypass();
    void updateBands();
    void updateCrossoverText();
    void updateDimming();
    void updateHistoryButtons();

    void valueTreePropertyChanged(juce::ValueTree& tree, const juce::Identifier& property) override;

    void themeChanged() override;

    /// The processor, which outlives the editor.
    MSControlProcessor& msControlProcessor;
    /// The theme preference of this loaded plugin, which every editor of it shares.
    /// Declared before the look and feel, so the first editor creates its look and feel with the saved theme.
    juce::SharedResourcePointer<plugin_shared::ThemePreference> themePreference;
    /// Colours and fonts of every control. Declared before the controls, so it outlives them.
    plugin_shared::PluginLookAndFeel lookAndFeel;
    /// Holds every control in logical pixels.
    juce::Component content;
    /// The processor's editor settings, shared with the processor and used on the message thread only.
    juce::ValueTree editorState;

    /// Product name at the start of the header.
    juce::Label titleLabel;
    /// Undoes the last local edit.
    juce::TextButton undoButton {"Undo"};
    /// Redoes the last undone local edit.
    juce::TextButton redoButton {"Redo"};
    /// A/B comparison and the preset library.
    plugin_shared::ProcessingToolbar toolbar;
    /// Opens the Settings menu with the editor scale.
    juce::TextButton settingsButton {"Settings"};
    /// Host bypass, at the end of the header.
    ParameterToggle bypass;

    /// Mid source trim.
    CaptionedSlider mid;
    /// Side source trim.
    CaptionedSlider side;
    /// Global Width.
    CaptionedSlider width;
    /// Recover, beneath Width.
    CaptionedSlider recover;
    /// Pan, with its law beside its caption.
    CaptionedSlider pan;
    /// Output gain.
    CaptionedSlider output;
    /// Pan law, Transfer or Balance.
    ParameterChoice panLaw {{"Transfer", "Balance"}};
    /// Swap of the input channels.
    ParameterToggle swap;
    /// Polarity inversion of the left input.
    ParameterToggle invertLeft;
    /// Polarity inversion of the right input.
    ParameterToggle invertRight;

    /// Caption of the band count.
    juce::Label bandsCaption;
    /// Number of bands.
    ParameterChoice bandCount {{"1", "2", "3"}};
    /// Caption of the Phase choice.
    juce::Label phaseCaption;
    /// Crossover phase, Linear or Minimum.
    ParameterChoice phase {{"Linear", "Minimum"}};
    /// Caption of the Slope choice.
    juce::Label slopeCaption;
    /// Slope of the minimum-phase crossovers.
    ParameterChoice slope {{"24 dB/oct", "48 dB/oct"}};
    /// Column captions of the band rows: Mid, Side, Width, and Crossover.
    std::array<juce::Label, 4> bandColumnCaptions;
    /// The trims of each band.
    std::array<BandTrimRow, MAX_BANDS> bandRows;
    /// The crossover at the top of each band but the highest.
    std::array<ParameterSlider, CROSSOVER_COUNT> crossovers;
    /// Applied crossover frequencies the crossover sliders last showed.
    std::array<float, CROSSOVER_COUNT> shownCrossovers {};

    /// Caption of the Listen choice.
    juce::Label listenCaption;
    /// Listen: Stereo, Mid, Side, or Delta.
    ParameterChoice listen {{"Stereo", "Mid", "Side", "Delta"}};
    /// Peak of the output Mid.
    plugin_shared::PeakMeter midMeter;
    /// Peak of the output Side.
    plugin_shared::PeakMeter sideMeter;
    /// Correlation of the output.
    plugin_shared::CorrelationMeter correlationMeter {"Output"};
    /// Measured Side to Mid width of the output.
    juce::Label widthReadout;
    /// The tooltip bubble of every control, a child of the content above the controls.
    plugin_shared::TooltipOverlay tooltips;

    /// Display time of the previous frame in seconds, zero before the first frame.
    double previousFrameSeconds {0.0};

    /// Band count the rows were last laid out for, zero before the first layout.
    int bandRowsShown {0};
    /// Applied editor scale in percent.
    int scalePercent {DEFAULT_EDITOR_SCALE};
    /// Ignores editor state changes the editor writes itself while it applies the state.
    bool applyingEditorState {false};

    /// Refreshes the display on each frame. Declared last, so no refresh runs during destruction.
    juce::VBlankAttachment vblankAttachment;
};
}  // namespace esgrove::ms_control
