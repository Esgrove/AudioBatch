/// AUHost loads the exact build-tree AUv2 and qualifies its native ABI without installed-plugin discovery.
/// Operations run on this bounded console host's main thread, except the contention case's second thread.
/// This is not a realtime-safety test.

#import <AppKit/AppKit.h>
#include <AudioToolbox/AudioToolbox.h>
#import <AudioUnit/AUCocoaUIView.h>
#include <CoreFoundation/CoreFoundation.h>
#include <fmt/format.h>
#include <string_view>

#include <algorithm>
#include <array>
#include <atomic>
#include <bit>
#include <chrono>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <filesystem>
#include <limits>
#include <memory>
#include <span>
#include <stdexcept>
#include <string>
#include <thread>
#include <utility>
#include <vector>

namespace esgrove::image_control::test
{
namespace
{

constexpr UInt32 PARAMETER_COUNT {48};
/// Bypass switch, which the bypass property of the host reads and writes.
constexpr AudioUnitParameterID BYPASS_PARAMETER {28};
/// Phase choice, which selects the latency.
constexpr AudioUnitParameterID PHASE_PARAMETER {34};
/// Slope choice of the minimum-phase crossovers.
constexpr AudioUnitParameterID SLOPE_PARAMETER {35};
constexpr UInt32 BLOCK_FRAMES {256};
constexpr UInt32 LATENCY_FRAMES {4352};
constexpr UInt32 SIGNAL_FRAMES {16'384};
/// Crossover change frame of the offline determinism case, a multiple of every block size used there.
constexpr UInt32 CROSSOVER_CHANGE_FRAME {4096};
/// Upper bound of the contention case, far above its expected duration.
constexpr auto CONTENTION_DEADLINE {std::chrono::seconds(20)};
/// Longest wait for a report that the component delivers from its main run loop timer.
constexpr auto REPORT_DEADLINE {std::chrono::seconds(5)};
constexpr double SAMPLE_RATE {48'000.0};
constexpr AudioComponentDescription DESCRIPTION {
    .componentType = 0x61756678,
    .componentSubType = 0x45676972,
    .componentManufacturer = 0x45736772,
    .componentFlags = 0,
    .componentFlagsMask = 0,
};
constexpr std::array<std::string_view, PARAMETER_COUNT> PARAMETER_NAMES {
    "Output Gain",
    "Crossover 1",
    "Crossover 2",
    "Crossover 3",
    "Band 1 Mid",
    "Band 1 Side",
    "Band 1 Width",
    "Band 1 Recover",
    "Band 1 Pan",
    "Band 1 Solo",
    "Band 2 Mid",
    "Band 2 Side",
    "Band 2 Width",
    "Band 2 Recover",
    "Band 2 Pan",
    "Band 2 Solo",
    "Band 3 Mid",
    "Band 3 Side",
    "Band 3 Width",
    "Band 3 Recover",
    "Band 3 Pan",
    "Band 3 Solo",
    "Band 4 Mid",
    "Band 4 Side",
    "Band 4 Width",
    "Band 4 Recover",
    "Band 4 Pan",
    "Band 4 Solo",
    "Bypass",
    "Delta",
    "Mono",
    "Full Band: Mid",
    "Full Band: Side",
    "Full Band: Width",
    "Phase",
    "Slope",
    "Band 1 Swap L/R",
    "Band 1 Invert Left",
    "Band 1 Invert Right",
    "Band 2 Swap L/R",
    "Band 2 Invert Left",
    "Band 2 Invert Right",
    "Band 3 Swap L/R",
    "Band 3 Invert Left",
    "Band 3 Invert Right",
    "Band 4 Swap L/R",
    "Band 4 Invert Left",
    "Band 4 Invert Right",
};

/// Releases an owned Core Foundation object off the rendering path.
struct CFDeleter {
    /// Balances one create/copy reference after native host work finishes.
    void operator()(const void* value) const
    {
        if (value != nullptr) {
            CFRelease(value);
        }
    }
};
using PropertyList = std::unique_ptr<const void, CFDeleter>;

/// Owns one native AU instance, destroyed before its containing bundle reference.
class Unit
{
public:
    explicit Unit(AudioComponent component);
    ~Unit();
    Unit(const Unit&) = delete;
    Unit& operator=(const Unit&) = delete;
    Unit(Unit&&) = delete;
    Unit& operator=(Unit&&) = delete;

    /// AudioToolbox owns the pointed-to instance until this object's destructor.
    AudioUnit instance {nullptr};
};

/// Supplies deterministic preallocated input planes to AudioUnitRender's synchronous pull callback.
struct Input {
    /// Entire source signal, which remains alive through every render call.
    std::array<std::vector<float>, 2> planes;
    /// Current first frame, set by the host before rendering.
    UInt32 offset {0};
    /// Negotiated matching input and output channel count.
    UInt32 channels {0};
};

/// Latency notifications that a host received, written by the synchronous property listener.
struct LatencyReports {
    /// Number of notifications.
    int count {0};
    /// Latency in frames that the host read inside the last notification.
    double frames {-1.0};
    /// Whether every notification arrived on the main thread.
    bool onMainThread {true};
};

/// Native variable-length stereo buffer list storage, owned by each synchronous host render.
struct StereoBuffers {
    /// Number of valid channel descriptors passed to AudioToolbox.
    UInt32 count;
    /// Backing descriptors with the same ABI prefix as AudioBufferList.
    std::array<AudioBuffer, 2> buffers;
};

/// Throws a host-side assertion failure, never from a plugin callback.
void require(bool condition, std::string_view message)
{
    if (!condition) {
        throw std::runtime_error(std::string(message));
    }
}

/// Converts native failures into readable console diagnostics outside the rendering callback.
void check(OSStatus status, std::string_view operation)
{
    if (status != noErr) {
        throw std::runtime_error(fmt::format("{} failed with OSStatus {}", operation, status));
    }
}

/// Creates one instance from the exact bundle's process-local factory, without registry discovery.
Unit::Unit(AudioComponent component)
{
    check(AudioComponentInstanceNew(component, &instance), "AudioComponentInstanceNew");
}

/// Disposes the instance on the main thread after all synchronous render operations finish.
Unit::~Unit()
{
    if (instance != nullptr) {
        (void)AudioComponentInstanceDispose(instance);
    }
}

/// Reads a fixed-size native property on the serialized host thread.
template<typename Value>
Value property(
    AudioUnit unit,
    AudioUnitPropertyID propertyId,
    AudioUnitScope scope = kAudioUnitScope_Global,
    AudioUnitElement element = 0
)
{
    Value result {};
    auto bytes = static_cast<UInt32>(sizeof(result));
    check(AudioUnitGetProperty(unit, propertyId, scope, element, &result, &bytes), "AudioUnitGetProperty");
    require(bytes == sizeof(result), "Property returned an unexpected size");
    return result;
}

/// Writes a fixed-size native property before processing or between serialized render calls.
template<typename Value>
void setProperty(
    AudioUnit unit,
    AudioUnitPropertyID propertyId,
    const Value& value,
    AudioUnitScope scope = kAudioUnitScope_Global,
    AudioUnitElement element = 0
)
{
    check(
        AudioUnitSetProperty(
            unit, propertyId, scope, element, static_cast<const void*>(&value), static_cast<UInt32>(sizeof(value))
        ),
        "AudioUnitSetProperty"
    );
}

/// Converts a borrowed CF name to UTF-8 without retaining it past its owner's lifetime.
std::string stringValue(CFStringRef value)
{
    require(value != nullptr, "Missing CFString metadata");
    std::array<char, 1024> buffer {};
    require(
        CFStringGetCString(value, buffer.data(), static_cast<CFIndex>(buffer.size()), kCFStringEncodingUTF8) != 0u,
        "Invalid UTF-8 metadata"
    );
    return buffer.data();
}

/// Loads an absolute explicit bundle and resolves its factory, never selecting an installed component.
/// AudioComponentRegister affects only this process. No installed registry or registration daemon is modified.
AudioComponent loadBundle(const std::filesystem::path& path, PropertyList& bundleOwner)
{
    require(path.is_absolute() && std::filesystem::is_directory(path), "--bundle requires an absolute component path");
    const auto pathString = path.string();
    const PropertyList url(CFURLCreateFromFileSystemRepresentation(
        nullptr, reinterpret_cast<const UInt8*>(pathString.data()), static_cast<CFIndex>(pathString.size()), 1u
    ));
    require(url != nullptr, "Could not create the bundle URL");
    auto* bundle = CFBundleCreate(nullptr, static_cast<CFURLRef>(url.get()));
    require(bundle != nullptr, "Could not open the exact component bundle");
    bundleOwner.reset(bundle);
    require(CFBundleLoadExecutable(bundle) != 0u, "Could not load the component executable");
    const auto* const identifier = CFBundleGetIdentifier(bundle);
    require(stringValue(identifier) == "com.esgrove.imagecontrol-rs.au", "Unexpected bundle identifier");
    const auto* info = CFBundleGetInfoDictionary(bundle);
    require(
        stringValue(static_cast<CFStringRef>(CFDictionaryGetValue(info, CFSTR("CFBundleShortVersionString"))))
            == IMAGE_CONTROL_VERSION,
        "Unexpected bundle version"
    );
    const auto* components = static_cast<CFArrayRef>(CFDictionaryGetValue(info, CFSTR("AudioComponents")));
    require(components != nullptr && CFArrayGetCount(components) == 1, "Expected exactly one AU component");
    const auto* componentInfo = static_cast<CFDictionaryRef>(CFArrayGetValueAtIndex(components, 0));
    require(
        stringValue(static_cast<CFStringRef>(CFDictionaryGetValue(componentInfo, CFSTR("type")))) == "aufx"
            && stringValue(static_cast<CFStringRef>(CFDictionaryGetValue(componentInfo, CFSTR("subtype")))) == "Egir"
            && stringValue(static_cast<CFStringRef>(CFDictionaryGetValue(componentInfo, CFSTR("manufacturer"))))
                == "Esgr",
        "Unexpected AudioComponents identity"
    );
    const auto* factoryName = static_cast<CFStringRef>(CFDictionaryGetValue(componentInfo, CFSTR("factoryFunction")));
    auto factory
        = reinterpret_cast<AudioComponentFactoryFunction>(CFBundleGetFunctionPointerForName(bundle, factoryName));
    require(factory != nullptr, "The exact bundle's factory export is missing");
    // The component exports only its factory. The statically linked Rust formats stay internal.
    require(
        CFBundleGetDataPointerForName(bundle, CFSTR("clap_entry")) == nullptr
            && CFBundleGetFunctionPointerForName(bundle, CFSTR("GetPluginFactory")) == nullptr
            && CFBundleGetFunctionPointerForName(bundle, CFSTR("image_control_au_table")) == nullptr,
        "The component exports more than its factory"
    );
    // Use the returned local component directly.
    // AudioComponentFindNext could select a different installed artifact.
    auto* component
        = AudioComponentRegister(&DESCRIPTION, CFSTR("Esgrove: ImageControl RS isolated host"), 256, factory);
    require(component != nullptr, "Process-local factory registration failed");
    fmt::print("PASS exact build-tree bundle {} (aufx/Egir/Esgr, {})\n", pathString, IMAGE_CONTROL_VERSION);
    return component;
}

/// Verifies all stable IDs, names, flags, finite ranges and defaults independently of enumeration order.
std::array<AudioUnitParameterInfo, PARAMETER_COUNT> metadata(AudioUnit unit)
{
    UInt32 bytes = 0;
    Boolean writable = 0u;
    check(
        AudioUnitGetPropertyInfo(unit, kAudioUnitProperty_ParameterList, kAudioUnitScope_Global, 0, &bytes, &writable),
        "ParameterList size"
    );
    require(bytes == PARAMETER_COUNT * sizeof(AudioUnitParameterID), "Expected exactly 48 parameters");
    std::array<AudioUnitParameterID, PARAMETER_COUNT> ids {};
    check(
        AudioUnitGetProperty(unit, kAudioUnitProperty_ParameterList, kAudioUnitScope_Global, 0, ids.data(), &bytes),
        "ParameterList"
    );
    std::ranges::sort(ids);
    std::array<AudioUnitParameterInfo, PARAMETER_COUNT> result {};
    for (UInt32 id = 0; id < PARAMETER_COUNT; ++id) {
        require(ids[id] == id, "Stable parameter IDs must be exactly 0 through 47");
        auto info
            = property<AudioUnitParameterInfo>(unit, kAudioUnitProperty_ParameterInfo, kAudioUnitScope_Global, id);
        const auto name = info.cfNameString != nullptr ? stringValue(info.cfNameString) : std::string(info.name);
        if ((info.flags & kAudioUnitParameterFlag_CFNameRelease) != 0 && info.cfNameString != nullptr) {
            CFRelease(info.cfNameString);
        }
        info.cfNameString = nullptr;
        require(
            name == PARAMETER_NAMES[id],
            fmt::format("Parameter {} name '{}' differs from '{}'", id, name, PARAMETER_NAMES[id])
        );
        require(
            std::isfinite(info.minValue) && std::isfinite(info.maxValue) && std::isfinite(info.defaultValue)
                && info.minValue < info.maxValue && info.defaultValue >= info.minValue
                && info.defaultValue <= info.maxValue,
            "Invalid parameter range or default"
        );
        float expectedMinimum = 0.0F;
        float expectedMaximum = 1.0F;
        float expectedDefault = 0.0F;
        if (id == 0) {
            expectedMinimum = -24.0F;
            expectedMaximum = 12.0F;
        } else if (id <= 3) {
            expectedMinimum = 20.0F;
            expectedMaximum = 20'000.0F;
            constexpr std::array crossoverDefaults {100.0F, 500.0F, 5000.0F};
            expectedDefault = crossoverDefaults[id - 1];
        } else if (id < 28) {
            switch ((id - 4) % 6) {
                case 0:
                case 1:
                    expectedMinimum = -60.0F;
                    expectedMaximum = 12.0F;
                    break;
                case 2:
                    expectedMaximum = 2.0F;
                    expectedDefault = 1.0F;
                    break;
                case 3:
                    expectedMaximum = 200.0F;
                    break;
                case 4:
                    expectedMinimum = -100.0F;
                    expectedMaximum = 100.0F;
                    break;
                case 5:
                    break;
                default:
                    throw std::runtime_error("Invalid band parameter field");
            }
        } else if (id == 31 || id == 32) {
            // Full-band Mid and Side gains share the band trim range.
            expectedMinimum = -60.0F;
            expectedMaximum = 12.0F;
        } else if (id == 33) {
            // Full-band Width shares the band Width range.
            expectedMaximum = 2.0F;
            expectedDefault = 1.0F;
        }
        // The native float-skew frequency default returns through its float normalized host representation.
        // Bound only frequency round trips by float precision, not the gain, percentage, or switch contracts.
        const auto defaultTolerance = id >= 1 && id <= 3
            ? std::max(1.0F, std::abs(expectedDefault)) * std::numeric_limits<float>::epsilon() * 8.0F
            : 1.0e-5F;
        require(
            std::abs(info.minValue - expectedMinimum) < 1.0e-5F && std::abs(info.maxValue - expectedMaximum) < 1.0e-5F
                && std::abs(info.defaultValue - expectedDefault) <= defaultTolerance,
            fmt::format("Parameter {} does not match its independent plain-unit range/default", id)
        );
        const auto requiredFlags = kAudioUnitParameterFlag_IsReadable | kAudioUnitParameterFlag_IsWritable;
        require((info.flags & requiredFlags) == requiredFlags, "A sound parameter is not readable and writable");
        const auto choice = id == PHASE_PARAMETER || id == SLOPE_PARAMETER;
        require(
            ((info.flags & kAudioUnitParameterFlag_NonRealTime) != 0) == choice,
            fmt::format("Only the choices stay out of automation, not parameter {}", id)
        );
        result[id] = info;
    }
    fmt::print("PASS metadata IDs 0..47 and stable names\n");
    return result;
}

/// Requires both choices to list their names in index order, and a parameter without names to report none.
void checkChoiceNames(AudioUnit unit)
{
    const auto names = [&](AudioUnitParameterID parameterId) {
        const PropertyList strings(
            property<CFArrayRef>(unit, kAudioUnitProperty_ParameterValueStrings, kAudioUnitScope_Global, parameterId)
        );
        const auto* const array = static_cast<CFArrayRef>(strings.get());
        std::vector<std::string> result;
        for (CFIndex index = 0; index < CFArrayGetCount(array); ++index) {
            result.push_back(stringValue(static_cast<CFStringRef>(CFArrayGetValueAtIndex(array, index))));
        }
        return result;
    };
    require(names(PHASE_PARAMETER) == std::vector<std::string> {"Linear", "Minimum"}, "Unexpected Phase names");
    require(names(SLOPE_PARAMETER) == std::vector<std::string> {"24 dB/oct", "48 dB/oct"}, "Unexpected Slope names");
    CFArrayRef missing = nullptr;
    auto bytes = static_cast<UInt32>(sizeof(missing));
    require(
        AudioUnitGetProperty(
            unit,
            kAudioUnitProperty_ParameterValueStrings,
            kAudioUnitScope_Global,
            0,
            static_cast<void*>(&missing),
            &bytes
        ) != noErr,
        "Output Gain must not list names"
    );
    fmt::print("PASS Phase and Slope names\n");
}

/// Fills callback buffers from preallocated source planes, without allocation, locking, or diagnostics.
OSStatus pullInput(
    void* context,
    AudioUnitRenderActionFlags* /*flags*/,
    [[maybe_unused]] const AudioTimeStamp* timestamp,
    [[maybe_unused]] UInt32 bus,
    UInt32 frames,
    AudioBufferList* buffers
)
{
    auto& input = *static_cast<Input*>(context);
    if (buffers->mNumberBuffers != input.channels || input.offset + frames > input.planes[0].size()) {
        return kAudio_ParamError;
    }
    for (UInt32 channel = 0; channel < input.channels; ++channel) {
        auto& buffer = buffers->mBuffers[channel];
        buffer.mNumberChannels = 1;
        buffer.mDataByteSize = frames * static_cast<UInt32>(sizeof(float));
        buffer.mData = std::span(input.planes[channel]).subspan(input.offset).data();
    }
    return noErr;
}

/// Configures one matching mono/stereo noninterleaved float layout while the unit is stopped.
void configure(AudioUnit unit, UInt32 channels, Input& input)
{
    AudioStreamBasicDescription format {};
    format.mSampleRate = SAMPLE_RATE;
    format.mFormatID = kAudioFormatLinearPCM;
    format.mFormatFlags = static_cast<AudioFormatFlags>(kAudioFormatFlagsNativeFloatPacked)
        | static_cast<AudioFormatFlags>(kAudioFormatFlagIsNonInterleaved);
    format.mBytesPerPacket = sizeof(float);
    format.mFramesPerPacket = 1;
    format.mBytesPerFrame = sizeof(float);
    format.mChannelsPerFrame = channels;
    format.mBitsPerChannel = 32;
    setProperty(unit, kAudioUnitProperty_StreamFormat, format, kAudioUnitScope_Input);
    setProperty(unit, kAudioUnitProperty_StreamFormat, format, kAudioUnitScope_Output);
    setProperty(unit, kAudioUnitProperty_MaximumFramesPerSlice, BLOCK_FRAMES);
    input.channels = channels;
    const AURenderCallbackStruct callback {.inputProc = pullInput, .inputProcRefCon = &input};
    setProperty(unit, kAudioUnitProperty_SetRenderCallback, callback, kAudioUnitScope_Input);
}

/// Saves a retained state dictionary off the audio thread, preserving ownership through restore.
PropertyList saveState(AudioUnit unit)
{
    CFPropertyListRef state = nullptr;
    auto bytes = static_cast<UInt32>(sizeof(state));
    check(
        AudioUnitGetProperty(
            unit, kAudioUnitProperty_ClassInfo, kAudioUnitScope_Global, 0, static_cast<void*>(&state), &bytes
        ),
        "state save"
    );
    require(state != nullptr && CFGetTypeID(state) == CFDictionaryGetTypeID(), "State is not a dictionary");
    return PropertyList(state);
}

/// Sets one plain-unit native parameter outside rendering.
void setParameter(AudioUnit unit, AudioUnitParameterID parameterId, AudioUnitParameterValue value)
{
    check(AudioUnitSetParameter(unit, parameterId, kAudioUnitScope_Global, 0, value, 0), "parameter write");
}

/// Reads one native plain-unit parameter, checking a state recall did not merely return success.
float parameter(AudioUnit unit, AudioUnitParameterID parameterId)
{
    AudioUnitParameterValue value = 0;
    check(AudioUnitGetParameter(unit, parameterId, kAudioUnitScope_Global, 0, &value), "parameter read");
    return value;
}

/// Restores a state dictionary and returns the component's status without throwing.
OSStatus restoreStatus(AudioUnit unit, CFPropertyListRef state)
{
    return AudioUnitSetProperty(
        unit,
        kAudioUnitProperty_ClassInfo,
        kAudioUnitScope_Global,
        0,
        static_cast<const void*>(&state),
        static_cast<UInt32>(sizeof(state))
    );
}

/// Requires save and restore to work on an uninitialized instance, as hosts load sessions before initializing.
/// The restored state must change an audible parameter, so a no-op restore cannot pass.
void checkUninitializedState(AudioUnit unit, CFPropertyListRef changedState, float expectedGain)
{
    const auto saved = saveState(unit);
    check(restoreStatus(unit, changedState), "uninitialized state restore");
    require(std::abs(parameter(unit, 0) - expectedGain) < 1.0e-5F, "Uninitialized state restore was not applied");
    check(restoreStatus(unit, static_cast<CFPropertyListRef>(saved.get())), "uninitialized state restore back");
    fmt::print("PASS uninitialized state save and restore\n");
}

/// Requires a malformed Rust state and a dictionary without it to be rejected, leaving parameters unchanged.
void checkRejectedState(AudioUnit unit, CFPropertyListRef validState)
{
    const auto before = parameter(unit, 0);
    const PropertyList corrupted(CFDictionaryCreateMutableCopy(nullptr, 0, static_cast<CFDictionaryRef>(validState)));
    auto* const dictionary = static_cast<CFMutableDictionaryRef>(const_cast<void*>(corrupted.get()));
    constexpr std::array<UInt8, 5> garbage {'{', 'b', 'a', 'd', '}'};
    const PropertyList data(CFDataCreate(nullptr, garbage.data(), static_cast<CFIndex>(garbage.size())));
    CFDictionarySetValue(dictionary, CFSTR("ImageControlRSState"), data.get());
    require(restoreStatus(unit, dictionary) != noErr, "Malformed Rust state was accepted");
    CFDictionaryRemoveValue(dictionary, CFSTR("ImageControlRSState"));
    require(restoreStatus(unit, dictionary) != noErr, "State without the Rust blob was accepted");
    require(std::abs(parameter(unit, 0) - before) < 1.0e-5F, "A rejected state changed a parameter");
    fmt::print("PASS malformed and incomplete states rejected without changes\n");
}

/// Renders the seeded input and compares every delayed output bit, including the latency drain.
/// Host buffers and source histories are allocated before the first callback.
void renderNeutral(AudioUnit unit, Input& input)
{
    std::array<std::array<float, BLOCK_FRAMES>, 2> output {};
    StereoBuffers buffers {.count = input.channels, .buffers = {}};
    constexpr auto totalFrames = SIGNAL_FRAMES + LATENCY_FRAMES;
    UInt32 random = 0x9e3779b9;
    for (auto& plane : input.planes) {
        plane.assign(totalFrames + BLOCK_FRAMES, 0.0F);
        for (UInt32 frame = 0; frame < SIGNAL_FRAMES; ++frame) {
            random ^= random << 13U;
            random ^= random >> 17U;
            random ^= random << 5U;
            plane[frame] = static_cast<float>(static_cast<std::int32_t>(random >> 8U) - 0x7fffff) * 0x1p-25F;
        }
    }
    for (UInt32 offset = 0; offset < totalFrames; offset += BLOCK_FRAMES) {
        const auto frames = std::min(BLOCK_FRAMES, totalFrames - offset);
        input.offset = offset;
        for (UInt32 channel = 0; channel < input.channels; ++channel) {
            buffers.buffers[channel] = {
                .mNumberChannels = 1,
                .mDataByteSize = frames * static_cast<UInt32>(sizeof(float)),
                .mData = output[channel].data(),
            };
        }
        AudioTimeStamp timestamp {};
        timestamp.mSampleTime = static_cast<double>(offset);
        timestamp.mFlags = kAudioTimeStampSampleTimeValid;
        AudioUnitRenderActionFlags flags = 0;
        check(
            AudioUnitRender(unit, &flags, &timestamp, 0, frames, reinterpret_cast<AudioBufferList*>(&buffers)), "render"
        );
        for (UInt32 channel = 0; channel < input.channels; ++channel) {
            for (UInt32 frame = 0; frame < frames; ++frame) {
                const auto absolute = offset + frame;
                const auto expected
                    = absolute < LATENCY_FRAMES ? 0.0F : input.planes[channel][absolute - LATENCY_FRAMES];
                require(
                    std::bit_cast<std::uint32_t>(output[channel][frame]) == std::bit_cast<std::uint32_t>(expected),
                    fmt::format("Neutral mismatch at channel {} sample {}", channel, absolute)
                );
            }
        }
    }
    fmt::print("PASS {}-channel neutral output, bit-exact latency and drain\n", input.channels);
}

/// Seeds a fresh nonzero delayed history immediately before reset, so a no-op reset cannot pass.
void dirtyHistory(AudioUnit unit, Input& input)
{
    std::array<std::array<float, BLOCK_FRAMES>, 2> output {};
    StereoBuffers buffers {.count = input.channels, .buffers = {}};
    for (UInt32 channel = 0; channel < input.channels; ++channel) {
        buffers.buffers[channel] = {
            .mNumberChannels = 1,
            .mDataByteSize = BLOCK_FRAMES * static_cast<UInt32>(sizeof(float)),
            .mData = output[channel].data(),
        };
    }
    input.offset = 0;
    AudioTimeStamp timestamp {};
    timestamp.mSampleTime = 30'000.0;
    timestamp.mFlags = kAudioTimeStampSampleTimeValid;
    AudioUnitRenderActionFlags flags = 0;
    check(
        AudioUnitRender(unit, &flags, &timestamp, 0, BLOCK_FRAMES, reinterpret_cast<AudioBufferList*>(&buffers)),
        "seed history before reset"
    );
}

/// Qualifies an initialized state round trip with an audible parameter changed in both directions.
PropertyList checkInitializedState(
    AudioUnit unit,
    Input& input,
    const std::array<AudioUnitParameterInfo, PARAMETER_COUNT>& parameters
)
{
    auto neutral = saveState(unit);
    setParameter(unit, 0, parameters[0].maxValue);
    // A zero-input render after the change also exercises saving state between renders.
    std::array<float, BLOCK_FRAMES> output {};
    AudioBufferList buffers {
        .mNumberBuffers = 1,
        .mBuffers
        = {{.mNumberChannels = 1, .mDataByteSize = static_cast<UInt32>(sizeof(output)), .mData = output.data()}},
    };
    if (input.channels == 1) {
        AudioTimeStamp timestamp {};
        timestamp.mFlags = kAudioTimeStampSampleTimeValid;
        timestamp.mSampleTime = SIGNAL_FRAMES + LATENCY_FRAMES + BLOCK_FRAMES;
        input.offset = SIGNAL_FRAMES + LATENCY_FRAMES;
        AudioUnitRenderActionFlags flags = 0;
        check(AudioUnitRender(unit, &flags, &timestamp, 0, BLOCK_FRAMES, &buffers), "state automation delivery");
    } else {
        // The round trip is performed once in mono. Stereo receives the same saved neutral state.
        throw std::runtime_error("State qualification requires its mono test instance");
    }
    const auto changed = saveState(unit);
    const auto* state = static_cast<CFPropertyListRef>(neutral.get());
    setProperty(unit, kAudioUnitProperty_ClassInfo, state);
    require(
        std::abs(parameter(unit, 0) - parameters[0].defaultValue) < 1.0e-5F, "Neutral state restore was not applied"
    );
    state = static_cast<CFPropertyListRef>(changed.get());
    setProperty(unit, kAudioUnitProperty_ClassInfo, state);
    require(std::abs(parameter(unit, 0) - parameters[0].maxValue) < 1.0e-5F, "Changed state restore was not applied");
    state = static_cast<CFPropertyListRef>(neutral.get());
    setProperty(unit, kAudioUnitProperty_ClassInfo, state);
    fmt::print("PASS initialized state round trip with changed Output\n");
    return neutral;
}

/// Opens the optional Cocoa editor, pumps native events briefly, and closes it twice on the main thread.
void checkEditor(AudioUnit unit)
{
    UInt32 bytes = 0;
    Boolean writable = 0u;
    check(
        AudioUnitGetPropertyInfo(unit, kAudioUnitProperty_CocoaUI, kAudioUnitScope_Global, 0, &bytes, &writable),
        "CocoaUI size"
    );
    require(bytes >= sizeof(AudioUnitCocoaViewInfo), "CocoaUI descriptor is missing");
    std::vector<std::byte> storage(bytes);
    auto* info = reinterpret_cast<AudioUnitCocoaViewInfo*>(storage.data());
    check(AudioUnitGetProperty(unit, kAudioUnitProperty_CocoaUI, kAudioUnitScope_Global, 0, info, &bytes), "CocoaUI");
    const PropertyList bundleURL(info->mCocoaAUViewBundleLocation);
    const auto classCount = (bytes - offsetof(AudioUnitCocoaViewInfo, mCocoaAUViewClass)) / sizeof(CFStringRef);
    require(classCount > 0, "CocoaUI has no view class");
    const auto className = stringValue(info->mCocoaAUViewClass[0]);
    for (std::size_t index = 0; index < classCount; ++index) {
        CFRelease(info->mCocoaAUViewClass[index]);
    }
    [NSApplication sharedApplication];
    NSString* const nativeClassName = [NSString stringWithUTF8String:className.c_str()];
    if (nativeClassName == nil) {
        throw std::runtime_error("Invalid native editor class name");
    }
    const Class viewClass = NSClassFromString(nativeClassName);
    require(viewClass != Nil && [viewClass conformsToProtocol:@protocol(AUCocoaUIBase)], "Invalid Cocoa view factory");
    // libobjc keeps one class per name in a host process, so the name carries the identity, version, and build.
    require(
        className.starts_with("ImageControlRS_Esgr_Egir_")
            && className.contains(
                fmt::format(
                    "_{}_",
                    [&] {
                        auto version = std::string(IMAGE_CONTROL_VERSION);
                        std::ranges::replace(version, '.', '_');
                        return version;
                    }()
                )
            ),
        fmt::format("Cocoa view factory '{}' is not identity- and version-unique", className)
    );
    for (int iteration = 0; iteration < 2; ++iteration) {
        const id<AUCocoaUIBase> factory = [[viewClass alloc] init];
        NSView* const view = [factory uiViewForAudioUnit:unit withSize:NSMakeSize(1000, 764)];
        require(view != nil, "Editor creation failed");
        NSWindow* const window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 1000, 764)
                                                             styleMask:NSWindowStyleMaskTitled
                                                               backing:NSBackingStoreBuffered
                                                                 defer:NO];
        [window setReleasedWhenClosed:NO];
        [window setContentView:view];
        [window orderFront:nil];
        [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.2]];
        require([[view subviews] count] == 1, "AU editor did not attach exactly one native child");
        require(![[[view subviews] objectAtIndex:0] isHidden], "AU editor child is hidden");
        [view setFrameSize:NSMakeSize(1100, 800)];
        [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.1]];
        require([[view subviews] count] == 1, "AU editor resize replaced or lost its native child");
        [window setContentView:nil];
        [window close];
    }
    fmt::print("PASS optional native editor open/close twice\n");
}

