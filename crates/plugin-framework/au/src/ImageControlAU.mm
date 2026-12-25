/// ImageControlAU is the native AUv2 effect component of a Rust plugin, built on Apple's AudioUnitSDK.
/// The SDK owns Audio Unit dispatch, stream formats, and the class-info container.
/// Parameters, state, processing, and the editor stay in Rust behind the versioned callback table.
/// The component never installs an SDK mutex, so no host entry point waits on another.
/// The build selects the plugin, `ImageControl RS` or `MS Control RS`, through the `IMAGE_CONTROL_AU_*` definitions.
/// Hosts learn of a changed latency and bypass on the main thread, at once or through a timer on the main run loop.

#include "ImageControlAUBridge.h"
#include "ImageControlAUTable.h"
#include <AudioToolbox/AudioToolbox.h>
#include <AudioUnitSDK/AUEffectBase.h>
#include <AudioUnitSDK/AUPlugInDispatch.h>
#include <CoreFoundation/CoreFoundation.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <bit>
#include <cstdint>
#include <cstring>
#include <memory>
#include <mutex>
#include <pthread.h>
#include <span>
#include <stdexcept>
#include <utility>

namespace esgrove::image_control::au
{
namespace
{
/// Number of stable parameters, which is also the capacity of the per-render event slots.
constexpr UInt32 PARAMETER_COUNT {48};
/// Bypass parameter, which the host's bypass property reads and writes, so the latency never changes.
constexpr UInt32 BYPASS_PARAMETER {IMAGE_CONTROL_AU_BYPASS_PARAMETER};
/// Room for every pairing of a mono or stereo input with a mono or stereo output.
constexpr UInt32 MAXIMUM_LAYOUTS {4};
/// Highest channel count of either bus.
constexpr UInt32 MAXIMUM_CHANNELS {2};

/// Longest usual delay in seconds until a latency or bypass change on another thread reaches the host.
constexpr CFTimeInterval TIMING_INTERVAL {0.05};

/// Newest pending value of one parameter for the next render, written only on the render thread.
struct PendingEvent {
    /// Plain-unit value.
    double value {0.0};
    /// Frame offset within the slice that schedules it.
    UInt32 offset {0};
    /// Whether the slot holds a value for the next render.
    bool pending {false};
};

/// Returns the class-info key that stores the Rust state blob.
CFStringRef stateKey()
{
    return CFSTR(IMAGE_CONTROL_AU_STATE_KEY);
}

/// Returns the bundle's Rust table after checking its magic, version, and size.
const Table& checkedTable()
{
    const auto* const table = IMAGE_CONTROL_AU_TABLE_FUNCTION();
    if (table == nullptr || table->magic != TABLE_MAGIC || table->version != TABLE_VERSION
        || table->size != sizeof(Table) || table->parameterCount != PARAMETER_COUNT)
    {
        throw std::runtime_error(IMAGE_CONTROL_AU_NAME " callback table does not match this component");
    }
    return *table;
}

/// Maps a Rust table status to the closest Audio Unit error.
constexpr OSStatus toOSStatus(Status status)
{
    switch (status) {
        case Status::ok:
            return noErr;
        case Status::invalidArgument:
            return kAudioUnitErr_InvalidParameter;
        case Status::busy:
            return kAudioUnitErr_CannotDoInCurrentContext;
        case Status::invalidState:
            return kAudioUnitErr_InvalidPropertyValue;
        case Status::panicked:
            return kAudioUnitErr_FailedInitialization;
    }
    return kAudio_ParamError;
}

/// Maps a Rust parameter kind to its Audio Unit unit.
constexpr AudioUnitParameterUnit toUnit(ParameterKind kind)
{
    switch (kind) {
        case ParameterKind::decibels:
            return kAudioUnitParameterUnit_Decibels;
        case ParameterKind::hertz:
            return kAudioUnitParameterUnit_Hertz;
        case ParameterKind::ratio:
            return kAudioUnitParameterUnit_Generic;
        case ParameterKind::percent:
            return kAudioUnitParameterUnit_Percent;
        case ParameterKind::toggle:
            return kAudioUnitParameterUnit_Boolean;
        case ParameterKind::choice:
            return kAudioUnitParameterUnit_Indexed;
    }
    return kAudioUnitParameterUnit_Generic;
}

/// Whether the caller may notify host listeners, which expect the main thread.
bool onMainThread()
{
    return pthread_main_np() != 0;
}
}  // namespace

class Component;

/// Connects the main run loop's timer with its component, which the host may dispose on any thread.
struct TimingWatch {
    /// Held during a report, so a disposal on another thread waits for it.
    /// A host may also dispose the component from inside the report.
    std::recursive_mutex mutex;
    /// Component to report for, or null after its disposal.
    Component* component {nullptr};
};

/// The effect of the selected plugin. One instance owns one Rust instance for its whole lifetime.
class Component final : public ausdk::AUEffectBase
{
public:
    explicit Component(AudioComponentInstance audioUnit);
    ~Component() override;
    Component(const Component&) = delete;
    Component& operator=(const Component&) = delete;
    Component(Component&&) = delete;
    Component& operator=(Component&&) = delete;

