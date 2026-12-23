/// Implements the editor scale helpers: validating a saved scale,
/// and converting lengths between the logical content and the scaled editor.

#include "plugin-shared/ui/EditorScale.h"

#include <juce_core/juce_core.h>

#include <algorithm>

namespace esgrove::plugin_shared
{
namespace
{
/// Percent of the unscaled size.
constexpr double PERCENT {100.0};
}  // namespace

/// Returns the factor of an editor scale in percent, such as 1.25 for 125%.
double editorScaleFactor(const int percent) noexcept
{
    return static_cast<double>(validEditorScale(percent)) / PERCENT;
}

/// Returns the logical content length that an editor length in pixels shows at an editor scale,
/// rounded to the nearest whole pixel.
int logicalEditorLength(const int length, const int percent) noexcept
{
    return juce::roundToInt(static_cast<double>(length) / editorScaleFactor(percent));
}

/// Returns the editor length in pixels that a logical content length takes at an editor scale,
/// rounded to the nearest whole pixel. Resize limits and sizes pass through it, so they follow the scale.
int scaledEditorLength(const int length, const int percent) noexcept
{
    return juce::roundToInt(static_cast<double>(length) * editorScaleFactor(percent));
}

/// Returns a saved editor scale if it is one of the choices, and the default scale otherwise,
/// so a state from a newer or damaged editor still opens at a supported scale.
int validEditorScale(const int percent) noexcept
{
    return std::ranges::contains(EDITOR_SCALES, percent) ? percent : DEFAULT_EDITOR_SCALE;
}
}  // namespace esgrove::plugin_shared