/// Disposes the component while its editor view is still open, then uses and removes the view.
/// The view must notice that its component is gone instead of touching freed state.
void checkEditorOutlivesComponent(AudioComponent component)
{
    NSView* view = nil;
    NSWindow* const window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 1000, 764)
                                                         styleMask:NSWindowStyleMaskTitled
                                                           backing:NSBackingStoreBuffered
                                                             defer:NO];
    [window setReleasedWhenClosed:NO];
    {
        const Unit unit(component);
        Input input;
        configure(unit.instance, 2, input);
        check(AudioUnitInitialize(unit.instance), "initialize for editor liveness");
        UInt32 bytes = 0;
        Boolean writable = 0u;
        check(
            AudioUnitGetPropertyInfo(
                unit.instance, kAudioUnitProperty_CocoaUI, kAudioUnitScope_Global, 0, &bytes, &writable
            ),
            "CocoaUI size"
        );
        std::vector<std::byte> storage(bytes);
        auto* info = reinterpret_cast<AudioUnitCocoaViewInfo*>(storage.data());
        check(
            AudioUnitGetProperty(unit.instance, kAudioUnitProperty_CocoaUI, kAudioUnitScope_Global, 0, info, &bytes),
            "CocoaUI"
        );
        const PropertyList bundleURL(info->mCocoaAUViewBundleLocation);
        const PropertyList classOwner(info->mCocoaAUViewClass[0]);
        const Class viewClass = NSClassFromString((__bridge NSString*)info->mCocoaAUViewClass[0]);
        const id<AUCocoaUIBase> factory = [[viewClass alloc] init];
        view = [factory uiViewForAudioUnit:unit.instance withSize:NSMakeSize(1000, 764)];
        require(view != nil, "Editor creation failed");
        [window setContentView:view];
        [window orderFront:nil];
        [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.2]];
    }
    [view setFrameSize:NSMakeSize(1100, 800)];
    [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.1]];
    [window setContentView:nil];
    [window close];
    view = nil;
    [[NSRunLoop currentRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:0.1]];
    fmt::print("PASS editor view outlives its disposed component safely\n");
}

