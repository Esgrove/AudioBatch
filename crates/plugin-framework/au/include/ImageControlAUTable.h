/// ImageControlAUTable mirrors the versioned C callback table
/// that the Rust plugin exports for the native AUv2 component.
/// The layout must match `crates/plugin-framework/src/au_adapter/mod.rs`,
/// and the static assertions below fail the build when it drifts.

#pragma once

#include <cstddef>
#include <cstdint>

namespace esgrove::image_control::au
{
/// Opaque Rust instance behind every per-instance call.
struct Instance;

/// Identifies the table of the plugin that the build selects. Spells the subtype of its component.
constexpr std::uint32_t TABLE_MAGIC {IMAGE_CONTROL_AU_TABLE_MAGIC};
/// Incremented on every incompatible table or structure change. The component requires an exact match.
constexpr std::uint32_t TABLE_VERSION {5};
/// Fixed byte length of a parameter or choice name, including the terminating zero.
constexpr std::size_t PARAMETER_NAME_BYTES {64};

/// Status codes returned by table functions.
enum class Status : std::int32_t {
    ok = 0,
    invalidArgument = -1,
    busy = -2,
    invalidState = -3,
    panicked = -4,
};

/// Unit classes of `ParameterInfo::kind`.
enum class ParameterKind : std::uint32_t {
    decibels = 0,
    hertz = 1,
    ratio = 2,
    percent = 3,
    toggle = 4,
    choice = 5,
};

/// Bit of `ParameterInfo::flags` that allows hosts to automate the parameter.
constexpr std::uint32_t PARAMETER_FLAG_AUTOMATABLE {1};

/// Latency and tail of prepared processing with the current parameters.
struct Prepared {
    /// Input-to-output delay in samples.
    std::uint32_t latencySamples {0};
    /// Ringing beyond the latency-compensated endpoint in samples.
    std::uint32_t tailSamples {0};
};

/// Channels of the main input and output of one supported arrangement.
struct BusLayout {
    /// Number of input channels.
    std::uint32_t inputChannels {0};
    /// Number of output channels.
    std::uint32_t outputChannels {0};
};

/// Host-facing metadata of one parameter in plain units.
struct ParameterInfo {
    /// Zero-terminated UTF-8 title.
    char name[PARAMETER_NAME_BYTES] {};
    /// Lowest plain value.
    double minimum {0.0};
    /// Highest plain value.
    double maximum {0.0};
    /// Plain value used for missing state and host resets.
    double defaultValue {0.0};
    /// Editing increment, or zero for continuous values.
    double step {0.0};
    /// Unit class.
    ParameterKind kind {ParameterKind::decibels};
    /// Combination of the `PARAMETER_FLAG_*` bits.
    std::uint32_t flags {0};
};

/// Where in the next rendered slice the component received one parameter value, which it already stored.
struct ParameterEvent {
    /// Stable parameter id.
    std::uint32_t parameter {0};
    /// Frame offset of the change within the rendered slice.
    std::uint32_t offset {0};
    /// Plain-unit value.
    double value {0.0};
};

/// Rust-owned bytes returned by `saveState` and released by `freeBytes`.
struct Bytes {
    /// Start of the allocation, or null when empty.
    std::uint8_t* data {nullptr};
    /// Number of initialized bytes.
    std::size_t length {0};
};

/// Smallest and largest size of an editor's container view in points.
struct EditorLimits {
    /// Smallest width.
    std::uint32_t minimumWidth {0};
    /// Smallest height.
    std::uint32_t minimumHeight {0};
    /// Largest width.
    std::uint32_t maximumWidth {0};
    /// Largest height.
    std::uint32_t maximumHeight {0};
};

/// Main-thread callbacks from the editor to the component.
struct Host {
    /// Component object that receives the callbacks.
    void* context {nullptr};
    /// Begins or ends an editor gesture on one parameter.
    void (*gesture)(void* context, std::uint32_t parameter, bool begin) {nullptr};
    /// Reports an editor change of one parameter in plain units.
    void (*changed)(void* context, std::uint32_t parameter, double value) {nullptr};
    /// Asks the component to resize the editor's container view in points.
    bool (*requestResize)(void* context, std::uint32_t width, std::uint32_t height) {nullptr};
};

/// Function table exported by the Rust plugin. Field order and types are part of the versioned ABI.
/// Rust contains every panic, so no function unwinds. The render-thread functions are declared nonblocking,
/// and RealtimeSanitizer checks that claim at run time.
struct Table {
    /// Always `TABLE_MAGIC`.
    std::uint32_t magic;
    /// Always `TABLE_VERSION`.
    std::uint32_t version;
    /// Byte size of this structure.
    std::uint32_t size;
    /// Number of stable parameter ids, which run from zero.
    std::uint32_t parameterCount;
    /// Creates an instance. Returns null only when a panic was contained.
    const Instance* (*create)();
    /// Destroys an instance after every other call on it has stopped.
    void (*destroy)(const Instance* instance);
    /// Returns the instance's unique editor token.
    std::uint64_t (*token)(const Instance* instance);
    /// Writes one supported arrangement, and rejects an index past the last one.
    Status (*busLayout)(std::uint32_t index, BusLayout* layout);
    /// Prepares processing of a supported arrangement outside the render thread.
    Status (*prepare)(
        const Instance* instance,
        double sampleRate,
        std::uint32_t inputChannels,
        std::uint32_t outputChannels,
        std::uint32_t maximumFrames,
        Prepared* prepared
    );
    /// Releases prepared processing outside the render thread.
    Status (*release)(const Instance* instance);
    /// Clears processing history without waiting.
    Status (*reset)(const Instance* instance);
    /// Selects synchronous offline kernel design outside the render thread.
    Status (*setOffline)(const Instance* instance, bool offline);
    /// Processes one slice on the render thread without allocating, locking, or waiting.
    Status (*render)(
        const Instance* instance,
        const float* const* inputs,
        float* const* outputs,
        std::uint32_t inputChannels,
        std::uint32_t outputChannels,
        std::uint32_t frames,
        const ParameterEvent* events,
        std::uint32_t eventCount
    ) noexcept [[clang::nonblocking]];
    /// Fills static metadata of one parameter.
    Status (*parameterInfo)(std::uint32_t parameter, ParameterInfo* info);
    /// Writes the zero-terminated name of one entry of a choice parameter into `PARAMETER_NAME_BYTES` bytes.
    /// Rejects an index past the last entry, and every index of the other parameters.
    Status (*parameterChoice)(std::uint32_t parameter, std::uint32_t index, char* name);
    /// Reads one parameter in plain units without allocating or locking.
    Status (*getParameter)(const Instance* instance, std::uint32_t parameter, double* value) noexcept
        [[clang::nonblocking]];
    /// Writes one finite plain-unit parameter value without allocating or locking.
    Status (*setParameter)(const Instance* instance, std::uint32_t parameter, double value) noexcept
        [[clang::nonblocking]];
    /// Reads the latency and tail with the current parameters without allocating, locking, or waiting.
    /// The component compares them with what it last reported to the host.
    Status (*timing)(const Instance* instance, Prepared* timing) noexcept [[clang::nonblocking]];
    /// Saves the versioned state, which is valid before preparation.
    Status (*saveState)(const Instance* instance, Bytes* bytes);
    /// Releases bytes returned by `saveState`.
    void (*freeBytes)(Bytes bytes);
    /// Restores a versioned state transactionally, which is valid before preparation.
    Status (*restoreState)(const Instance* instance, const std::uint8_t* data, std::size_t length);
    /// Reads the editor's last accepted logical size in points.
    Status (*editorSize)(std::uint64_t token, std::uint32_t* width, std::uint32_t* height);
    /// Reads the sizes in points that the editor accepts at its chosen scale.
    Status (*editorLimits)(std::uint64_t token, EditorLimits* limits);
    /// Attaches the editor to a live `NSView` on the main thread.
    Status (*editorOpen)(
        std::uint64_t token,
        void* parent,
        std::uint32_t width,
        std::uint32_t height,
        const Host* host
    );
    /// Resizes an open editor to its container's new size on the main thread.
    Status (*editorResize)(std::uint64_t token, std::uint32_t width, std::uint32_t height);
    /// Closes the editor on the main thread. Closing an absent editor does nothing.
    void (*editorClose)(std::uint64_t token);
};

static_assert(sizeof(Table) == 192);
static_assert(offsetof(Table, create) == 16);
static_assert(offsetof(Table, busLayout) == 40);
static_assert(offsetof(Table, render) == 80);
static_assert(offsetof(Table, parameterChoice) == 96);
static_assert(offsetof(Table, timing) == 120);
static_assert(offsetof(Table, editorLimits) == 160);
static_assert(offsetof(Table, editorClose) == 184);
static_assert(sizeof(EditorLimits) == 16);
static_assert(offsetof(EditorLimits, maximumWidth) == 8);
static_assert(sizeof(BusLayout) == 8);
static_assert(sizeof(Prepared) == 8);
static_assert(sizeof(ParameterInfo) == 104);
static_assert(offsetof(ParameterInfo, minimum) == 64);
static_assert(offsetof(ParameterInfo, kind) == 96);
static_assert(offsetof(ParameterInfo, flags) == 100);
static_assert(sizeof(ParameterEvent) == 16);
static_assert(offsetof(ParameterEvent, value) == 8);
static_assert(sizeof(Bytes) == 16);
static_assert(sizeof(Host) == 32);
}  // namespace esgrove::image_control::au

/// Returns the static table. The component checks its magic, version, and size before creating an instance.
extern "C" const esgrove::image_control::au::Table* IMAGE_CONTROL_AU_TABLE_FUNCTION();
