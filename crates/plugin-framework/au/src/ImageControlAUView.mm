/// ImageControlAUView provides the AUv2 Cocoa view factory and the container view that hosts the Rust editor.
/// libobjc keeps one class per name in a host process, so CMake gives both classes names unique to this build.
/// The container reaches its component only through the editor token, which stops resolving once the component is gone.

#include "ImageControlAUBridge.h"
#import <AppKit/AppKit.h>
#include <AudioToolbox/AudioToolbox.h>
#import <AudioUnit/AUCocoaUIView.h>

#include <algorithm>
#include <cmath>
#include <cstdint>

#if !defined(IMAGE_CONTROL_AU_VIEW_FACTORY) || !defined(IMAGE_CONTROL_AU_VIEW_CONTAINER)
#error "CMake defines the build-unique Cocoa view class names"
#endif

/// Hosts the Rust editor as its only subview and forwards its size to the editor.
@interface IMAGE_CONTROL_AU_VIEW_CONTAINER : NSView
/// Audio Unit whose parameters the editor edits. The host keeps it alive while the view exists.
@property (nonatomic, readonly) AudioUnit unit;
- (instancetype)initWithBridge:(esgrove::image_control::au::Bridge)bridge unit:(AudioUnit)unit size:(NSSize)size;
- (void)closeEditor;
@end

namespace esgrove::image_control::au
{
namespace
{
/// Smallest editor size in points, matching the Rust editor bounds.
constexpr std::uint32_t MINIMUM_WIDTH {760};
/// Smallest editor height in points.
constexpr std::uint32_t MINIMUM_HEIGHT {600};
/// Largest editor size in points.
constexpr std::uint32_t MAXIMUM_SIZE {4096};

/// Reports an editor gesture boundary to every host listener of the parameter.
void gesture(void* context, std::uint32_t parameter, bool begin)
{
    auto* const view = (__bridge IMAGE_CONTROL_AU_VIEW_CONTAINER*)context;
    AudioUnitEvent event {};
    event.mEventType = begin ? kAudioUnitEvent_BeginParameterChangeGesture : kAudioUnitEvent_EndParameterChangeGesture;
    event.mArgument.mParameter = {
        .mAudioUnit = view.unit,
        .mParameterID = parameter,
        .mScope = kAudioUnitScope_Global,
        .mElement = 0,
    };
    (void)AUEventListenerNotify(nullptr, nullptr, &event);
}

/// Sets an editor value through the Audio Unit, so hosts record it as automation and update listeners.
void changed(void* context, std::uint32_t parameter, double value)
{
    auto* const view = (__bridge IMAGE_CONTROL_AU_VIEW_CONTAINER*)context;
    const AudioUnitParameter target {
        .mAudioUnit = view.unit,
        .mParameterID = parameter,
        .mScope = kAudioUnitScope_Global,
        .mElement = 0,
    };
    (void)AUParameterSet(nullptr, nullptr, &target, static_cast<AudioUnitParameterValue>(value), 0);
}

/// Resizes the container for an editor grip drag. Hosts follow the view's frame change.
bool requestResize(void* context, std::uint32_t width, std::uint32_t height)
{
    auto* const view = (__bridge IMAGE_CONTROL_AU_VIEW_CONTAINER*)context;
    [view setFrameSize:NSMakeSize(width, height)];
    return true;
}

/// Clamps a view dimension to the editor's bounds in whole points.
std::uint32_t clampDimension(CGFloat value, std::uint32_t minimum)
{
    return static_cast<std::uint32_t>(
        std::clamp(std::lround(value), static_cast<long>(minimum), static_cast<long>(MAXIMUM_SIZE))
    );
}
}  // namespace
}  // namespace esgrove::image_control::au

@implementation IMAGE_CONTROL_AU_VIEW_CONTAINER {
    /// Static Rust table of the bundle.
    const esgrove::image_control::au::Table* _table;
    /// Editor token of the component instance.
    std::uint64_t _token;
    /// Callbacks with this view as their context, valid while the editor is open.
    esgrove::image_control::au::Host _host;
    /// Whether the editor is attached.
    bool _open;
}