/// Renders a seeded signal offline in blocks of `blockFrames`, optionally moving every crossover at a fixed frame.
/// Offline rendering designs kernels synchronously, so the output must not depend on the block size.
std::array<std::vector<float>, 2> renderOfflineCrossoverChange(
    AudioComponent component,
    UInt32 blockFrames,
    bool change
)
{
    const Unit unit(component);
    Input input;
    configure(unit.instance, 2, input);
    UInt32 offline = 1;
    setProperty(unit.instance, kAudioUnitProperty_OfflineRender, offline);
    require(property<UInt32>(unit.instance, kAudioUnitProperty_OfflineRender) == 1, "Offline render did not read back");
    // Neutral settings bypass the crossovers, so Band 1 Width is zero to make the crossover change audible.
    setParameter(unit.instance, 6, 0.0F);
    check(AudioUnitInitialize(unit.instance), "initialize offline");
    constexpr auto totalFrames = SIGNAL_FRAMES;
    UInt32 random = 0x2545f491;
    for (auto& plane : input.planes) {
        plane.assign(totalFrames + BLOCK_FRAMES, 0.0F);
        for (UInt32 frame = 0; frame < totalFrames; ++frame) {
            random ^= random << 13U;
            random ^= random >> 17U;
            random ^= random << 5U;
            plane[frame] = static_cast<float>(static_cast<std::int32_t>(random >> 8U) - 0x7fffff) * 0x1p-25F;
        }
    }
    std::array<std::vector<float>, 2> result {std::vector<float>(totalFrames), std::vector<float>(totalFrames)};
    StereoBuffers buffers {.count = 2, .buffers = {}};
    for (UInt32 offset = 0; offset < totalFrames; offset += blockFrames) {
        if (change && offset == CROSSOVER_CHANGE_FRAME) {
            setParameter(unit.instance, 1, 250.0F);
            setParameter(unit.instance, 2, 1200.0F);
            setParameter(unit.instance, 3, 8000.0F);
        }
        input.offset = offset;
        for (UInt32 channel = 0; channel < 2; ++channel) {
            buffers.buffers[channel] = {
                .mNumberChannels = 1,
                .mDataByteSize = blockFrames * static_cast<UInt32>(sizeof(float)),
                .mData = std::span(result[channel]).subspan(offset).data(),
            };
        }
        AudioTimeStamp timestamp {};
        timestamp.mSampleTime = static_cast<double>(offset);
        timestamp.mFlags = kAudioTimeStampSampleTimeValid;
        AudioUnitRenderActionFlags flags = 0;
        check(
            AudioUnitRender(
                unit.instance, &flags, &timestamp, 0, blockFrames, reinterpret_cast<AudioBufferList*>(&buffers)
            ),
            "offline render"
        );
    }
    return result;
}

