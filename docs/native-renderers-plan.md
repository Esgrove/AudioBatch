# Native renderers plan

Replace OpenGL in the C++ plugins with Direct3D 11 on Windows and Metal on macOS.
Status on 2026-12-24: the Windows tasks W1 to W8 are done, except the checks by hand in a real host.
The macOS tasks M1 to M5 are committed.
OpenGL is removed, so Windows draws with Direct3D and macOS with Metal.
Open from M6 are the checks on a Mac without OpenGL, the merge of the JUCE branch into the fork's `master`,
and deleting this plan.
Written on 2026-12-23 against `main` at `bf2a942c`.
Delete this file in the last commit of the work.

## Goals

- ImageControl and MS Control draw their particles with the graphics API of the platform, without `juce_opengl`.
- JUCE draws the rest of each editor through its own native renderer: Direct2D on Windows and Metal on macOS.
- Both platforms compose the editor the same way,
  so the native child window on Windows and the overlay windows that work around it go away.
- The particle picture looks the same as today.

### Not in scope

- The Rust applications and plugins, which already draw through wgpu and gpui.
- Audio processing, analysis, parameters, state, presets, and plugin identities.
- New looks or features of the spectrogram and the scope.
- Drawing the application's own views with Direct3D or Metal shaders.
  The C++ application shares the JUCE submodule,
  so it gets the faster Direct2D and, once enabled, Metal renderer of JUCE.

## Who does what

| Part | Where |
|---|---|
| Shared interface and Windows, tasks W1 to W8 | Windows machine, branch `native-renderers` in `.worktrees/native-renderers` |
| macOS, tasks M1 to M6 | Mac, starting from the same branch after W3 |
| JUCE changes of both | Branch `native-renderers` of `Esgrove/JUCE` |

W3 is the hand-over point.
It moves OpenGL behind the interface that the Metal backend implements, and changes no behavior.
The Mac work needs `main` with this plan and the AudioBatch branch `native-renderers` to be pushed first.

Other work continues in the `cpp/ms-control/` scope files on `main`.
Keep changes there small, rebase or merge `main` before touching them, and never edit the main checkout from this work.

## Baseline

### JUCE fork

The branch `native-renderers` starts at the fork's `master` (`ab7e8babc6`, JUCE 9.0.7 with the fork's patches) and adds:

1. Two upstream Direct2D commits, `0ed6037b46` and `be837c69ea`, that the next one needs to apply cleanly.
2. The Direct2D commit of UVI's `d2d-renderer` branch, `b24f7f8cec`.
3. Ten commits of UVI's `metal-renderer` branch, compiled in with `JUCE_METAL_RENDERER=1`, which is off by default.

Checked so far:

| Check | Result |
|---|---|
| Release build of `juce_gui_basics` with MSVC | Passes |
| 12 Direct2D scenes against the fork's `master`, offscreen | No differing pixel |
| Direct2D speed in the same scenes | No measurable difference, with up to 45% variation between runs |
| Metal code | Neither compiled nor run, because that needs a Mac |

The gain on Windows is therefore the end of OpenGL, not faster Direct2D.

### OpenGL before this work

| | Windows | macOS |
|---|---|---|
| Context covers | The plot only, as a native child window | The whole editor |
| Rest of the editor | Direct2D | JUCE's OpenGL renderer |
| Tooltips and Settings over the plot | Own desktop windows | Children of the editor |
| Accumulation texture | RGBA32F | RGBA16F |

The Windows column describes `main` before W5. Its OpenGL backend can still be built there for comparison,
attached to the whole editor as on macOS.

## Design

### Particles behind JUCE's drawing

The particles go into a native layer behind everything JUCE draws in the window.
JUCE's own surface is transparent where the plot is, so the particles show through,
and the grid, labels, tooltips, and Settings draw over them as ordinary components.
A particle frame then repaints nothing in JUCE, and JUCE's drawing never waits for particles.

```text
editor window
  JUCE surface       Direct2D swap chain or CAMetalLayer, transparent in the plot
  particle surface   Direct3D 11 swap chain or CAMetalLayer, placed at the plot
```

Two alternatives were rejected:

- A layer in front of JUCE's drawing would cover the grid, the labels, and every overlay, like the child window today.
- Drawing the particles inside JUCE's own frame would repaint the plot's components with every particle frame,
  and tie the particles to the message thread.

