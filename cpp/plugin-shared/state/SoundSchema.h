/// Declares SoundSchema, the identity and version history of a plugin's portable sound,
/// which the shared sound snapshots, comparison and provenance codecs, and user preset library read.
/// Each plugin supplies one fixed schema, so both plugins share the code while keeping their own formats.

#pragma once

#include <juce_core/juce_core.h>

#include <map>
#include <vector>

namespace esgrove::plugin_shared
{
/// Parameter IDs mapped to their unnormalized, plain-unit values.
using ProcessingSnapshot = std::map<juce::String, float>;

/// One parameter that a newer sound state version adds, with the value that keeps older sounds unchanged.
struct AddedSoundParameter final {
    /// Stable parameter id.
    const char* id {nullptr};
    /// Plain value that makes the parameter neutral.
    float neutralValue {0.0F};
    /// First sound state version that contains the parameter.
    int version {1};
};

/// Identity of a plugin's user preset files and library folder.
struct PresetLibraryIdentity final {
    /// Root element of a preset file, such as "ImageControlPreset".
    juce::String fileTag;
    /// Product name shown in preset error messages, such as "ImageControl".
    juce::String productName;
    /// Library folder below the user's application data folder, such as "esgrove/ImageControl/Presets".
    juce::String libraryFolder;
    /// Name of the kernel mutex that serializes preset operations across instances and host processes.
    juce::String lockName;
    /// Folder below the macOS home folder that holds the advisory lock file, such as "Library/Caches/<bundle id>".
    juce::String lockFolder;
};

/// The identity and version history of one plugin's portable sound.
struct SoundSchema final {
    /// Plugin attribute of sound states and preset files, the plugin's bundle id.
    juce::String pluginIdentity;
    /// Version that sound states are written with. Every version from 1 up to it loads.
    int soundStateVersion {1};
    /// Parameters that versions after the first add, which older states lack and take their neutral values for.
    std::vector<AddedSoundParameter> addedParameters;
    /// Turns a complete sound of an older version, with its added parameters at their neutral values,
    /// into the same sound in the values of the current version.
    /// It receives the version the sound was saved with.
    /// Null while no version has changed the meaning of an existing value.
    void (*migrateOlderSound)(ProcessingSnapshot& sound, int version) {nullptr};
    /// Audition controls, such as Bypass and solos, that stay host parameters and undo targets but never enter a sound.
    std::vector<juce::String> auditionParameters;
    /// Identity of the user preset library.
    PresetLibraryIdentity presets;
};
}  // namespace esgrove::plugin_shared