/// Requires offline bounces with a crossover change to apply the change at once
/// and to be identical for different block sizes.
/// A background kernel design would miss the short bounce, so the unchanged render must differ.
void checkOfflineDeterminism(AudioComponent component)
{
    const auto large = renderOfflineCrossoverChange(component, BLOCK_FRAMES, true);
    const auto small = renderOfflineCrossoverChange(component, 32, true);
    const auto unchanged = renderOfflineCrossoverChange(component, BLOCK_FRAMES, false);
    require(large != unchanged, "The offline crossover change did not reach the output");
    for (std::size_t channel = 0; channel < 2; ++channel) {
        for (std::size_t frame = 0; frame < large[channel].size(); ++frame) {
            require(
                std::bit_cast<std::uint32_t>(large[channel][frame])
                    == std::bit_cast<std::uint32_t>(small[channel][frame]),
                fmt::format("Offline output depends on the block size at channel {} sample {}", channel, frame)
            );
        }
    }
    fmt::print("PASS offline crossover change is independent of the block size\n");
}

/// Renders on a second thread while this thread restores state, sets parameters, and resets.
/// Every call must return within the deadline, and every rendered sample must be finite.
void checkContention(AudioComponent component, CFPropertyListRef state)
{
    const Unit unit(component);
    Input input;
    configure(unit.instance, 2, input);
    check(AudioUnitInitialize(unit.instance), "initialize for contention");
    for (auto& plane : input.planes) {
        plane.assign(BLOCK_FRAMES * 2, 0.25F);
    }
    std::atomic<bool> stop {false};
    std::atomic<bool> finite {true};
    std::atomic<OSStatus> renderError {noErr};
    const auto started = std::chrono::steady_clock::now();
    std::thread renderer([&] {
        std::array<std::array<float, BLOCK_FRAMES>, 2> output {};
        StereoBuffers buffers {.count = 2, .buffers = {}};
        double sampleTime = 0.0;
        while (!stop.load()) {
            for (UInt32 channel = 0; channel < 2; ++channel) {
                buffers.buffers[channel] = {
                    .mNumberChannels = 1,
                    .mDataByteSize = BLOCK_FRAMES * static_cast<UInt32>(sizeof(float)),
                    .mData = output[channel].data(),
                };
            }
            input.offset = 0;
            AudioTimeStamp timestamp {};
            timestamp.mSampleTime = sampleTime;
            timestamp.mFlags = kAudioTimeStampSampleTimeValid;
            sampleTime += BLOCK_FRAMES;
            AudioUnitRenderActionFlags flags = 0;
            const auto status = AudioUnitRender(
                unit.instance, &flags, &timestamp, 0, BLOCK_FRAMES, reinterpret_cast<AudioBufferList*>(&buffers)
            );
            if (status != noErr) {
                renderError.store(status);
            }
            for (const auto& channel : output) {
                if (!std::ranges::all_of(channel, [](float sample) { return std::isfinite(sample); })) {
                    finite.store(false);
                }
            }
        }
    });
    for (int iteration = 0; iteration < 200; ++iteration) {
        (void)restoreStatus(unit.instance, state);
        (void)AudioUnitSetParameter(
            unit.instance, 0, kAudioUnitScope_Global, 0, static_cast<float>(iteration % 12) - 6.0F, 0
        );
        (void)AudioUnitSetParameter(
            unit.instance, 1, kAudioUnitScope_Global, 0, 100.0F + static_cast<float>(iteration), 0
        );
        (void)AudioUnitReset(unit.instance, kAudioUnitScope_Global, 0);
    }
    stop.store(true);
    renderer.join();
    require(std::chrono::steady_clock::now() - started < CONTENTION_DEADLINE, "Contended calls exceeded the deadline");
    require(renderError.load() == noErr, fmt::format("Contended render failed with OSStatus {}", renderError.load()));
    require(finite.load(), "Contended render produced a non-finite sample");
    fmt::print("PASS render contended by restore, automation, and reset\n");
}

