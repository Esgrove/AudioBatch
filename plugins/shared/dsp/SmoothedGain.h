/// Declares SmoothedGain, the linear control glide of ImageControl and MS Control, with an optional delayed start.
/// A host block can begin partway through a convolution partition, and the imager advances its glides
/// while it computes that partition, from its first sample.
/// Delaying a retarget by the samples already buffered makes a block's change start at the block's first sample,
/// so the result does not depend on how the host splits its blocks.

#pragma once

#include <juce_audio_basics/juce_audio_basics.h>

#include <optional>

namespace esgrove::plugin_shared
{
/// A retarget waiting for its start sample.
struct PendingGainTarget {
    /// New target value.
    float value {0.0F};
    /// Samples to advance before the glide toward `value` starts.
    int delay {0};
};

/// Linear gain or pan that glides to its target over GAIN_SMOOTHING_SECONDS.
/// It behaves as `juce::SmoothedValue` with linear smoothing, plus `setTargetValueAfter`.
/// Every method runs without allocation or locking.
class SmoothedGain
{
public:
    /// Returns the current value without advancing.
    [[nodiscard]] float getCurrentValue() const noexcept
    {
        return smoother.getCurrentValue();
    }

    /// Advances one sample and returns the new value.
    /// A delayed retarget starts on the sample its delay counts down to.
    float getNextValue() noexcept
    {
        if (pending.has_value()) {
            if (pending->delay == 0) {
                smoother.setTargetValue(pending->value);
                pending.reset();
            } else {
                --pending->delay;
            }
        }
        return smoother.getNextValue();
    }

    /// Returns the value the glide ends at, including a delayed retarget that has not started.
    [[nodiscard]] float getTargetValue() const noexcept
    {
        return pending.has_value() ? pending->value : smoother.getTargetValue();
    }

    /// Advances `samples` samples at once, starting a delayed retarget at its own sample.
    float skip(const int samples) noexcept
    {
        if (pending.has_value() && pending->delay < samples) {
            const auto [value, delay] = *pending;
            pending.reset();
            smoother.skip(delay);
            smoother.setTargetValue(value);
            return smoother.skip(samples - delay);
        }
        if (pending.has_value()) {
            pending->delay -= samples;
        }
        return smoother.skip(samples);
    }

    /// Reports whether the value is gliding or a delayed retarget is waiting.
    [[nodiscard]] bool isSmoothing() const noexcept
    {
        return pending.has_value() || smoother.isSmoothing();
    }

    /// Sets the glide length. A delayed retarget keeps waiting.
    void reset(const double sampleRate, const double rampSeconds) noexcept
    {
        smoother.reset(sampleRate, rampSeconds);
    }

    /// Jumps to `value` and discards any delayed retarget.
    void setCurrentAndTargetValue(const float value) noexcept
    {
        pending.reset();
        smoother.setCurrentAndTargetValue(value);
    }

    /// Starts gliding to `value` now. An unchanged final target does not restart the glide.
    void setTargetValue(const float value) noexcept
    {
        setTargetValueAfter(value, 0);
    }

    /// Starts gliding to `value` once `delay` more samples have advanced, replacing a retarget that has not started.
    /// An unchanged final target does not restart the glide.
    void setTargetValueAfter(const float value, const int delay) noexcept
    {
        if (juce::exactlyEqual(value, getTargetValue())) {
            return;
        }
        if (delay <= 0) {
            pending.reset();
            smoother.setTargetValue(value);
            return;
        }
        pending = PendingGainTarget {.value = value, .delay = delay};
    }

private:
    /// Glide toward the started target.
    juce::SmoothedValue<float, juce::ValueSmoothingTypes::Linear> smoother;
    /// Retarget waiting for its start sample, if any.
    std::optional<PendingGainTarget> pending;
};
}  // namespace esgrove::plugin_shared
