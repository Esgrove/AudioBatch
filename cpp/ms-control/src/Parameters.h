/// Declares the parameters of MS Control: the stable parameter ids and their version hint,
/// the ranges and defaults, the band and crossover ids, the Pan law and Listen choices, the audition switches,
/// the editor settings of the stereo scope,
/// and the SoundSchema that its sound snapshots, A/B comparison, and presets are written with.

#pragma once

#include "plugin-shared/ParameterSupport.h"
#include "plugin-shared/state/SoundSchema.h"
#include "plugin-shared/ui/EditorScale.h"
#include "plugin-shared/ui/HistorySeries.h"
#include "scope/ScopeSettings.h"

#include <juce_audio_processors/juce_audio_processors.h>

#include <array>
#include <cstddef>
#include <cstdint>

namespace esgrove::ms_control
{
using plugin_shared::DEFAULT_EDITOR_SCALE;
using plugin_shared::EDITOR_SCALE_PROPERTY;
using plugin_shared::EDITOR_SCALES;
using plugin_shared::FiniteParameter;
using plugin_shared::PHASE_ID;
using plugin_shared::plainValue;
using plugin_shared::SLOPE_ID;

/// Version hint of every parameter of the first version.
/// Hosts use it to recognise parameters across plugin versions, so later additions use the next hint.
constexpr int PARAMETER_VERSION {1};
/// Version hint of the Phase and Slope parameters.
constexpr int PHASE_PARAMETER_VERSION {2};
/// Version hint of the Delta, Mono, and band Solo parameters.
constexpr int AUDITION_PARAMETER_VERSION {3};

/// Version hint of the third crossover and of the fourth band's trims and Solo.
constexpr int BAND_PARAMETER_VERSION {4};

/// Lowest number of bands. The bands trim beside the full-band controls, so a single band would only repeat those.
constexpr std::size_t MIN_BANDS {2};
/// Highest number of bands.
constexpr std::size_t MAX_BANDS {4};
/// Number of band counts to choose from.
constexpr int BAND_COUNT_CHOICES {static_cast<int>(MAX_BANDS - MIN_BANDS) + 1};
/// Number of crossovers. A band count uses the lowest ones, one fewer than its bands.
constexpr std::size_t CROSSOVER_COUNT {MAX_BANDS - 1};
/// Default crossover frequencies, in Hz, from the lowest to the highest.
constexpr std::array<float, CROSSOVER_COUNT> DEFAULT_CROSSOVERS {120.0F, 500.0F, 5000.0F};
/// Smallest ratio between neighbouring crossovers, one third of an octave, as in ImageControl.
constexpr float MIN_CROSSOVER_RATIO {1.259'921'05F};

/// Highest Mid, Side, and band trim gain, in dB. The lowest is plugin_shared::GAIN_OFF_DB, which turns the signal off.
constexpr float GAIN_MAX_DB {12.0F};
/// Lowest and highest output gain, in dB.
constexpr float OUTPUT_GAIN_MIN_DB {-24.0F};
constexpr float OUTPUT_GAIN_MAX_DB {12.0F};

/// Stable parameter ids, which are persistence and automation contracts.
constexpr auto MID_ID {"mid"};
constexpr auto SIDE_ID {"side"};
constexpr auto WIDTH_ID {"width"};
constexpr auto RECOVER_ID {"recover"};
constexpr auto PAN_ID {"pan"};
constexpr auto PAN_LAW_ID {"pan_law"};
constexpr auto BAND_COUNT_ID {"band_count"};
constexpr auto SWAP_ID {"swap"};
constexpr auto INVERT_LEFT_ID {"invert_left"};
constexpr auto INVERT_RIGHT_ID {"invert_right"};
constexpr auto OUTPUT_GAIN_ID {"output_gain"};
constexpr auto LISTEN_ID {"listen"};
constexpr auto BYPASS_ID {"bypass"};
/// Id of the Delta switch, which outputs only what the processing changes: the output minus the input.
constexpr auto DELTA_ID {"delta"};
/// Id of the Mono switch, which folds the final output equally into both channels.
constexpr auto MONO_ID {"mono"};

/// How Pan moves a stereo signal.
/// Transfer moves the signal of the attenuated channel into the receiving one, as ImageControl does.
/// Balance only attenuates the channel away from the pan direction.
enum class PanLaw : std::uint8_t { transfer, balance };
/// Number of Pan laws.
constexpr int PAN_LAW_COUNT {2};

/// What the output carries: the processed stereo signal, or its Mid or Side on both channels.
/// The Delta choice is the value of hosts and projects from before the Delta switch.
/// It plays the stereo signal with Delta on, and the editor shows it as Stereo with the Delta switch lit.
enum class Listen : std::uint8_t { stereo, mid, side, delta };
/// Number of Listen choices.
constexpr int LISTEN_COUNT {4};

/// Whether each band is soloed, from the lowest band to the highest.
using BandSolos = std::array<bool, MAX_BANDS>;

/// Editor state property of the content width in logical pixels, before the scale.
constexpr auto WINDOW_WIDTH_PROPERTY {"windowWidth"};
/// Editor state property of the content height in logical pixels, before the scale.
constexpr auto WINDOW_HEIGHT_PROPERTY {"windowHeight"};
/// Smallest content width, which keeps the header and the four sliders of a band row readable.
constexpr int EDITOR_MIN_WIDTH {740};
/// Content width of a new instance, which has room for the open scope beside the controls.
constexpr int EDITOR_DEFAULT_WIDTH {1080};
/// Largest content width.
constexpr int EDITOR_MAX_WIDTH {2040};
/// Smallest content height, which fits four bands. It is the same for every band count.
constexpr int EDITOR_MIN_HEIGHT {512};
/// Content height of a new instance.
constexpr int EDITOR_DEFAULT_HEIGHT {EDITOR_MIN_HEIGHT};
/// Largest content height.
constexpr int EDITOR_MAX_HEIGHT {1200};

/// Editor state properties of the stereo scope, which are persistence contracts outside sound snapshots,
/// A/B, presets, and undo. A missing or unknown value selects the default of ScopeViewSettings.
constexpr auto SHOW_STEREO_SCOPE_PROPERTY {"showStereoScope"};
constexpr auto SCOPE_PAUSED_PROPERTY {"scopePaused"};
constexpr auto SCOPE_LAYOUT_PROPERTY {"scopeLayout"};
constexpr auto SCOPE_PLACEMENT_PROPERTY {"scopePlacement"};
constexpr auto SCOPE_MODE_PROPERTY {"scopeMode"};
constexpr auto SCOPE_GRID_MODES_PROPERTY {"scopeGridModes"};
constexpr auto SCOPE_RENDERING_PROPERTY {"scopeRendering"};
constexpr auto SCOPE_COLOURS_PROPERTY {"scopeColours"};
constexpr auto SCOPE_TRACE_PROPERTY {"scopeTrace"};
constexpr auto SCOPE_PERSISTENCE_PROPERTY {"scopePersistence"};
constexpr auto SCOPE_GAIN_PROPERTY {"scopeGain"};
constexpr auto SCOPE_HISTORY_SECONDS_PROPERTY {"scopeHistorySeconds"};
constexpr auto SHOW_SCOPE_FPS_PROPERTY {"showScopeFps"};
/// Every editor state property of the stereo scope.
constexpr std::array SCOPE_PROPERTIES {
    SHOW_STEREO_SCOPE_PROPERTY,
    SCOPE_PAUSED_PROPERTY,
    SCOPE_LAYOUT_PROPERTY,
    SCOPE_PLACEMENT_PROPERTY,
    SCOPE_MODE_PROPERTY,
    SCOPE_GRID_MODES_PROPERTY,
    SCOPE_RENDERING_PROPERTY,
    SCOPE_COLOURS_PROPERTY,
    SCOPE_TRACE_PROPERTY,
    SCOPE_PERSISTENCE_PROPERTY,
    SCOPE_GAIN_PROPERTY,
    SCOPE_HISTORY_SECONDS_PROPERTY,
    SHOW_SCOPE_FPS_PROPERTY,
};

/// Saved names of the scope layouts, in the order of ScopeLayout.
constexpr std::array<const char*, 2> SCOPE_LAYOUT_NAMES {"single", "grid"};
/// Saved names of the scope placements, in the order of ScopePlacementChoice.
constexpr std::array<const char*, 5> SCOPE_PLACEMENT_NAMES {"auto", "right", "left", "below", "above"};
/// Saved names of the scope displays, in the order of ScopeDisplay.
constexpr std::array<const char*, 5> SCOPE_DISPLAY_NAMES {
    "lissajous",
    "polarSample",
    "polarLevel",
    "midSideHistory",
    "positionHistogram",
};
/// Number of displays in the grid layout of the scope: top left, top right, bottom left, and bottom right.
constexpr std::size_t SCOPE_QUADRANT_COUNT {4};
/// Displays of the scope's grid in a new instance.
constexpr std::array<ScopeDisplay, SCOPE_QUADRANT_COUNT> DEFAULT_SCOPE_GRID_DISPLAYS {
    ScopeDisplay::lissajous,
    ScopeDisplay::polarLevel,
    ScopeDisplay::positionHistogram,
    ScopeDisplay::midSideHistory,
};
/// Saved names of the scope renderings, in the order of ScopeRendering.
constexpr std::array<const char*, 2> SCOPE_RENDERING_NAMES {"particles", "solid"};
/// Saved names of the scope colours, in the order of ScopeColours.
constexpr std::array<const char*, 3> SCOPE_COLOUR_NAMES {"level", "frequency", "phase"};
/// Saved names of the scope traces, in the order of ScopeTrace.
constexpr std::array<const char*, 2> SCOPE_TRACE_NAMES {"dots", "connected"};
/// Saved values of the scope gains, in the order of ScopeGainChoice. The fixed ones are decibels.
constexpr std::array<const char*, 6> SCOPE_GAIN_NAMES {"auto", "0", "6", "12", "18", "24"};

/// Size of the editor content in logical pixels, before the scale.
struct WindowSize final {
    /// Width from EDITOR_MIN_WIDTH to EDITOR_MAX_WIDTH.
    int width {EDITOR_DEFAULT_WIDTH};
    /// Height from EDITOR_MIN_HEIGHT to EDITOR_MAX_HEIGHT.
    int height {EDITOR_DEFAULT_HEIGHT};
};

/// The stereo scope settings of an editor state, with the defaults of a new instance.
struct ScopeViewSettings final {
    /// What the quadrants of the grid layout show.
    std::array<ScopeDisplay, SCOPE_QUADRANT_COUNT> gridDisplays {DEFAULT_SCOPE_GRID_DISPLAYS};
    /// Whether the plot shows one display or the grid.
    ScopeLayout layout {ScopeLayout::single};
    /// Side of the control cards that the scope stands on.
    ScopePlacementChoice placement {ScopePlacementChoice::automatic};
    /// What the plot shows in the single layout.
    ScopeDisplay display {ScopeDisplay::lissajous};
    /// How the picture is drawn.
    ScopeRendering rendering {ScopeRendering::particles};
    /// What colours the picture.
    ScopeColours colours {ScopeColours::level};
    /// Whether the sample displays connect their samples.
    ScopeTrace trace {ScopeTrace::connected};
    /// Gain of the sample displays.
    ScopeGainChoice gain {ScopeGainChoice::automatic};
    /// Time constant of the fade of the picture, from MIN_PERSISTENCE_SECONDS to MAX_PERSISTENCE_SECONDS.
    double persistenceSeconds {plugin_shared::DEFAULT_PERSISTENCE_SECONDS};
    /// Span of the Mid/Side history, one of HISTORY_SPAN_CHOICES.
    double historySeconds {plugin_shared::DEFAULT_HISTORY_SECONDS};
    /// Whether the scope is open.
    bool shown {false};
    /// Whether the scope is stopped.
    bool paused {false};
    /// Whether the scope shows its frame rate.
    bool framesPerSecondShown {false};
};

[[nodiscard]] const plugin_shared::SoundSchema& msControlSoundSchema();

[[nodiscard]] juce::AudioProcessorValueTreeState::ParameterLayout createParameterLayout();

[[nodiscard]] ScopeViewSettings scopeViewSettings(const juce::ValueTree& editorState);
[[nodiscard]] WindowSize windowSizeSetting(const juce::ValueTree& editorState);
void migrateWindowSize(juce::ValueTree& editorState);
void storeScopeDefaults(juce::ValueTree& editorState);
void storeScopeGridDisplay(juce::ValueTree& editorState, std::size_t quadrant, ScopeDisplay display);
void storeWindowSize(juce::ValueTree& editorState, WindowSize size);

[[nodiscard]] std::array<float, CROSSOVER_COUNT> orderCrossovers(const std::array<float, CROSSOVER_COUNT>& requested);

[[nodiscard]] juce::String bandMidParameterId(std::size_t band);
[[nodiscard]] juce::String bandSideParameterId(std::size_t band);
[[nodiscard]] juce::String invertLeftParameterId(std::size_t band);
[[nodiscard]] juce::String invertRightParameterId(std::size_t band);
[[nodiscard]] juce::String swapParameterId(std::size_t band);
[[nodiscard]] juce::String bandSoloParameterId(std::size_t band);
[[nodiscard]] juce::String bandWidthParameterId(std::size_t band);
[[nodiscard]] juce::String crossoverParameterId(std::size_t crossover);
}  // namespace esgrove::ms_control