/// Requires a slice above the maximum frame count to be refused,
/// and a scheduled burst to keep the newest value.
void checkSliceLimitsAndScheduledBurst(AudioComponent component)
{
    const Unit unit(component);
    Input input;
    configure(unit.instance, 1, input);
    check(AudioUnitInitialize(unit.instance), "initialize for slice limits");
    input.planes[0].assign(BLOCK_FRAMES * 4, 0.0F);
    std::vector<float> output(BLOCK_FRAMES * 2, 1.0F);
    AudioBufferList buffers {
        .mNumberBuffers = 1,
        .mBuffers
        = {{.mNumberChannels = 1,
            .mDataByteSize = static_cast<UInt32>(output.size() * sizeof(float)),
            .mData = output.data()}},
    };
    AudioTimeStamp timestamp {};
    timestamp.mFlags = kAudioTimeStampSampleTimeValid;
    AudioUnitRenderActionFlags flags = 0;
    require(
        AudioUnitRender(unit.instance, &flags, &timestamp, 0, BLOCK_FRAMES * 2, &buffers)
            == kAudioUnitErr_TooManyFramesToProcess,
        "An oversized slice was not refused"
    );
    std::array<AudioUnitParameterEvent, 200> events {};
    for (std::size_t index = 0; index < events.size(); ++index) {
        auto& event = events[index];
        event.scope = kAudioUnitScope_Global;
        event.element = 0;
        event.parameter = 0;
        event.eventType = kParameterEvent_Immediate;
        event.eventValues.immediate.bufferOffset = static_cast<UInt32>(index % BLOCK_FRAMES);
        event.eventValues.immediate.value = -20.0F + static_cast<float>(index) * 0.1F;
    }
    check(
        AudioUnitScheduleParameters(unit.instance, events.data(), static_cast<UInt32>(events.size())), "scheduled burst"
    );
    buffers.mBuffers[0].mDataByteSize = BLOCK_FRAMES * static_cast<UInt32>(sizeof(float));
    check(
        AudioUnitRender(unit.instance, &flags, &timestamp, 0, BLOCK_FRAMES, &buffers), "render after scheduled burst"
    );
    require(
        std::abs(parameter(unit.instance, 0) - events.back().eventValues.immediate.value) < 1.0e-4F,
        "Scheduled burst lost its newest value"
    );
    fmt::print("PASS oversized slice refused and scheduled burst keeps the newest value\n");
}