/// Attaches the Rust editor at the component's last accepted size. Returns nil when the component is gone.
- (instancetype)initWithBridge:(esgrove::image_control::au::Bridge)bridge unit:(AudioUnit)unit size:(NSSize)size
{
    self = [super initWithFrame:NSMakeRect(0, 0, size.width, size.height)];
    if (self == nil) {
        return nil;
    }
    _unit = unit;
    _table = bridge.table;
    _token = bridge.token;
    _host = {
        .context = (__bridge void*)self,
        .gesture = esgrove::image_control::au::gesture,
        .changed = esgrove::image_control::au::changed,
        .requestResize = esgrove::image_control::au::requestResize,
    };
    const auto width
        = esgrove::image_control::au::clampDimension(size.width, esgrove::image_control::au::MINIMUM_WIDTH);
    const auto height
        = esgrove::image_control::au::clampDimension(size.height, esgrove::image_control::au::MINIMUM_HEIGHT);
    _open = _table->editorOpen(_token, (__bridge void*)self, width, height, &_host)
        == esgrove::image_control::au::Status::ok;
    return _open ? self : nil;
}

/// Forwards every frame change, from the host or from the editor's own grip, to the editor within its bounds.
- (void)setFrameSize:(NSSize)size
{
    [super setFrameSize:size];
    if (_open) {
        (void)_table->editorResize(
            _token,
            esgrove::image_control::au::clampDimension(size.width, esgrove::image_control::au::MINIMUM_WIDTH),
            esgrove::image_control::au::clampDimension(size.height, esgrove::image_control::au::MINIMUM_HEIGHT)
        );
    }
}

/// Closes the editor when the host removes the view, before the host can release it.
- (void)viewWillMoveToSuperview:(NSView*)superview
{
    if (superview == nil && [self superview] != nil) {
        [self closeEditor];
    }
    [super viewWillMoveToSuperview:superview];
}

/// Closes the editor once. Later calls, and calls after the component is destroyed, do nothing.
- (void)closeEditor
{
    if (_open) {
        _open = false;
        _table->editorClose(_token);
    }
}

/// Closes an editor that a host released without removing the view first.
- (void)dealloc
{
    [self closeEditor];
}

@end

/// Creates editor views for the host. The host instantiates it by the name in the component's CocoaUI property.
@interface IMAGE_CONTROL_AU_VIEW_FACTORY : NSObject <AUCocoaUIBase>
@end

@implementation IMAGE_CONTROL_AU_VIEW_FACTORY

/// Version of the AUCocoaUIBase protocol that this factory implements.
- (unsigned)interfaceVersion
{
    return 0;
}

/// Name that hosts show for this view.
- (NSString*)description
{
    return @IMAGE_CONTROL_AU_NAME;
}

/// Opens a container with the Rust editor at the component's last accepted size.
- (NSView*)uiViewForAudioUnit:(AudioUnit)unit withSize:(NSSize)preferredSize
{
    (void)preferredSize;
    esgrove::image_control::au::Bridge bridge {};
    auto size = static_cast<UInt32>(sizeof(bridge));
    if (AudioUnitGetProperty(
            unit, esgrove::image_control::au::BRIDGE_PROPERTY, kAudioUnitScope_Global, 0, &bridge, &size
        ) != noErr
        || size != sizeof(bridge) || bridge.table == nullptr)
    {
        return nil;
    }
    std::uint32_t width {0};
    std::uint32_t height {0};
    if (bridge.table->editorSize(bridge.token, &width, &height) != esgrove::image_control::au::Status::ok) {
        return nil;
    }
    return [[IMAGE_CONTROL_AU_VIEW_CONTAINER alloc] initWithBridge:bridge unit:unit size:NSMakeSize(width, height)];
}

@end
