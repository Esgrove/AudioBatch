/// Declares MSControlEditor, MS Control's compact editor:
/// a header with Settings, the history, the Listen segments, Mono, Delta, and Bypass, the A/B and preset toolbar,
/// and cards for the input switches, the Mid and Side levels, the image, the output, the bands with their Solo buttons,
/// and the output meters, and beside them the optional stereo scope.
/// The CPU draws everything but the particles of the scope, and every element has a context menu.

#pragma once

#include "Parameters.h"
#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/ui/ChannelButtons.h"
#include "plugin-shared/ui/ContextMenu.h"
#include "plugin-shared/ui/ControlSlider.h"
#include "plugin-shared/ui/CorrelationMeter.h"
#include "plugin-shared/ui/DisplayDisclosure.h"
#include "plugin-shared/ui/HistoryAttachments.h"
#include "plugin-shared/ui/PeakMeter.h"
#include "plugin-shared/ui/PluginLookAndFeel.h"
#include "plugin-shared/ui/ProcessingToolbar.h"
#include "plugin-shared/ui/RadioChoice.h"
#include "plugin-shared/ui/ThemePreference.h"
#include "plugin-shared/ui/TooltipOverlay.h"
#include "scope/ScopeEngine.h"
#include "scope/ScopeView.h"
#include "SettingsPanel.h"

#include <juce_audio_processors/juce_audio_processors.h>
#include <juce_gui_basics/juce_gui_basics.h>

#include <array>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <span>

namespace esgrove::ms_control
{
class MSControlProcessor;

/// Gap between the controls and the stereo scope, and between all other cards, in logical pixels.
constexpr int SCOPE_GAP {8};
/// Number of cards with the main controls, side by side below the toolbar: Input, Levels, Image, and Output.
constexpr std::size_t MAIN_CARD_COUNT {4};
/// Number of cards: the main ones, then Bands and Meters below them.
constexpr std::size_t CARD_COUNT {MAIN_CARD_COUNT + 2};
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

/// One choice parameter shown as a row of radio buttons, with round indicators or as joined segments.
struct ParameterChoice final {
    explicit ParameterChoice(
        const juce::StringArray& options,
        plugin_shared::RadioStyle style = plugin_shared::RadioStyle::indicators
    );

    /// The radio buttons, one per choice.
    plugin_shared::RadioChoice choice;
    /// Binds the choice to its parameter. Declared after the choice, so it detaches first.
    std::unique_ptr<plugin_shared::HistoryChoiceAttachment> attachment;
};

/// Number of sliders of a band: the Mid, Side, and Width trims, and the crossover above the band.
inline constexpr std::size_t BAND_SLIDER_COUNT {4};

/// The Solo button and the trims of one band in the Bands card.
struct BandTrimRow final {
    /// Name of the band, such as "Low", which depends on the band count.
    juce::Label name;
    /// Channel routing for this band only, unavailable on mono input.
    plugin_shared::ChannelButtons channels;
    /// Solos the band, shown as headphones.
    juce::DrawableButton solo {"Solo", juce::DrawableButton::ImageFitted};
    /// Binds the Solo button to the band's solo parameter. Declared after the button, so it detaches first.
    std::unique_ptr<plugin_shared::HistoryButtonAttachment> soloAttachment;
    /// Captions beside the sliders, shown while the sliders of a band are on several lines.
    std::array<juce::Label, BAND_SLIDER_COUNT> captions;
    /// Mid trim of the band.
    ParameterSlider mid;
    /// Side trim of the band.
    ParameterSlider side;
    /// Width trim of the band.
    ParameterSlider width;
};

/// Where the open stereo scope goes, which follows its setting and the size of the editor.
/// Without room on its side of the cards it takes the place of all cards but the meters.
enum class ScopePlacement : std::uint8_t { closed, right, left, below, above, inPlace };

/// The areas of the cards and of the stereo scope below the header.
struct EditorSections final {
    /// Area of the cards, or of the Meters card alone while the scope takes the place of the others.
    juce::Rectangle<int> cards;
    /// Area of the scope, empty while it is closed.
    juce::Rectangle<int> scope;
    /// Where the scope is.
    ScopePlacement placement {ScopePlacement::closed};
};

/// The component that holds every control of the editor in logical pixels, and draws the cards behind them.
/// The cards are drawn rather than components, so every control stays a direct child with a stable id.
class EditorSurface final : public juce::Component
{
public:
    [[nodiscard]] std::span<const juce::Rectangle<int>> getCards() const noexcept;
    void setCards(const std::array<juce::Rectangle<int>, CARD_COUNT>& bounds);

