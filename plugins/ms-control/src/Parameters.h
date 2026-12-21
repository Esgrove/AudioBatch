/// Declares the parameters of MS Control: the stable parameter ids and their version hint,
/// the ranges and defaults, the band and crossover ids, the Pan law and Listen choices,
/// and the SoundSchema that its sound snapshots, A/B comparison, and presets are written with.

#pragma once

#include "shared/ParameterSupport.h"
#include "shared/state/SoundSchema.h"

#include <juce_audio_processors/juce_audio_processors.h>

#include <array>
#include <cstddef>
#include <cstdint>

namespace esgrove::ms_control
{
using plugin_shared::FiniteParameter;
using plugin_shared::PHASE_ID;
using plugin_shared::plainValue;
using plugin_shared::SLOPE_ID;

/// Version hint of every parameter of the first version.
/// Hosts use it to recognise parameters across plugin versions, so later additions use the next hint.
constexpr int PARAMETER_VERSION {1};
/// Version hint of the Phase and Slope parameters.
constexpr int PHASE_PARAMETER_VERSION {2};

/// Highest number of bands.
constexpr std::size_t MAX_BANDS {3};
/// Number of crossovers, which split two bands with the first one and three bands with both.
constexpr std::size_t CROSSOVER_COUNT {MAX_BANDS - 1};
/// Default crossover frequencies, in Hz, from the lowest to the highest.
constexpr float DEFAULT_LOW_CROSSOVER {200.0F};
constexpr float DEFAULT_HIGH_CROSSOVER {3000.0F};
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

/// How Pan moves a stereo signal.
/// Transfer moves the signal of the attenuated channel into the receiving one, as ImageControl does.
/// Balance only attenuates the channel away from the pan direction.
enum class PanLaw : std::uint8_t { transfer, balance };
/// Number of Pan laws.
constexpr int PAN_LAW_COUNT {2};

/// What the output carries: the processed stereo signal, its Mid or Side on both channels,
/// or the difference between the processed and the input signal.
enum class Listen : std::uint8_t { stereo, mid, side, delta };
/// Number of Listen choices.
constexpr int LISTEN_COUNT {4};

/// Editor state property of the editor scale in percent, outside sound snapshots, A/B, presets, and undo.
constexpr auto EDITOR_SCALE_PROPERTY {"editorScale"};
/// Editor state property of the content width in logical pixels, before the scale.
constexpr auto EDITOR_WIDTH_PROPERTY {"editorWidth"};
/// Editor state property of the content height in logical pixels, before the scale.
constexpr auto EDITOR_HEIGHT_PROPERTY {"editorHeight"};
/// Editor scale choices in percent, from the smallest.
constexpr std::array<int, 4> EDITOR_SCALES {100, 125, 150, 200};
/// Editor scale of a new instance, in percent.
constexpr int DEFAULT_EDITOR_SCALE {100};

[[nodiscard]] const plugin_shared::SoundSchema& msControlSoundSchema();

[[nodiscard]] juce::AudioProcessorValueTreeState::ParameterLayout createParameterLayout();

[[nodiscard]] std::array<float, CROSSOVER_COUNT> orderCrossovers(const std::array<float, CROSSOVER_COUNT>& requested);

[[nodiscard]] juce::String bandMidParameterId(std::size_t band);
[[nodiscard]] juce::String bandSideParameterId(std::size_t band);
[[nodiscard]] juce::String bandWidthParameterId(std::size_t band);
[[nodiscard]] juce::String crossoverParameterId(std::size_t crossover);
}  // namespace esgrove::ms_control
