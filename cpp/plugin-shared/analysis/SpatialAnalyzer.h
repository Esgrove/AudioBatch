/// Declares SpatialAnalyzer, the spatial spectral analysis of the plugins' stereo displays, and its tier layouts.
/// It runs short-time Fourier transforms of one or several lengths on the left and right channels,
/// and reports the frequency, stereo position, channel balance, level, and phase coherence of every bin to the display.

#pragma once

#include "plugin-shared/analysis/StereoPositionCurve.h"

#include <juce_dsp/juce_dsp.h>

#include <array>
#include <complex>
#include <cstddef>
#include <functional>
#include <memory>
#include <span>
#include <vector>

namespace esgrove::plugin_shared
{
/// Sample rate the analyzer assumes until it is prepared for another.
constexpr double ANALYZER_DEFAULT_SAMPLE_RATE {48'000.0};
/// Width of the band of neighbouring bins a bin's stereo position, balance, and coherence are measured over,
/// in octaves.
/// Decorrelated content, such as reverb or wide cymbals, has a random level difference in each bin,
/// and measuring it over neighbours draws it at its average position instead of spraying it over the whole height.
/// A sine's main lobe has a single position, so tonal content keeps its position.
constexpr double POSITION_SMOOTHING_OCTAVES {1.0 / 32.0};

/// One analyzed frequency bin of one channel pair.
struct SpectralPoint {
    /// Centre frequency of the bin, in Hz.
    float frequency {0.0F};
    /// Instantaneous frequency of the bin's energy, in Hz, determined by frequency reassignment.
    /// A sine's main lobe reassigns to its frequency, so the display draws a thin line.
    float reassignedFrequency {0.0F};
    /// Distance to the neighbouring bins, in Hz, which sets how wide the display draws the point.
    float spacing {0.0F};
    /// Stereo position: +1 at full left, 0 in the centre, and −1 at full right,
    /// from the channel levels summed over the neighbouring bins within POSITION_SMOOTHING_OCTAVES.
    float position {0.0F};
    /// Channel balance (|L|² − |R|²) / (|L|² + |R|²): +1 at full left, 0 for equal levels, and −1 at full right,
    /// from the same channel powers as the position, without the display curve.
    /// With the coherence it gives the direction of the bin's content.
    float balance {0.0F};
    /// Power of both channels, normalized so a full-scale sine in one channel reads 1.
    float level {0.0F};
    /// Phase coherence: +1 for in-phase content and −1 for anti-phase content, over the same neighbouring bins.
    float coherence {1.0F};
};

/// Number of frequency tiers of the multi-resolution layouts.
constexpr std::size_t ANALYSIS_TIER_COUNT {6};
/// Upper limit of a tier that reports every frequency above its lowest, in Hz. The analyzer stops at MAX_FREQUENCY.
constexpr double UNLIMITED_TIER_FREQUENCY {1.0e9};

/// The resolution of one tier at sample rates up to 48 kHz.
/// Each doubling of the sample rate above it doubles the window and the hop.
struct TierLayout {
    /// Base-two logarithm of the number of samples in a frame.
    int windowOrder {0};
    /// Lowest frequency the tier reports, in Hz.
    double minFrequency {0.0};
    /// Highest frequency the tier reports, in Hz.
    double maxFrequency {0.0};
    /// Samples between frames.
    std::size_t hop {0};
};

/// The multi-resolution tiers of ImageControl's spatial spectrogram, from the lowest frequencies to the highest.
/// The 32768-sample window resolves the bass with a 1.46 Hz native bin width at 48 kHz.
/// Zero padding samples its spectrum every 0.73 Hz without increasing the window's resolving power.
/// The 1024-sample window keeps the high frequencies within about 20 ms.
/// Up to 640 Hz each tier covers one octave and starts where its window length times the frequency is the same,
/// so a sine spreads over about the same share of an octave at every tier boundary
/// instead of widening several times where a much shorter window takes over.
/// The long windows run less often, since their content changes slowly anyway.
constexpr std::array<TierLayout, ANALYSIS_TIER_COUNT> MULTI_RESOLUTION_TIER_LAYOUTS {
    TierLayout {.windowOrder = 15, .minFrequency = 0.0, .maxFrequency = 80.0, .hop = 2048},
    TierLayout {.windowOrder = 14, .minFrequency = 80.0, .maxFrequency = 160.0, .hop = 1024},
    TierLayout {.windowOrder = 13, .minFrequency = 160.0, .maxFrequency = 320.0, .hop = 512},
    TierLayout {.windowOrder = 12, .minFrequency = 320.0, .maxFrequency = 640.0, .hop = 512},
    TierLayout {.windowOrder = 11, .minFrequency = 640.0, .maxFrequency = 4000.0, .hop = 512},
    TierLayout {.windowOrder = 10, .minFrequency = 4000.0, .maxFrequency = UNLIMITED_TIER_FREQUENCY, .hop = 512},
};

/// One tier over all frequencies, for displays that need the direction and level of the whole spectrum at a low cost.
/// The 8192-sample window has a 5.86 Hz native bin width at 48 kHz and spans about 171 ms,
/// and the hop of an eighth of it gives a frame every 21 ms.
constexpr std::array<TierLayout, 1> SINGLE_TIER_LAYOUTS {
    TierLayout {.windowOrder = 13, .minFrequency = 0.0, .maxFrequency = UNLIMITED_TIER_FREQUENCY, .hop = 1024},
};

/// Audio-time identity of a frame. Simultaneous deadlines arrive in increasing tier order.
struct SpectralFrameInfo {
    /// Index of the frequency tier in the analyzer's layouts, from the lowest frequencies.
    std::size_t tierIndex {0};
    /// Duration of this tier's hop, used for its particle weight, in seconds.
    double frameSeconds {0.0};
    /// Exclusive end of the analyzed samples since the last clear, in seconds.
    double endSeconds {0.0};
    /// Whether all tiers due at this end time have been delivered, allowing common-reference colouring.
    bool lastAtTime {true};
};

/// Receives a tier's points and audio-time metadata. The points remain valid only during the callback.
using SpectralFrameCallback
    = std::function<void(std::span<const SpectralPoint> points, const SpectralFrameInfo& frame)>;

/// One resolution of the analysis: a window length, the frequency range it reports, and how often it runs.
struct AnalysisTier {
    /// Complex transform of twice the window length.
    std::unique_ptr<juce::dsp::FFT> fft;
    /// Number of samples in a frame of the tier.
    std::size_t windowLength {0};
    /// The newest samples, the left channel as the real part and the right channel as the imaginary part,
    /// zero padded to the transform length. The Hann window is applied to their spectrum.
    std::vector<std::complex<float>> samples;
    /// Spectrum of the packed samples, from which the spectra of both channels are separated.
    std::vector<std::complex<float>> spectrum;
    /// Lowest frequency the tier reports, in Hz.
    double minFrequency {0.0};
    /// Highest frequency the tier reports, in Hz.
    double maxFrequency {0.0};
    /// Scale from squared bin magnitudes to levels where a full-scale sine reads 1.
    float levelScale {1.0F};
    /// Samples between frames.
    std::size_t hop {0};
    /// Samples pushed since the tier's last frame.
    std::size_t samplesSinceFrame {0};
};

/// Spatial spectral analysis of stereo audio in one or several resolutions, the tier layouts given at construction.
///
/// Each tier transforms the newest samples, zero padded to twice its length for spectral interpolation.
/// A periodic Hann window and its time derivative are applied as three-tap filters, sharing one transform.
/// The derivative reassigns each bin to its instantaneous frequency, drawing a sine as a thin line.
///
/// A bin's position follows the level difference between the channels, as in common spatial analyzers:
/// the difference in dB through the stereo position curve, so the edges hold only nearly fully panned content.
/// Its coherence is Re(L · conj(R)) / (|L| · |R|), which tells anti-phase content from mono content,
/// since both sit in the centre by level alone.
/// Its balance is the same level difference as a share of the power, without the curve.
/// All three are measured over the neighbouring bins within POSITION_SMOOTHING_OCTAVES,
/// while the level is the bin's own.
///
/// Not thread safe. Its owner uses it on one thread only, such as ImageControl's analysis worker.
class SpatialAnalyzer
{
public:
    explicit SpatialAnalyzer(std::span<const TierLayout> tierLayouts);

    void clear();
    void prepare(double newSampleRate);
    void pushSamples(std::span<const float> left, std::span<const float> right);
    void setFrameCallback(SpectralFrameCallback callback);
    void setPositionCurve(const StereoPositionCurve& curve);

private:
    void advanceTierDeadlines(std::size_t count);
    void analyzeTier(AnalysisTier& tier, const SpectralFrameInfo& frame);
    void appendSpectralPoints(int firstBin, std::size_t binCount, double binWidth, float levelScale);

    /// Maps the level difference between the channels to the stereo position.
    StereoPositionCurve positionCurve;
    /// The layouts the tiers are built from, from the lowest frequencies to the highest.
    std::vector<TierLayout> layouts;
    /// The tiers of the layouts at the prepared sample rate, in the same order.
    std::vector<AnalysisTier> tiers;

    /// Ring of the newest left samples, as long as the longest window.
    std::vector<float> leftHistory;
    /// Ring of the newest right samples, as long as the longest window.
    std::vector<float> rightHistory;

    /// The points of the frame being reported, reused between frames.
    std::vector<SpectralPoint> points;
    /// Unwindowed left spectrum of the tier's reported bins and two more on each side, reused between frames.
    std::vector<std::complex<float>> rawLeft;
    /// Unwindowed right spectrum of the tier's reported bins and two more on each side, reused between frames.
    std::vector<std::complex<float>> rawRight;
    /// Hann-windowed left spectrum of the tier's reported bins, reused between frames.
    std::vector<std::complex<float>> hannLeft;
    /// Hann-windowed right spectrum of the tier's reported bins, reused between frames.
    std::vector<std::complex<float>> hannRight;

    /// Per-bin real cross power, reused by neighbourhood sums without changing their addition order.
    std::vector<float> crossPowers;
    /// Per-bin left power, reused by reassignment, levels, and neighbourhood sums.
    std::vector<float> leftPowers;
    /// Reassigned frequency of each of the tier's reported bins, in Hz, reused between frames.
    std::vector<float> reassignedFrequencies;
    /// Per-bin right power, reused by reassignment, levels, and neighbourhood sums.
    std::vector<float> rightPowers;

    /// Receives every analyzed frame.
    SpectralFrameCallback frameCallback;

    /// Sample rate the tiers were built for.
    double sampleRate {ANALYZER_DEFAULT_SAMPLE_RATE};
    /// Audio frames accepted since the last clear, shared by all tier deadlines.
    std::size_t processedSamples {0};
    /// Position in the rings where the next sample goes.
    std::size_t writePosition {0};
};
}  // namespace esgrove::plugin_shared
