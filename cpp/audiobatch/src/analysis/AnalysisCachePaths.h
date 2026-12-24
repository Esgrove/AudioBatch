/// The paths that identify files in the cache tables which both applications share.

#pragma once

#include <juce_core/juce_core.h>

#include <functional>
#include <sqlite3.h>

namespace audiobatch
{
/// True where the file systems ignore how an accented letter is composed,
/// so a file can be listed with another spelling of its name than the one it was opened with.
#if JUCE_MAC
constexpr bool IGNORES_COMPOSITION {true};
#else
constexpr bool IGNORES_COMPOSITION {false};
#endif

/// Returns the spelling of a path that the cache tables use.
using PathSpelling = std::function<juce::String(const juce::String& path)>;

juce::String cachePathKey(const juce::String& path);

[[nodiscard]] bool mergePathSpellings(sqlite3& database, const PathSpelling& spelling);
}  // namespace audiobatch
