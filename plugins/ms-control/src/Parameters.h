/// Declares the parameters of MS Control: the stable parameter ids and their version hint,
/// the ranges and defaults, the band and crossover ids, the Pan law and Listen choices, the audition switches,
/// and the SoundSchema that its sound snapshots, A/B comparison, and presets are written with.

#pragma once

#include "shared/ParameterSupport.h"
#include "shared/state/SoundSchema.h"
#include "shared/ui/EditorScale.h"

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
constexpr auto EDITOR_WIDTH_PROPERTY {"editorWidth"};
/// Editor state property of the content height in logical pixels, before the scale.
/// The editor stores it with the width and opens at the height of its band count whatever it holds.
constexpr auto EDITOR_HEIGHT_PROPERTY {"editorHeight"};

[[nodiscard]] const plugin_shared::SoundSchema& msControlSoundSchema();

[[nodiscard]] juce::AudioProcessorValueTreeState::ParameterLayout createParameterLayout();

[[nodiscard]] std::array<float, CROSSOVER_COUNT> orderCrossovers(const std::array<float, CROSSOVER_COUNT>& requested);

[[nodiscard]] juce::String bandMidParameterId(std::size_t band);
[[nodiscard]] juce::String bandSideParameterId(std::size_t band);
[[nodiscard]] juce::String bandSoloParameterId(std::size_t band);
[[nodiscard]] juce::String bandWidthParameterId(std::size_t band);
[[nodiscard]] juce::String crossoverParameterId(std::size_t crossover);
}  // namespace esgrove::ms_control