/// Records a latency notification, reading the latency as a host does inside its listener.
void recordLatency(
    void* context,
    AudioUnit unit,
    AudioUnitPropertyID /*propertyId*/,
    AudioUnitScope /*scope*/,
    AudioUnitElement /*element*/
)
{
    auto& reports = *static_cast<LatencyReports*>(context);
    Float64 seconds = 0.0;
    auto bytes = static_cast<UInt32>(sizeof(seconds));
    if (AudioUnitGetProperty(unit, kAudioUnitProperty_Latency, kAudioUnitScope_Global, 0, &seconds, &bytes) == noErr) {
        reports.frames = seconds * SAMPLE_RATE;
    }
    reports.onMainThread = reports.onMainThread && CFRunLoopGetCurrent() == CFRunLoopGetMain();
    ++reports.count;
}

/// Requires every Phase change to report its latency without an open editor.
/// Changes and restores on the main thread report at once, and the main run loop delivers a change of another thread.
void checkLatencyReports(AudioComponent component)
{
    const Unit unit(component);
    Input input;
    configure(unit.instance, 2, input);
    check(AudioUnitInitialize(unit.instance), "initialize for latency reports");
    const auto linear = saveState(unit.instance);
    LatencyReports reports;
    check(
        AudioUnitAddPropertyListener(unit.instance, kAudioUnitProperty_Latency, recordLatency, &reports),
        "latency listener"
    );
    const auto requireReport = [&](int count, double frames, std::string_view change) {
        require(
            reports.count == count && std::abs(reports.frames - frames) < 1.0e-6,
            fmt::format("{} left {} reports, the last of {} frames", change, reports.count, reports.frames)
        );
    };
    setParameter(unit.instance, SLOPE_PARAMETER, 1.0F);
    requireReport(0, -1.0, "Slope");
    setParameter(unit.instance, PHASE_PARAMETER, 1.0F);
    requireReport(1, 0.0, "Minimum");
    require(property<Float64>(unit.instance, kAudioUnitProperty_TailTime) == 0.0, "Minimum phase has no tail");
    check(restoreStatus(unit.instance, static_cast<CFPropertyListRef>(linear.get())), "linear-phase restore");
    requireReport(2, LATENCY_FRAMES, "A state restore");
    std::thread([&] { setParameter(unit.instance, PHASE_PARAMETER, 1.0F); }).join();
    const auto started = std::chrono::steady_clock::now();
    while (reports.count < 3 && std::chrono::steady_clock::now() - started < REPORT_DEADLINE) {
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, 0u);
    }
    requireReport(3, 0.0, "A change of another thread");
    require(reports.onMainThread, "A latency report left the main thread");
    check(
        AudioUnitRemovePropertyListenerWithUserData(unit.instance, kAudioUnitProperty_Latency, recordLatency, &reports),
        "remove latency listener"
    );
    fmt::print("PASS Phase latency reports without an editor\n");
}