### JUCE interface

One new method of `ComponentPeer`, with the same meaning on both platforms:

```cpp
/** Shows native content behind everything that this peer draws, or removes it when content is null.

    The content shows only where the peer's components leave its surface transparent.
    The peer retains it, keeps it when it recreates its own surface, and never draws into it.
    Call this on the message thread.

    @param content      an IUnknown that IDCompositionVisual::SetContent accepts on Windows, such as a swap chain,
                        or a CALayer on macOS
    @param bounds       where to show it, in physical pixels from the top left of the peer
    @returns            false when the current rendering engine cannot show it
*/
virtual bool setNativeUnderlay (void* content, Rectangle<int> bounds);
```

The base class returns false. One underlay per peer is enough, because each editor has one plot.

- **Windows.** `CompositionTree` in `juce_Direct2DHwndContext_windows.cpp` has one visual, which is also the root.
  It becomes an empty root with two children, the underlay below the swap chain of JUCE.
  The underlay visual gets the offset and a clip of the bounds.
  The peer keeps the content and applies it again when `teardown` and `prepare` recreate the tree,
  when the transparency of the window changes, and when the rendering engine changes.
  The GDI engine and layered transparent windows return false.
- **macOS.** Today the backing layer of the view is the `CAMetalLayer` that JUCE draws into,
  and sublayers always draw above their parent, so nothing can go behind it.
  [Task M1](#m1-put-a-layer-behind-juces-metal-layer) puts both into a container layer.

### Opening the plot

The plugin wrappers paint black behind the editor, such as `ContentWrapperComponent` of the VST3 wrapper,
so leaving the plot unpainted is not enough for transparency.
The view of the plot replaces its pixels with transparent ones before it draws the grid:

```cpp
graphics.setColour(juce::Colours::transparentBlack);
graphics.getInternalContext().fillRect(plot, true);
```

JUCE's Direct2D, Metal, OpenGL, and software contexts all support replacing pixels.
The view does this only while the renderer can draw.
Otherwise it fills the plot with its background and shows the status.
No ancestor of the plot may use an alpha below 1 or `setBufferedToImage`, because either would blend the opening away.
None does today, and W5 adds a comment and a test for it.

### Renderer interface

The renderer owns its surface, so the editors no longer know which graphics API draws.

| Type | Role | Files in `cpp/plugin-shared/ui/particles/` |
|---|---|---|
| `ParticleRendererStyle`, `ParticleRenderMode`, constants of the look | Shared by every backend | `ParticleLook.h` |
| `ParticleQueue` | Hands particles and frame settings from their threads to the render thread | `ParticleQueue.*` |
| `ParticleRenderer` | What the editors, the worker, and `ScopeEngine` use | `ParticleRenderer.*` |
| `ParticlePresenter` | Interface of a backend | `ParticlePresenter.h` |
| `ParticleRenderThread` | Render thread of the native backends | `ParticleRenderThread.*` |

```cpp
class ParticleRenderer final {
public:
    explicit ParticleRenderer(const ParticleRendererStyle& style = {});

    // Any thread. The producer submits its particles to the queue.
    [[nodiscard]] ParticleQueue& getQueue() noexcept;
    [[nodiscard]] std::optional<double> gpuFrameMilliseconds() const;
    [[nodiscard]] bool isUnavailable() const noexcept;
    [[nodiscard]] int renderedFrameCount() const noexcept;

    // Message thread
    void attachTo(juce::Component& surface);
    void detach();
    void submitFrame(const ParticleFrame& frame);
    void requestFrame();
};
```

`surface` is the editor on both platforms, and `ParticleFrame` has the plot in its coordinates, as on macOS today.
A backend implements three things, called on the message thread:

- construct from the surface, the queue, the shared status, and the style
- `place(frame)`, once per display refresh, to follow the plot, the window, and a recreated surface
- `requestFrame()`, to wake the render thread

The physical scale of the surface is the peer's platform scale factor times the component's approximate scale factor.
The scale of the editor's content comes in `ParticleFrame::sizeScale`, as on macOS today.

### Threads and lifetime

- The analysis worker or the message thread submits particles. The message thread submits frames, places the surface,
  and is the only one that calls `setNativeUnderlay`.
- The render thread owns the device, the textures, and the swap chain or layer drawables.
  It sleeps until a frame is requested, waits until the surface accepts one, and only then takes the newest work.
- The message thread attaches a surface when it finds a new one at the next refresh,
  which covers the first frame and a lost device the same way.
- Destruction detaches the underlay first, then stops and joins the render thread, then releases the device.
  An editor whose window is already gone skips the detaching.
  Compare peers by `ComponentPeer::getUniqueID`, because a new peer can reuse the address of an old one.
- No graphics call runs on the audio thread, as today.

### Shaders

Each backend has native shader files beside it, `.hlsl` and `.metal`, written from the GLSL and checked against it.
The WGSL of the Rust plugins in `crates/plugin-ui/src/particles/particles.wgsl` draws the same passes,
and `naga` translates it to working HLSL and Metal code.
That is useful as a second reference, but the generated code is not used:
its binding layout targets Direct3D 12, and its names and structure are not maintainable.

- The build compiles the shaders to bytecode and embeds that:
  `fxc` with warnings as errors on Windows, and `metal` and `metallib` on macOS.
  A shader error then fails the build, and nothing compiles or reads shaders at runtime.
- Every pass keeps its arithmetic, constants, and order.
  Direct3D and Metal have their texture origin at the top left, unlike OpenGL, so the vertical flips go away.
- The solid mode becomes a second composite entry point,
  because HLSL allows no derivatives inside a branch that depends on a pixel.
- `cargo xtask format` covers the new files with clang-format.

### Texture formats

Windows keeps RGBA32F for the accumulated picture, and macOS keeps RGBA16F, as today.
The fade multiplies the picture every frame.
With the longest persistence of 3 seconds at 144 Hz, one step changes it by 0.23%,
which is only two to five steps of a half float, so changing the format could change the picture.
The glow chain and the solid field stay RGBA16F, and the surface is BGRA8.

## Windows tasks

Each task is one or more commits that build and pass the plugin tests.
Every commit runs `slb --fix` and `prek` on the changed files first, uses explicit paths,
and follows `.agents/rules/commit-messages.md`.
Targeted checks for all of them:
`cargo xtask test --scope plugins-cpp`, `cargo xtask format --scope plugins-cpp --check`,
and `cargo xtask lint --scope plugins-cpp`.

### W1: Show native content behind JUCE on Windows

In the JUCE checkout `C:\Users\faksu\Developer\JUCE`, on `native-renderers`.

- Add `ComponentPeer::setNativeUnderlay` and implement it for `HWNDComponentPeer` as described above.
- Keep the patch small and in JUCE's style, so it survives merges of newer JUCE versions.
- Check it with a small program that shows a coloured swap chain behind a component with an opening,
  resizes the window, moves the bounds, switches the rendering engine back and forth, and removes the content.
- Commit `Windows: Add support for native content behind a ComponentPeer`, and push before AudioBatch refers to it.

### W2: Use the JUCE branch

- Point `cpp/JUCE` at the branch.
- Build and test the C++ application too, because it draws with the changed Direct2D renderer:
  `cargo xtask test --scope cpp` without the GUI tier.
- Commit `cpp: update JUCE for the native renderers`.

### W3: Separate the renderer from OpenGL

No change of behavior on either platform. This is the hand-over point for macOS.

- Move the look and the hand-off out of `ui/gl/ParticleRenderer.*` into `ParticleLook.h` and `ParticleQueue.*`.
- Add `ParticleRenderer` and `ParticlePresenter`, with the present OpenGL code as the first backend.
  That backend owns the `juce::OpenGLContext`, which moves out of `ImageControlEditor` and `ScopeEngine`.
- Select the backend in CMake with `PLUGIN_PARTICLE_BACKEND`.
  OpenGL stays available on Windows until M6, for comparing pictures and for compiling the macOS path here.
- Run the hand-off tests of `SpectrogramWorkerTests.cpp` against `ParticleQueue`, without an OpenGL context.
- Commit `plugins: hide the graphics API behind the particle renderer`.

### W4: Draw the particles with Direct3D 11

- Add `ui/particles/direct3d/` with the passes, the targets, and the HLSL files.
  The passes draw into any render target view, so tests and the benchmark need no window.
- Require feature level 11.0 on hardware, and report the renderer as unavailable otherwise, as OpenGL does today.
- Tests render offscreen on WARP, Microsoft's software device, so they give the same result on CI runners without a GPU:
  - an empty picture is the plot background with rounded corners over the panel colour
  - one particle lands at its place, with its colour, and symmetric around its centre
  - the fade matches `exp(-t / persistence)`, and one long step equals many short ones
  - clearing removes the picture, and a resize keeps it
  - every solid layer appears in its order, and the background mode ignores the particles
  - a size of one pixel and a size above the texture limit neither crash nor block later sizes
- Compare whole pictures with the OpenGL backend on the same particles, in both modes and at two scales.
  The accepted difference is the display noise and rounding, at most 2 of 255 per channel.
  This comparison runs locally only, since CI has no OpenGL 3.3.
- Commit `plugins: add the Direct3D particle passes`.

### W5: Show them behind the editor

- Add `ParticleRenderThread` and the Direct3D presenter:
  a composition swap chain with two buffers, a frame latency of one, and its waitable object.
- Recreate the device after `DXGI_ERROR_DEVICE_REMOVED` or `DXGI_ERROR_DEVICE_RESET`,
  and give up as unavailable after three failures in a row.
- Open the plot in `SpatialSpectrogramView` and `ScopePlot`, and attach to the editor on Windows.
- Make Direct3D the default backend on Windows.
- Tests: the editor opens and closes many times, before and after its first frame,
  loses and gets a window, hides the plot, and changes the scale, without a leak or a frame after the end.
  A snapshot shows the opening in the plot under an opaque black parent.
- Commit `plugins: draw the particles with Direct3D on Windows`.

### W6: Remove the child window workarounds

Nothing covers the plot any more, so overlays can be children of the editor on both platforms.

- Remove `OPENGL_SURFACE`, `OVERLAY_PLACEMENT`, and `CONTEXT_ON_PLOT`,
  the desktop paths of `TooltipOverlay`, `SettingsCallout`, and both editors,
  and `DesktopOverlay.*` when nothing uses it.
- `spectrogramDisclosure` stays a child of the content.
- Replace the tests of the desktop placement with tests
  that a tooltip and Settings over the plot stay inside the editor.
- Commit `plugins: keep overlays inside the editor on Windows`.

### W7: Measure

- Port `ImageControlRenderBenchmark` to the passes of the selected backend,
  and write the backend and formats into its report.
- Compare OpenGL and Direct3D offscreen with the workloads of `docs/performance.md`,
  and the visible editor on the 144 Hz display.
  Direct3D must not be slower offscreen, and the editor must hold the refresh rate in both modes.
- Record the results in `docs/performance.md`.
- Commits `image-control: benchmark the native particle renderer` and `docs: record the Direct3D measurements`.

### W8: Document and verify

- Update `cpp/plugin-shared/AGENTS.md`, `cpp/AGENTS.md`, both `ARCHITECTURE.md` files, both READMEs,
  and the user-visible text "needs OpenGL 3.3".
- Run `/audit-docs` for the plugins and fix what it finds.
- Run `/all-checks plugins`, then the C++ application tests, and fix every finding.
- Check in a real host by hand: resizing by dragging, moving between displays of different scales,
  tooltips and Settings over the plot, several editors at once, and closing while audio plays.
- Commit `docs: describe the Direct3D particle renderer`.

Left to CI and the Mac: the macOS builds and tests of the shared code, pluginval on macOS, and the sanitizers.

## macOS tasks

Start from the AudioBatch branch `native-renderers` after W3, and the JUCE branch of the same name.
On macOS the branch builds the OpenGL backend until M3, which selects Metal.
Work on JUCE in its own checkout, not in the submodule.

### M1: Put a layer behind JUCE's Metal layer

- First build the JUCE branch with `JUCE_METAL_RENDERER=1` and check that a plain editor looks right,
  because this code has not been compiled here.
  Set `JUCE_METAL_RENDERER_STATS` to print its statistics.
  Keep `JUCE_METAL_RENDERER_DIRTY_RECT` off, because it uses a private Apple API.
- In `juce_NSViewComponentPeer_mac.mm`, `makeBackingLayer` returns the `CAMetalLayer` itself, with its delegate,
  its `opaque` flag from `component.isOpaque()`, and the display plumbing around it.
  With an underlay, return a container `CALayer` that holds the underlay and then JUCE's `CAMetalLayer`.
- The peer must then set the frame, `contentsScale`, and `drawableSize` of its layer itself,
  since AppKit does that only for the backing layer, and disable implicit animations for them.
- Set `opaque` to `NO` on JUCE's layer while an underlay is shown, and clear the drawable to transparent.
  Check the text afterwards, because font smoothing applies only to opaque contexts.
- The bounds are physical pixels from the top left. Divide by the backing scale,
  and mind `geometryFlipped`, because layers have their origin at the bottom left.
- Support the CoreGraphics Metal layer engine too when it costs little, and return false from the AppKit engine.
- Commit `macOS: Add support for native content behind a ComponentPeer`, and push it.

### M2: Write the Metal backend

- Add `ui/particles/metal/` with the passes in Objective-C++ and the `.metal` file, using the HLSL as the nearest reference.
- Compile it with `xcrun metal` and `metallib`, embed the library, and load it with `newLibraryWithData`.
- Keep RGBA16F for the accumulated picture.
  Apple GPUs can blend the passes into tile memory, so prefer few render passes with explicit load and store actions.
- Port the offscreen tests of W4, which describe the picture rather than the API.
  Share the test file between both backends, and run it on the default device.
- Compare with the OpenGL backend as in W4.
- Commit `plugins: add the Metal particle passes`.

### M3: Show it behind the editor

- Add the Metal presenter on `ParticleRenderThread`, with a `CAMetalLayer` of its own.
  Use `maximumDrawableCount` of 2 or 3, `displaySyncEnabled`, and an autorelease pool per frame.
- `nextDrawable` can block for a second while the window is hidden, so do not request frames then,
  and keep `allowsNextDrawableTimeout` on, so closing the editor never waits longer.
- Match the colours: the OpenGL picture is not colour managed.
  Compare a plain colour of both on a wide-gamut display before choosing `layer.colorspace`.
- Commit `plugins: draw the particles with Metal on macOS`.

### M4: Switch JUCE's own drawing to Metal

- Define `JUCE_METAL_RENDERER=1` for both plugins, replacing `JUCE_COREGRAPHICS_RENDER_WITH_MULTIPLE_PAINT_CALLS`.
- Check the VST3, the Audio Unit, and the AUv3, which runs in its own process.
- Decide separately whether the C++ application enables it too,
  with its GUI tests and a look at its waveform and tables.
- Commit `plugins: draw the editors with JUCE's Metal renderer`.

### M5: Measure

- Repeat the November measurements of `docs/performance.md` on the same Mac, offscreen and in the visible editor.
  The editor holds about 120 frames/s with OpenGL, so look at GPU time, CPU time, and frame gaps, not only at the rate.
- Commit `docs: record the Metal measurements`.

### M6: Remove OpenGL

- Delete `ui/gl/`, the GLSL files, `OpenGLShaderSourceTests.cpp`,
  the OpenGL backend choice, and `juce_opengl` from every target.
  Move `Particle.h` and `ParticleColours.*` to `ui/particles/`.
- `grep -ri opengl cpp --exclude-dir=JUCE` finds nothing afterwards.
- Run `/audit-docs`, then `/all-checks plugins`, and fix every finding.
- Merge the JUCE branch into the fork's `master`, and point `cpp/JUCE` at it.
- Delete this plan.
- Commits `plugins: remove OpenGL` and `docs: remove the finished native renderers plan`.

## Merging

The branch can merge into `main` before the rest of M6 is done:
Windows then draws with Direct3D, and macOS with Metal.
The checks of the pull request must pass on both platforms first.

## Risks

| Risk | Handling |
|---|---|
| The surface and JUCE's drawing change size in different frames while resizing | The clip keeps old content inside the plot. Judge it by eye in W5, and let the message thread wait briefly for the new size if it shows |
| A host puts the editor in a window that JUCE draws with GDI or as a layered window | `setNativeUnderlay` returns false, and the plot says that the display is unavailable |
| Several open editors each have a Direct3D device | Measure memory and opening time in W7, and share one device per process if it matters |
| A host with another Direct3D or Metal hook, such as a capture tool | Device loss is handled, and nothing is shared with JUCE's device |
| UVI's Metal renderer has faults with our components | It is a separate step after the Metal particles, and the compile flag turns it off |
| A new JUCE release conflicts with the picked commits | The picked commits keep their origin in the message, so they can be dropped once JUCE or UVI merges them |
