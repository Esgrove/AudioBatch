/// Declares the choices of MS Control's stereo scope: its displays, layout, placement,
/// rendering, colours, trace, and gain.
/// They are editor settings, so they never reach the processing, automation, or sound snapshots.

#pragma once

#include <cstdint>

namespace esgrove::ms_control
{
/// What one scope plot shows.
/// Lissajous, Polar sample, and Mid/Side history follow the samples over time,
/// and Polar level and Position histogram the analyzed frequency bins.
enum class ScopeDisplay : std::uint8_t { lissajous, polarSample, polarLevel, midSideHistory, positionHistogram };

/// Whether the scope shows one display or four in a two by two grid.
enum class ScopeLayout : std::uint8_t { single, grid };

/// Side of the control cards that the open scope stands on.
/// Automatic takes the side where the scope is larger, and the others stay when the window changes its size.
enum class ScopePlacementChoice : std::uint8_t { automatic, right, left, below, above };

/// Whether the picture is drawn as particles or as solid density layers.
enum class ScopeRendering : std::uint8_t { particles, solid };

/// The signal property that colours the picture.
enum class ScopeColours : std::uint8_t { level, frequency, phase };

/// Whether the sample displays draw separate dots or connect successive samples.
enum class ScopeTrace : std::uint8_t { dots, connected };

/// The gain of the sample displays, which either follows the signal level or is a fixed number of decibels.
enum class ScopeGainChoice : std::uint8_t { automatic, decibels0, decibels6, decibels12, decibels18, decibels24 };
}  // namespace esgrove::ms_control