/// Counts the notifications of a property.
void countNotification(
    void* context,
    AudioUnit /*unit*/,
    AudioUnitPropertyID /*propertyId*/,
    AudioUnitScope /*scope*/,
    AudioUnitElement /*element*/
)
{
    ++*static_cast<int*>(context);
}

/// Requires the bypass property of the host and the Bypass parameter to follow each other, whichever was set last,
/// and a notification of the property for every change of the parameter.
void checkBypass(AudioComponent component)
{
    const Unit unit(component);
    int notifications = 0;
    check(
        AudioUnitAddPropertyListener(unit.instance, kAudioUnitProperty_BypassEffect, countNotification, &notifications),
        "bypass listener"
    );
    const auto requireBypass = [&](bool bypassed, std::string_view change) {
        require(
            (property<UInt32>(unit.instance, kAudioUnitProperty_BypassEffect) != 0) == bypassed,
            fmt::format("{} left another bypass property", change)
        );
        require(
            (parameter(unit.instance, BYPASS_PARAMETER) >= 0.5F) == bypassed,
            fmt::format("{} left another Bypass parameter", change)
        );
    };
    const auto requireNotification = [&](std::string_view change) {
        require(std::exchange(notifications, 0) > 0, fmt::format("{} did not report the bypass property", change));
    };
    requireBypass(false, "Creation");
    setProperty(unit.instance, kAudioUnitProperty_BypassEffect, UInt32 {1});
    requireBypass(true, "The property");
    requireNotification("The property");
    setParameter(unit.instance, BYPASS_PARAMETER, 0.0F);
    requireBypass(false, "The parameter");
    requireNotification("The parameter");
    // The property was last set to the same value, but the parameter has changed since.
    setProperty(unit.instance, kAudioUnitProperty_BypassEffect, UInt32 {1});
    requireBypass(true, "The repeated property");
    requireNotification("The repeated property");
    std::thread([&] { setParameter(unit.instance, BYPASS_PARAMETER, 0.0F); }).join();
    const auto started = std::chrono::steady_clock::now();
    while (notifications == 0 && std::chrono::steady_clock::now() - started < REPORT_DEADLINE) {
        CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.01, 0u);
    }
    requireBypass(false, "A change of another thread");
    requireNotification("A change of another thread");
    check(
        AudioUnitRemovePropertyListenerWithUserData(
            unit.instance, kAudioUnitProperty_BypassEffect, countNotification, &notifications
        ),
        "remove bypass listener"
    );
    fmt::print("PASS bypass property and parameter follow each other\n");
}