    OSStatus Initialize() override;
    void Cleanup() override;
    OSStatus Reset(AudioUnitScope scope, AudioUnitElement element) override;
    OSStatus GetPropertyInfo(
        AudioUnitPropertyID propertyId,
        AudioUnitScope scope,
        AudioUnitElement element,
        UInt32& dataSize,
        bool& writable
    ) override;
    OSStatus GetProperty(
        AudioUnitPropertyID propertyId,
        AudioUnitScope scope,
        AudioUnitElement element,
        void* data
    ) override;
    OSStatus SetProperty(
        AudioUnitPropertyID propertyId,
        AudioUnitScope scope,
        AudioUnitElement element,
        const void* data,
        UInt32 dataSize
    ) override;
    OSStatus GetParameterList(AudioUnitScope scope, AudioUnitParameterID* parameters, UInt32& count) override;
    OSStatus GetParameterInfo(
        AudioUnitScope scope,
        AudioUnitParameterID parameterId,
        AudioUnitParameterInfo& info
    ) override;
    OSStatus GetParameterValueStrings(
        AudioUnitScope scope,
        AudioUnitParameterID parameterId,
        CFArrayRef* strings
    ) override;
    OSStatus GetParameter(
        AudioUnitParameterID parameterId,
        AudioUnitScope scope,
        AudioUnitElement element,
        AudioUnitParameterValue& value
    ) noexcept AUSDK_RTSAFE override;
    OSStatus SetParameter(
        AudioUnitParameterID parameterId,
        AudioUnitScope scope,
        AudioUnitElement element,
        AudioUnitParameterValue value,
        UInt32 bufferOffset
    ) noexcept AUSDK_RTSAFE override;
    OSStatus ScheduleParameter(const AudioUnitParameterEvent* events, UInt32 count) noexcept AUSDK_RTSAFE override;
    OSStatus SaveState(CFPropertyListRef* state) override;
    OSStatus RestoreState(CFPropertyListRef state) override;
    OSStatus Render(
        AudioUnitRenderActionFlags& flags,
        const AudioTimeStamp& timestamp,
        UInt32 frames
    ) noexcept AUSDK_RTSAFE override;
    Float64 GetLatency() noexcept AUSDK_RTSAFE override;
    Float64 GetTailTime() noexcept AUSDK_RTSAFE override;
    bool SupportsTail() noexcept AUSDK_RTSAFE override;
    UInt32 SupportedNumChannels(const AUChannelInfo** channelLayouts) override;

private:
    /// Records the newest value of a parameter for the current render.
    void schedule(AudioUnitParameterID parameterId, AudioUnitParameterValue value, UInt32 offset) noexcept AUSDK_RTSAFE;
    /// Whether the Bypass parameter is on, which is also the value of the host's bypass property.
    [[nodiscard]] bool isBypassed() const;
    /// Applies the host's bypass property to the Bypass parameter.
    OSStatus setBypassed(bool bypassed);
    /// Notifies the host of a bypass and a latency that differ from the last reports. Main thread only.
    void publishChanges();
    /// Notifies the host of a bypass that differs from the last report. Main thread only.
    void publishBypass();
    /// Notifies the host of a latency that differs from the last report. Main thread only.
    void publishTiming();
    /// Reports a change that another thread made.
    static void onTimingTimer(CFRunLoopTimerRef timer, void* info);
    /// Adds the repeating timer to the main run loop.
    void startTimingTimer();

