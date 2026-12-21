/// Declares the editor scale that both plugins' editors offer in their settings:
/// the editor state property, the scale choices, the default,
/// and the conversions between the logical content lengths and the scaled editor lengths.

#pragma once

#include <array>

namespace esgrove::plugin_shared
{
/// Editor state property of the editor scale in percent, outside sound snapshots, A/B, presets, and undo.
constexpr auto EDITOR_SCALE_PROPERTY {"editorScale"};
/// Editor scale choices in percent, from the smallest.
constexpr std::array<int, 4> EDITOR_SCALES {100, 125, 150, 200};
/// Editor scale of a new instance, in percent.
constexpr int DEFAULT_EDITOR_SCALE {100};

[[nodiscard]] double editorScaleFactor(int percent) noexcept;
[[nodiscard]] int logicalEditorLength(int length, int percent) noexcept;
[[nodiscard]] int scaledEditorLength(int length, int percent) noexcept;
[[nodiscard]] int validEditorScale(int percent) noexcept;
}  // namespace esgrove::plugin_shared