    void paint(juce::Graphics& graphics) override;

private:
    /// Bounds of the cards in the order of the layout, from the Input card to the Meters card.
    std::array<juce::Rectangle<int>, CARD_COUNT> cards;
};

[[nodiscard]] juce::String widthReadoutText(float width);
[[nodiscard]] EditorSections editorSections(juce::Rectangle<int> area, const ScopeViewSettings& settings);

/// MS Control's editor.
/// All controls live in one content component in logical pixels, which the editor scales by the chosen editor scale,
/// independently of the host's display scaling.
/// The band count and the scope change the layout inside the window, and never its size.
/// The context menu router opens the menu of each element, and then Theme, Editor scale, and Settings.
/// The stereo scope opens beside or below the cards, or in the place of most of them in a small window.
/// The scale, the size, and the scope settings live in the editor state.
/// A VBlankAttachment refreshes the toolbar, the history buttons, the Listen controls, the band rows,
/// the dimmed controls, the meters, and the scope.
/// Runs on the message thread. The processor outlives the editor.
class MSControlEditor final :
    public juce::AudioProcessorEditor,
    private juce::ComponentMovementWatcher,
    private juce::ValueTree::Listener,
    private plugin_shared::ThemeListener
{
public:
    explicit MSControlEditor(
        MSControlProcessor& owner,
        plugin_shared::ContextMenuPresenter menuPresenter = plugin_shared::showContextMenu
    );

    ~MSControlEditor() override;

    MSControlEditor(const MSControlEditor&) = delete;
    MSControlEditor(MSControlEditor&&) = delete;
    MSControlEditor& operator=(const MSControlEditor&) = delete;
    MSControlEditor& operator=(MSControlEditor&&) = delete;

    [[nodiscard]] juce::Component& getContent() noexcept;
    [[nodiscard]] plugin_shared::ContextMenuRouter& getContextMenus() noexcept;
    [[nodiscard]] plugin_shared::TooltipOverlay& getTooltips() noexcept;
    [[nodiscard]] ScopeView& getScopeView() noexcept;
    [[nodiscard]] plugin_shared::OptionalRef<ScopeEngine> getScopeEngine() const noexcept;
    [[nodiscard]] plugin_shared::OptionalRef<SettingsPanel> getSettingsPanel() const noexcept;
    [[nodiscard]] std::span<const juce::Rectangle<int>> getCards() const noexcept;
    [[nodiscard]] int editorScale() const noexcept;
    [[nodiscard]] int shownBandCount() const noexcept;
    void applyTheme();
    void openSettings();
    void refresh();
    void setEditorScale(int percent);
    void updateMeters(double elapsedSeconds);
    void updateScope(double elapsedSeconds);

    bool keyPressed(const juce::KeyPress& key) override;
    bool keyStateChanged(bool isKeyDown) override;
    void paint(juce::Graphics& graphics) override;
    void resized() override;

private:
    [[nodiscard]] std::array<float, CROSSOVER_COUNT> appliedCrossovers() const;
    [[nodiscard]] int parameterBandCount() const;
    [[nodiscard]] bool isPanLawAudible() const;
    [[nodiscard]] bool isScopeRunning() const;
    [[nodiscard]] bool isSlopeAudible() const;
    [[nodiscard]] bool layoutHeader(juce::Rectangle<int> area);
    void addCrossoverChoices(plugin_shared::ContextMenuBuilder& builder) const;
    void addScopeItems(plugin_shared::ContextMenuBuilder& builder, std::size_t quadrant);
    void configureBands();
    void configureContextMenus();
    void configureHeader();
    void configureMainControls();
    void configureMeters();
    void configureScope();
    void layoutBands(juce::Rectangle<int> card);
    void layoutContent();
    void layoutMainCards(juce::Rectangle<int> area, std::span<juce::Rectangle<int>> mainCards);
    void layoutMeters(juce::Rectangle<int> card);
    void showControlCards(bool shown);

    bool leaveListenDelta();
    void applyEditorState();
    void applyMeterRange();
    void applyScopeSettings();
    void refreshFrame(double timestampSeconds);
    void toggleBypass();
    void toggleDelta();
    void updateBands();
    void updateCrossoverText();
    void updateDimming();
    void updateHistoryButtons();
    void updateListen();
    void updatePanTooltip();
    void updateScopeDisclosure(double elapsedSeconds);
    void updateScopeTap();
    void updateSettingsBounds();

    void componentMovedOrResized(bool wasMoved, bool wasResized) override;
    void componentPeerChanged() override;
    void componentVisibilityChanged() override;

    void valueTreePropertyChanged(juce::ValueTree& tree, const juce::Identifier& property) override;

    void themeChanged() override;

    /// The processor, which outlives the editor.
    MSControlProcessor& msControlProcessor;
    /// The theme preference of this loaded plugin, which every editor of it shares.
    /// Declared before the look and feel, so the first editor creates its look and feel with the saved theme.
    juce::SharedResourcePointer<plugin_shared::ThemePreference> themePreference;
    /// Colours and fonts of every control. Declared before the controls, so it outlives them.
    plugin_shared::PluginLookAndFeel lookAndFeel;
    /// Holds every control in logical pixels and draws the cards.
    EditorSurface content;
    /// The processor's editor settings, shared with the processor and used on the message thread only.
    juce::ValueTree editorState;

    /// Product name at the start of the header.
    juce::Label titleLabel;
    /// Opens Settings, drawn as a gear.
    juce::DrawableButton settingsButton {"Settings", juce::DrawableButton::ImageFitted};
    /// Undoes the last local edit.
    juce::DrawableButton undoButton {"Undo", juce::DrawableButton::ImageOnButtonBackgroundOriginalSize};
    /// Redoes the last undone local edit.
    juce::DrawableButton redoButton {"Redo", juce::DrawableButton::ImageOnButtonBackgroundOriginalSize};
    /// Caption of the Listen segments.
    juce::Label listenCaption;
    /// Listen: Stereo, Mid, or Side, as one group of joined segments.
    /// The parameter's fourth choice, Delta, shows as Stereo with the Delta button lit.
    ParameterChoice listen {{"Stereo", "Mid", "Side"}, plugin_shared::RadioStyle::segments};
    /// Folds the final output to mono.
    ParameterToggle mono;
    /// Plays only what the processing changes.
    ParameterToggle delta;
    /// Host bypass, at the end of the header.
    ParameterToggle bypass;
    /// A/B comparison and the preset library, in the row below the header.
    plugin_shared::ProcessingToolbar toolbar;

    /// Titles of the Input, Levels, Image, and Output cards.
    std::array<juce::Label, MAIN_CARD_COUNT> mainCardTitles;
    /// Global input routing, independent of the band controls.
    plugin_shared::ChannelButtons inputChannels;
    /// Mid source trim.
    CaptionedSlider mid;
    /// Side source trim.
    CaptionedSlider side;
    /// Global Width.
    CaptionedSlider width;
    /// Recover, beneath Width.
    CaptionedSlider recover;
    /// Pan, whose law is a setting.
    CaptionedSlider pan;
    /// Output gain.
    CaptionedSlider output;

    /// Covers the Bands card behind its controls, so a press on the card finds the card's context menu.
    juce::Component bandsBackdrop;
    /// Title of the Bands card.
    juce::Label bandsTitle;
    /// Number of bands.
    ParameterChoice bandCount {{"2", "3", "4"}, plugin_shared::RadioStyle::segments};
    /// Captions above the sliders of the bands, shown while each band has all of them on one line.
    std::array<juce::Label, BAND_SLIDER_COUNT> bandColumnCaptions;
    /// The trims of each band.
    std::array<BandTrimRow, MAX_BANDS> bandRows;
    /// The crossover at the top of each band but the highest.
    std::array<ParameterSlider, CROSSOVER_COUNT> crossovers;
    /// Applied crossover frequencies the crossover sliders last showed.
    std::array<float, CROSSOVER_COUNT> shownCrossovers {};

    /// Peak of the output Mid.
    plugin_shared::PeakMeter midMeter;
    /// Peak of the output Side.
    plugin_shared::PeakMeter sideMeter;
    /// Numbered scale below the two peak meters.
    plugin_shared::PeakMeterScale meterScale;
    /// Correlation of the output.
    plugin_shared::CorrelationMeter correlationMeter {"Output"};
    /// Caption of the measured width.
    juce::Label widthCaption;
    /// Measured Side to Mid width of the output.
    juce::Label widthReadout;
    /// The stereo scope, visible while it is open.
    ScopeView scopeView;
    /// Opens and closes the scope from the right margin.
    plugin_shared::DisplayDisclosure scopeDisclosure {
        "stereo scope",
        false,
        plugin_shared::DisclosureDirection::right,
    };
    /// Analysis and drawing of the scope, or null while it is closed.
    /// Its renderer is attached to the editor, so the destructor of the editor closes it first.
    std::unique_ptr<ScopeEngine> scopeEngine;
    /// The scope settings the editor shows.
    ScopeViewSettings scopeSettings;
    /// The tooltip bubble of every control, above the controls.
    plugin_shared::TooltipOverlay tooltips;

    /// The open Settings, or null. Declared before its callout, which refers to it.
    std::unique_ptr<SettingsPanel> settingsPanel;
    /// The callout that shows Settings below its button, or null.
    std::unique_ptr<juce::CallOutBox> settingsCallout;
    /// Opens the context menu of each element.
    /// Declared after the controls its sections refer to, so it detaches before they are destroyed.
    plugin_shared::ContextMenuRouter contextMenus;

    /// Display time of the previous frame in seconds, zero before the first frame.
    double previousFrameSeconds {0.0};

    /// Band count the rows are laid out for.
    int bandRowsShown;
    /// Index of the Pan law the tooltip of Pan names, or -1 before the first refresh.
    int panLawShown {-1};
    /// Applied editor scale in percent.
    int scalePercent {DEFAULT_EDITOR_SCALE};
    /// Ignores editor state changes the editor writes itself while it applies the state.
    bool applyingEditorState {false};

    /// Refreshes the display on each frame. Declared last, so no refresh runs during destruction.
    juce::VBlankAttachment vblankAttachment;
};
}  // namespace esgrove::ms_control