    /// Static Rust table of this bundle.
    const Table& table;
    /// Rust instance, destroyed first in the destructor.
    const Instance* instance {nullptr};
    /// Supported arrangements that the Rust table lists.
    std::array<AUChannelInfo, MAXIMUM_LAYOUTS> layouts {};
    /// Number of used entries of `layouts`.
    UInt32 layoutCount {0};
    /// Whether the host selected offline rendering.
    bool offline {false};
    /// Bypass of the last report. Main thread only.
    bool reportedBypass {false};
    /// Latency in samples of the last report. Main thread only.
    std::uint32_t reportedLatency {0};
    /// Sample rate of the last report. Main thread only.
    double reportedSampleRate {0.0};
    /// Shared with the timer, which may outlive this object.
    std::shared_ptr<TimingWatch> timingWatch {std::make_shared<TimingWatch>()};
    /// Timer that reports the changes of other threads.
    CFRunLoopTimerRef timingTimer {nullptr};
    /// Sample rate of the last preparation.
    std::atomic<double> preparedSampleRate {0.0};
    /// Newest value per parameter scheduled for the next render. Render-thread only.
    std::array<PendingEvent, PARAMETER_COUNT> pending {};
};

/// Creates the Rust instance after checking the table, so a mismatched build fails instance creation.
/// Processing is out of place, because pulled input buffers may belong to the host and must stay unchanged.
Component::Component(AudioComponentInstance audioUnit) :
    AUEffectBase(audioUnit, false),
    table(checkedTable()),
    instance(table.create())
{
    if (instance == nullptr) {
        throw std::runtime_error(IMAGE_CONTROL_AU_NAME " could not create its Rust instance");
    }
    BusLayout layout {};
    while (layoutCount < MAXIMUM_LAYOUTS && table.busLayout(layoutCount, &layout) == Status::ok) {
        layouts[layoutCount++] = {
            .inChannels = static_cast<SInt16>(layout.inputChannels),
            .outChannels = static_cast<SInt16>(layout.outputChannels),
        };
    }
    SetWantsRenderThreadID(true);
    startTimingTimer();
}

/// Stops the timer, then destroys the Rust instance, which invalidates its editor token.
Component::~Component()
{
    {
        const std::scoped_lock lock(timingWatch->mutex);
        timingWatch->component = nullptr;
    }
    if (timingTimer != nullptr) {
        CFRunLoopTimerInvalidate(timingTimer);
        CFRelease(timingTimer);
    }
    table.destroy(instance);
}

/// Adds a timer that holds only the watch, so a callback after the disposal finds no component.
/// The timer copies the shared pointer when it is created and again for each callback.
/// Without the second copy, a disposal on another thread could free the one that a starting callback reads.
void Component::startTimingTimer()
{
    timingWatch->component = this;
    CFRunLoopTimerContext context {
        .version = 0,
        .info = &timingWatch,
        .retain = [](const void* info) -> const void* {
            return new std::shared_ptr<TimingWatch>(*static_cast<const std::shared_ptr<TimingWatch>*>(info));
        },
        .release = [](const void* info) { delete static_cast<const std::shared_ptr<TimingWatch>*>(info); },
        .copyDescription = nullptr,
    };
    timingTimer = CFRunLoopTimerCreate(
        nullptr, CFAbsoluteTimeGetCurrent() + TIMING_INTERVAL, TIMING_INTERVAL, 0, 0, onTimingTimer, &context
    );
    if (timingTimer == nullptr) {
        return;
    }
    CFRunLoopAddTimer(CFRunLoopGetMain(), timingTimer, kCFRunLoopCommonModes);
}

/// Runs on the main thread without an open editor. The copied watch outlives a disposal inside the report.
void Component::onTimingTimer(CFRunLoopTimerRef /*timer*/, void* info)
{
    const auto watch = *static_cast<const std::shared_ptr<TimingWatch>*>(info);
    const std::scoped_lock lock(watch->mutex);
    if (watch->component != nullptr) {
        watch->component->publishBypass();
    }
    // The host may have disposed the component inside the first report.
    if (watch->component != nullptr) {
        watch->component->publishTiming();
    }
}

/// Reads the parameter instead of the SDK's own flag, which only a change of the property would update.
bool Component::isBypassed() const
{
    double value {0.0};
    return table.getParameter(instance, BYPASS_PARAMETER, &value) == Status::ok && value >= 0.5;
}

/// Sets the latency-preserving parameter instead of skipping processing, and tells the listeners of the parameter.
/// Processing continues while bypassed, so nothing needs a reset when the bypass ends.
OSStatus Component::setBypassed(bool bypassed)
{
    if (bypassed == isBypassed()) {
        return noErr;
    }
    const auto status = table.setParameter(instance, BYPASS_PARAMETER, bypassed ? 1.0 : 0.0);
    if (status != Status::ok) {
        return toOSStatus(status);
    }
    const AudioUnitParameter parameter {
        .mAudioUnit = GetComponentInstance(),
        .mParameterID = BYPASS_PARAMETER,
        .mScope = kAudioUnitScope_Global,
        .mElement = 0,
    };
    (void)AUParameterListenerNotify(nullptr, nullptr, &parameter);
    if (onMainThread()) {
        publishChanges();
    }
    return noErr;
}

/// Reports from inside a call of the host, which keeps the component alive until the call returns.
void Component::publishChanges()
{
    publishBypass();
    publishTiming();
}

/// Compares the parameter with the last report, so a change that was taken back is not reported.
void Component::publishBypass()
{
    const bool bypassed = isBypassed();
    if (std::exchange(reportedBypass, bypassed) != bypassed) {
        PropertyChanged(kAudioUnitProperty_BypassEffect, kAudioUnitScope_Global, 0);
    }
}

/// Compares the current latency with the last report, so a change that was taken back is not reported
/// and an older report never follows a newer one.
void Component::publishTiming()
{
    Prepared timing {};
    if (table.timing(instance, &timing) != Status::ok) {
        return;
    }
    const auto rate = preparedSampleRate.load();
    if (timing.latencySamples == reportedLatency
        && std::bit_cast<std::uint64_t>(rate) == std::bit_cast<std::uint64_t>(reportedSampleRate))
    {
        return;
    }
    reportedLatency = timing.latencySamples;
    reportedSampleRate = rate;
    PropertyChanged(kAudioUnitProperty_Latency, kAudioUnitScope_Global, 0);
    PropertyChanged(kAudioUnitProperty_TailTime, kAudioUnitScope_Global, 0);
}

/// Checks the channel layout through the SDK, then prepares Rust processing for the negotiated format.
OSStatus Component::Initialize()
{
    const auto result = AUEffectBase::Initialize();
    if (result != noErr) {
        return result;
    }
    const auto& format = Output(0).GetStreamFormat();
    Prepared prepared {};
    const auto status = table.prepare(
        instance,
        format.mSampleRate,
        Input(0).GetStreamFormat().mChannelsPerFrame,
        format.mChannelsPerFrame,
        GetMaxFramesPerSlice(),
        &prepared
    );
    if (status != Status::ok) {
        AUEffectBase::Cleanup();
        return kAudioUnitErr_FailedInitialization;
    }
    preparedSampleRate.store(format.mSampleRate);
    pending = {};
    if (onMainThread()) {
        publishTiming();
    }
    return noErr;
}

/// Releases Rust processing histories while keeping parameters, state, and an open editor.
void Component::Cleanup()
{
    (void)table.release(instance);
    AUEffectBase::Cleanup();
}

/// Clears processing history without waiting for a concurrent render.
OSStatus Component::Reset(AudioUnitScope /*scope*/, AudioUnitElement /*element*/)
{
    return toOSStatus(table.reset(instance));
}

/// Adds the offline render, Cocoa view, and private bridge properties to the SDK's set.
OSStatus Component::GetPropertyInfo(
    AudioUnitPropertyID propertyId,
    AudioUnitScope scope,
    AudioUnitElement element,
    UInt32& dataSize,
    bool& writable
)
{
    if (scope == kAudioUnitScope_Global) {
        switch (propertyId) {
            case kAudioUnitProperty_OfflineRender:
                dataSize = sizeof(UInt32);
                writable = true;
                return noErr;
            case kAudioUnitProperty_CocoaUI:
                dataSize = sizeof(AudioUnitCocoaViewInfo);
                writable = false;
                return noErr;
            case BRIDGE_PROPERTY:
                dataSize = sizeof(Bridge);
                writable = false;
                return noErr;
            default:
                break;
        }
    }
    return AUEffectBase::GetPropertyInfo(propertyId, scope, element, dataSize, writable);
}

/// Returns the bypass, the offline selection, the uniquely named Cocoa view factory, or the private editor bridge.
OSStatus Component::GetProperty(
    AudioUnitPropertyID propertyId,
    AudioUnitScope scope,
    AudioUnitElement element,
    void* data
)
{
    if (scope == kAudioUnitScope_Global) {
        switch (propertyId) {
            case kAudioUnitProperty_BypassEffect: {
                const UInt32 value {isBypassed() ? 1U : 0U};
                std::memcpy(data, &value, sizeof(value));
                return noErr;
            }
            case kAudioUnitProperty_OfflineRender: {
                const UInt32 value {offline ? 1U : 0U};
                std::memcpy(data, &value, sizeof(value));
                return noErr;
            }
            case kAudioUnitProperty_CocoaUI: {
                auto* const bundle = CFBundleGetBundleWithIdentifier(CFSTR(IMAGE_CONTROL_AU_BUNDLE_IDENTIFIER));
                if (bundle == nullptr) {
                    return kAudioUnitErr_InvalidProperty;
                }
                const AudioUnitCocoaViewInfo info {
                    .mCocoaAUViewBundleLocation = CFBundleCopyBundleURL(bundle),
                    .mCocoaAUViewClass
                    = {CFStringCreateWithCString(nullptr, IMAGE_CONTROL_AU_VIEW_FACTORY_NAME, kCFStringEncodingUTF8)},
                };
                std::memcpy(data, &info, sizeof(info));
                return noErr;
            }
            case BRIDGE_PROPERTY: {
                const Bridge bridge {.table = &table, .token = table.token(instance)};
                std::memcpy(data, &bridge, sizeof(bridge));
                return noErr;
            }
            default:
                break;
        }
    }
    return AUEffectBase::GetProperty(propertyId, scope, element, data);
}

/// Applies the bypass, and the offline selection,
/// which switches Rust kernel design between synchronous and background.
OSStatus Component::SetProperty(
    AudioUnitPropertyID propertyId,
    AudioUnitScope scope,
    AudioUnitElement element,
    const void* data,
    UInt32 dataSize
)
{
    if (scope == kAudioUnitScope_Global && propertyId == kAudioUnitProperty_BypassEffect) {
        if (dataSize < sizeof(UInt32)) {
            return kAudioUnitErr_InvalidPropertyValue;
        }
        UInt32 value {0};
        std::memcpy(&value, data, sizeof(value));
        return setBypassed(value != 0);
    }
    if (scope == kAudioUnitScope_Global && propertyId == kAudioUnitProperty_OfflineRender) {
        if (dataSize != sizeof(UInt32)) {
            return kAudioUnitErr_InvalidPropertyValue;
        }
        UInt32 value {0};
        std::memcpy(&value, data, sizeof(value));
        const auto status = table.setOffline(instance, value != 0);
        if (status == Status::ok) {
            offline = value != 0;
        }
        return toOSStatus(status);
    }
    return AUEffectBase::SetProperty(propertyId, scope, element, data, dataSize);
}

/// Lists the stable ids from zero in the global scope only.
OSStatus Component::GetParameterList(AudioUnitScope scope, AudioUnitParameterID* parameters, UInt32& count)
{
    count = scope == kAudioUnitScope_Global ? PARAMETER_COUNT : 0;
    if (parameters != nullptr) {
        for (UInt32 id = 0; id < count; ++id) {
            std::span(parameters, count)[id] = id;
        }
    }
    return noErr;
}

/// Describes one parameter in plain units from the shared Rust registry.
/// The non-realtime flag tells hosts not to automate a parameter.
OSStatus Component::GetParameterInfo(
    AudioUnitScope scope,
    AudioUnitParameterID parameterId,
    AudioUnitParameterInfo& info
)
{
    if (scope != kAudioUnitScope_Global) {
        return kAudioUnitErr_InvalidScope;
    }
    ParameterInfo source {};
    const auto status = table.parameterInfo(parameterId, &source);
    if (status != Status::ok) {
        return kAudioUnitErr_InvalidParameter;
    }
    info = {};
    std::strncpy(info.name, source.name, sizeof(info.name) - 1);
    info.cfNameString = CFStringCreateWithCString(nullptr, source.name, kCFStringEncodingUTF8);
    info.unit = toUnit(source.kind);
    info.minValue = static_cast<AudioUnitParameterValue>(source.minimum);
    info.maxValue = static_cast<AudioUnitParameterValue>(source.maximum);
    info.defaultValue = static_cast<AudioUnitParameterValue>(source.defaultValue);
    info.flags = kAudioUnitParameterFlag_IsReadable | kAudioUnitParameterFlag_IsWritable
        | kAudioUnitParameterFlag_HasCFNameString | kAudioUnitParameterFlag_CFNameRelease;
    if (source.kind == ParameterKind::hertz) {
        info.flags |= kAudioUnitParameterFlag_DisplayLogarithmic;
    }
    if ((source.flags & PARAMETER_FLAG_AUTOMATABLE) == 0) {
        info.flags |= kAudioUnitParameterFlag_NonRealTime;
    }
    return noErr;
}

/// Lists the names of a choice parameter in index order, and reports that the other parameters have none.
/// The SDK passes null to ask only whether the parameter has names. Otherwise the host releases the array.
OSStatus Component::GetParameterValueStrings(
    AudioUnitScope scope,
    AudioUnitParameterID parameterId,
    CFArrayRef* strings
)
{
    if (scope != kAudioUnitScope_Global) {
        return kAudioUnitErr_InvalidScope;
    }
    std::array<char, PARAMETER_NAME_BYTES> name {};
    if (table.parameterChoice(parameterId, 0, name.data()) != Status::ok) {
        return kAudioUnitErr_InvalidProperty;
    }
    if (strings == nullptr) {
        return noErr;
    }
    auto* const names = CFArrayCreateMutable(nullptr, 0, &kCFTypeArrayCallBacks);
    for (UInt32 index = 0; table.parameterChoice(parameterId, index, name.data()) == Status::ok; ++index) {
        auto* const string = CFStringCreateWithCString(nullptr, name.data(), kCFStringEncodingUTF8);
        CFArrayAppendValue(names, string);
        CFRelease(string);
    }
    *strings = names;
    return noErr;
}

/// Reads one parameter from the Rust atomics in plain units.
OSStatus Component::GetParameter(
    AudioUnitParameterID parameterId,
    AudioUnitScope scope,
    AudioUnitElement /*element*/,
    AudioUnitParameterValue& value
) noexcept AUSDK_RTSAFE
{
    if (scope != kAudioUnitScope_Global) {
        return kAudioUnitErr_InvalidScope;
    }
    double plain {0.0};
    if (table.getParameter(instance, parameterId, &plain) != Status::ok) {
        return kAudioUnitErr_InvalidParameter;
    }
    value = static_cast<AudioUnitParameterValue>(plain);
    return noErr;
}

/// Stores one plain-unit value in the Rust atomics from any thread.
/// On the render thread it also records the value and offset for the current slice.
/// On the main thread, where the editor writes too, a changed latency or bypass is reported at once.
OSStatus Component::SetParameter(
    AudioUnitParameterID parameterId,
    AudioUnitScope scope,
    AudioUnitElement /*element*/,
    AudioUnitParameterValue value,
    UInt32 bufferOffset
) noexcept AUSDK_RTSAFE
{
    if (scope != kAudioUnitScope_Global) {
        return kAudioUnitErr_InvalidScope;
    }
    if (table.setParameter(instance, parameterId, static_cast<double>(value)) != Status::ok) {
        return kAudioUnitErr_InvalidParameter;
    }
    if (InRenderThread()) {
        schedule(parameterId, value, bufferOffset);
        return noErr;
    }
    AUSDK_RT_UNSAFE_BEGIN("the main thread may call host listeners outside rendering")
    if (onMainThread()) {
        publishChanges();
    }
    AUSDK_RT_UNSAFE_END
    return noErr;
}

/// Keeps the newest event per parameter in fixed slots, so dense automation never allocates.
/// A ramp becomes its end value at its start offset.
OSStatus Component::ScheduleParameter(const AudioUnitParameterEvent* events, UInt32 count) noexcept AUSDK_RTSAFE
{
    for (const auto& event : std::span(events, count)) {
        if (event.scope != kAudioUnitScope_Global) {
            continue;
        }
        const bool immediate = event.eventType == kParameterEvent_Immediate;
        const auto value = immediate ? event.eventValues.immediate.value : event.eventValues.ramp.endValue;
        const auto offset = immediate ? event.eventValues.immediate.bufferOffset
                                      : static_cast<UInt32>(std::max(event.eventValues.ramp.startBufferOffset, 0));
        if (table.setParameter(instance, event.parameter, static_cast<double>(value)) == Status::ok) {
            schedule(event.parameter, value, offset);
        }
    }
    return noErr;
}

/// Records the newest value of a valid parameter for the current render.
void Component::schedule(
    AudioUnitParameterID parameterId,
    AudioUnitParameterValue value,
    UInt32 offset
) noexcept AUSDK_RTSAFE
{
    if (parameterId < PARAMETER_COUNT) {
        pending[parameterId] = {.value = static_cast<double>(value), .offset = offset, .pending = true};
    }
}

/// Saves the SDK's identity envelope with the Rust state blob under one key. Works before initialization.
OSStatus Component::SaveState(CFPropertyListRef* state)
{
    CFPropertyListRef envelope {nullptr};
    const auto result = AUEffectBase::SaveState(&envelope);
    if (result != noErr) {
        return result;
    }
    auto* const dictionary = CFDictionaryCreateMutableCopy(nullptr, 0, static_cast<CFDictionaryRef>(envelope));
    CFRelease(envelope);
    Bytes bytes {};
    const auto status = table.saveState(instance, &bytes);
    if (status != Status::ok) {
        CFRelease(dictionary);
        return toOSStatus(status);
    }
    auto* const data = CFDataCreate(nullptr, bytes.data, static_cast<CFIndex>(bytes.length));
    table.freeBytes(bytes);
    CFDictionarySetValue(dictionary, stateKey(), data);
    CFRelease(data);
    *state = dictionary;
    return noErr;
}

/// Restores the SDK's envelope, then the Rust state blob, and returns the Rust error when it is rejected.
/// A dictionary without the blob is rejected, so the instance keeps its current settings.
OSStatus Component::RestoreState(CFPropertyListRef state)
{
    if (state == nullptr || CFGetTypeID(state) != CFDictionaryGetTypeID()) {
        return kAudioUnitErr_InvalidPropertyValue;
    }
    const auto* const data = CFDictionaryGetValue(static_cast<CFDictionaryRef>(state), stateKey());
    if (data == nullptr || CFGetTypeID(data) != CFDataGetTypeID()) {
        return kAudioUnitErr_InvalidPropertyValue;
    }
    const auto result = AUEffectBase::RestoreState(state);
    if (result != noErr) {
        return result;
    }
    const auto* const bytes = static_cast<CFDataRef>(data);
    const auto status
        = table.restoreState(instance, CFDataGetBytePtr(bytes), static_cast<std::size_t>(CFDataGetLength(bytes)));
    if (status != Status::ok) {
        return toOSStatus(status);
    }
    AudioUnitParameter any {
        .mAudioUnit = GetComponentInstance(),
        .mParameterID = kAUParameterListener_AnyParameter,
        .mScope = kAudioUnitScope_Global,
        .mElement = 0,
    };
    (void)AUParameterListenerNotify(nullptr, nullptr, &any);
    if (onMainThread()) {
        publishChanges();
    }
    return noErr;
}

/// Pulls the input and renders the whole slice in Rust with the newest scheduled parameter values.
/// The SDK's per-event slicing is not used, so a dense automation burst costs one Rust call per slice.
OSStatus Component::Render(
    AudioUnitRenderActionFlags& flags,
    const AudioTimeStamp& timestamp,
    UInt32 frames
) noexcept AUSDK_RTSAFE
{
    auto& input = Input(0);
    auto& output = Output(0);
    if (!input.IsActive()) {
        return kAudioUnitErr_NoConnection;
    }
    const auto pulled = input.PullInput(flags, timestamp, 0, frames);
    if (pulled != noErr) {
        return pulled;
    }
    const auto inputBuffers = input.GetBufferListOrError();
    if (!inputBuffers) {
        return inputBuffers.error();
    }
    if (ProcessesInPlace() && output.WillAllocateBuffer()) {
        const auto replaced = output.SetBufferListOrError(*inputBuffers);
        if (!replaced) {
            return replaced.error();
        }
    }
    const auto outputBuffers = output.GetBufferListOrError();
    if (!outputBuffers) {
        return outputBuffers.error();
    }
    const auto& inputList = *inputBuffers;
    const auto& outputList = *outputBuffers;
    const auto inputCount = inputList.mNumberBuffers;
    const auto outputCount = outputList.mNumberBuffers;
    if (inputCount < 1 || inputCount > MAXIMUM_CHANNELS || outputCount < 1 || outputCount > MAXIMUM_CHANNELS) {
        return kAudio_ParamError;
    }
    std::array<const float*, MAXIMUM_CHANNELS> inputs {};
    std::array<float*, MAXIMUM_CHANNELS> outputs {};
    const auto inputChannels = std::span(inputList.mBuffers, inputCount);
    const auto outputChannels = std::span(outputList.mBuffers, outputCount);
    for (UInt32 channel = 0; channel < inputCount; ++channel) {
        inputs[channel] = static_cast<const float*>(inputChannels[channel].mData);
    }
    for (UInt32 channel = 0; channel < outputCount; ++channel) {
        outputs[channel] = static_cast<float*>(outputChannels[channel].mData);
    }
    std::array<ParameterEvent, PARAMETER_COUNT> events {};
    UInt32 eventCount {0};
    for (UInt32 id = 0; id < PARAMETER_COUNT; ++id) {
        auto& slot = pending[id];
        if (slot.pending) {
            events[eventCount++]
                = {.parameter = id, .offset = std::min(slot.offset, frames > 0 ? frames - 1 : 0), .value = slot.value};
            slot.pending = false;
        }
    }
    const auto status = table.render(
        instance, inputs.data(), outputs.data(), inputCount, outputCount, frames, events.data(), eventCount
    );
    flags &= ~kAudioUnitRenderAction_OutputIsSilence;
    return status == Status::ok || status == Status::busy ? noErr : toOSStatus(status);
}

/// Reports the current latency in seconds.
Float64 Component::GetLatency() noexcept AUSDK_RTSAFE
{
    const auto rate = preparedSampleRate.load();
    Prepared timing {};
    return rate > 0.0 && table.timing(instance, &timing) == Status::ok
        ? static_cast<Float64>(timing.latencySamples) / rate
        : 0.0;
}

/// Reports the current tail in seconds.
Float64 Component::GetTailTime() noexcept AUSDK_RTSAFE
{
    const auto rate = preparedSampleRate.load();
    Prepared timing {};
    return rate > 0.0 && table.timing(instance, &timing) == Status::ok ? static_cast<Float64>(timing.tailSamples) / rate
                                                                       : 0.0;
}

/// The FIR ring has a finite tail beyond the latency-compensated endpoint.
bool Component::SupportsTail() noexcept AUSDK_RTSAFE
{
    return true;
}

/// Declares the arrangements that the Rust table lists.
UInt32 Component::SupportedNumChannels(const AUChannelInfo** channelLayouts)
{
    if (channelLayouts != nullptr) {
        *channelLayouts = layouts.data();
    }
    return layoutCount;
}
}  // namespace esgrove::image_control::au

/// Factory named by the bundle's `AudioComponents` entry. It is the bundle's only exported function.
extern "C" __attribute__((visibility("default"))) void* ImageControlRSAUFactory(
    const AudioComponentDescription* description
)
{
    return ausdk::AUBaseFactory<esgrove::image_control::au::Component>::Factory(description);
}
