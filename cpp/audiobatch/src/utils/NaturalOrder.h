/// Natural ordering of file names, paths, and other names shown in lists.
/// Follows the same rules as the Rust application, which fixtures/natural_order.tsv lists for both.

#pragma once

#include <juce_core/juce_core.h>

#include <compare>

namespace audiobatch::utils
{
[[nodiscard]] std::strong_ordering compareNatural(const juce::String& first, const juce::String& second);
}  // namespace audiobatch::utils