/// Runs independent layout instances,
/// then the offline, contention, slice-limit, latency, bypass, and editor lifetime cases.
void qualify(AudioComponent component, bool editor)
{
    PropertyList saved;
    PropertyList changed;
    float changedGain {0.0F};
    for (UInt32 channels = 1; channels <= 2; ++channels) {
        const Unit unit(component);
        const auto parameters = metadata(unit.instance);
        checkChoiceNames(unit.instance);
        Input input;
        configure(unit.instance, channels, input);
        if (changed != nullptr) {
            checkUninitializedState(unit.instance, static_cast<CFPropertyListRef>(changed.get()), changedGain);
        }
        for (UInt32 id = 0; id < PARAMETER_COUNT; ++id) {
            setParameter(unit.instance, id, parameters[id].defaultValue);
        }
        check(AudioUnitInitialize(unit.instance), "initialize");
        const auto latency = property<Float64>(unit.instance, kAudioUnitProperty_Latency);
        require(
            std::abs(latency * SAMPLE_RATE - static_cast<double>(LATENCY_FRAMES)) < 1.0e-6,
            "Expected 4352-sample latency at 48 kHz"
        );
        renderNeutral(unit.instance, input);
        if (channels == 1) {
            saved = checkInitializedState(unit.instance, input, parameters);
            setParameter(unit.instance, 0, parameters[0].maxValue);
            changed = saveState(unit.instance);
            changedGain = parameters[0].maxValue;
            check(
                restoreStatus(unit.instance, static_cast<CFPropertyListRef>(saved.get())),
                "restore neutral after capture"
            );
            checkRejectedState(unit.instance, static_cast<CFPropertyListRef>(saved.get()));
            if (editor) {
                checkEditor(unit.instance);
            }
        }
        dirtyHistory(unit.instance, input);
        check(AudioUnitReset(unit.instance, kAudioUnitScope_Global, 0), "reset after nonzero history");
        renderNeutral(unit.instance, input);
        check(AudioUnitUninitialize(unit.instance), "uninitialize");
        checkUninitializedState(unit.instance, static_cast<CFPropertyListRef>(changed.get()), changedGain);
    }
    checkOfflineDeterminism(component);
    checkContention(component, static_cast<CFPropertyListRef>(changed.get()));
    checkSliceLimitsAndScheduledBurst(component);
    checkLatencyReports(component);
    checkBypass(component);
    if (editor) {
        checkEditorOutlivesComponent(component);
    }
}

/// Parses a narrow host command line, keeping editor qualification opt-in for desktop sessions.
int run(std::span<char*> arguments)
{
    std::filesystem::path bundle;
    bool editor = false;
    for (std::size_t index = 1; index < arguments.size(); ++index) {
        const std::string_view argument(arguments[index]);
        if (argument == "-h" || argument == "--help") {
            fmt::print(
                "Usage: ImageControlRSAUHost -b|--bundle <absolute.component> [-e|--editor]\n"
                "Loads only this bundle. Registers its factory in this process only, never in the installed registry.\n"
            );
            return 0;
        }
        if ((argument == "-b" || argument == "--bundle") && index + 1 < arguments.size()) {
            bundle = arguments[++index];
        } else if (argument == "-e" || argument == "--editor") {
            editor = true;
        } else {
            throw std::runtime_error(fmt::format("Unknown or incomplete option: {}", argument));
        }
    }
    PropertyList bundleOwner;
    auto* const component = loadBundle(bundle, bundleOwner);
    qualify(component, editor);
    fmt::print("PASS bounded AU functional contracts\n");
    // CFBundle is retained by process-local registration until process exit.
    // Arbitrary module unload is not tested.
    [[maybe_unused]] const auto* processLifetimeBundle = bundleOwner.release();
    return 0;
}

}  // namespace
}  // namespace esgrove::image_control::test

/// Runs the native qualification inside a main-thread autorelease pool, with bounded CTest process lifetime.
int main(int argc, char* argv[])
{
    @autoreleasepool {
        try {
            return esgrove::image_control::test::run(std::span(argv, static_cast<std::size_t>(argc)));
        } catch (const std::exception& error) {
            fmt::print(stderr, "FAIL {}\n", error.what());
            return 1;
        }
    }
}
