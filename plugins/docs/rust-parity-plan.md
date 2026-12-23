# Plan: Rust plugin parity with the C++ plugins

This plan brings ImageControl RS to feature and functionality parity with the C++ ImageControl,
and adds MS Control RS, a Rust version of MS Control.
Both get every improvement and fix that the C++ plugins have.
The plan is not implemented. Remove this file once the work has landed.

## Scope and decisions

- The reference is the C++ code in `plugins/shared/`, `plugins/image-control/`, and `plugins/ms-control/`
  at commit `01155c05`.
  The gaps below come from comparing the code of both implementations, not from commit dates.
  The C++ plugins still change, so the last phase compares them again.
- Plugin formats stay as they are.
  The Rust plugins build as VST3 and CLAP on macOS and Windows, and as AUv2 on macOS. AUv3 is out of scope.
- The editors get a similar layout and the same controls, options, and defaults, built the way Iced and wgpu work.
  Pixel equality with the JUCE editors is not a goal.
- The C++ plugins and both AudioBatch applications do not change,
  except for the C++ parity host, which learns to compare more.
  The application parity rules do not apply.
- The Rust and C++ plugins keep separate identities, state, and preset libraries. No state moves between them.
- The theme preference is the one shared file.
  All four plugins read `esgrove/PluginPreferences.txt`, so a theme chosen in one editor applies to every editor.
- ImageControl RS parameter ids 0 to 33 keep their meaning, and new parameters append after them.
  Saved states and presets of versions 1 and 2 keep loading and sounding the same.
- MS Control RS starts at state version 1 with the final parameter layout.
  The migrations that the C++ MS Control needs for its own older states have no Rust counterpart.
- macOS and Windows are the only platforms.
  The work can be done on Windows.
  The checks that need macOS are left to CI, as listed under [Checks](#checks).

### Identities of MS Control RS

These become persistence contracts at the first release.

| Identity | Value |
|---|---|
| Product name | `MS Control RS` |
| Bundle and CLAP id | `com.esgrove.mscontrol-rs` |
| Audio Unit | `aufx / Emsr / Esgr` |
| VST3 class id | A new random id |
| Preset library | `esgrove/MSControl RS/Presets` |

## Current state

ImageControl RS has the linear-phase imager, the full-band stage, the band and full-band meters, the history lanes,
undo, A/B, presets, the settings radios, and the spectrogram with its haze.
There is no Rust MS Control.

### Missing in ImageControl RS

| Area | Gap |
|---|---|
| Phase modes | No minimum-phase mode, no Phase or Slope parameter, and no change of the reported latency |
| Parameters | No choice kind and no way to mark a parameter as not automatable. `host/controller.rs` always sets `kCanAutomate` |
| Linear bank | An idle bank does not adopt the newest crossover kernels at once |
| Band curves | `plot_responses.rs` draws the ideal target instead of the realized response |
| Analyzer | Fixed to six tiers, without the channel balance of each point |
| Appearance | One dark palette in constants, no light theme, no theme preference, and no editor scale |
| Meters | Fixed range from -48 to +6 dBFS |
| Full-band panel | Horizontal meters, no held peaks below them, and no option to close the history |
| Settings | No Processing or Interface section |
| Context menus | None |
| Position profile | None |

### Bugs in ImageControl RS

- A preset load or save is rejected whenever the sound changed before it completed.
  Host automation changes the sound all the time, so presets cannot be loaded while it runs.
  For a load, `poll_presets` in `crates/plugin/src/editor_commands.rs` must compare local edits instead.
  A finished save needs no comparison,
  because the saved sound is the baseline of the slot and later changes mark it modified.
- The same function returns early for a stale request, before it looks at the result.
  The error of a failed operation is then replaced by a message about the project or comparison.

### C++ fixes to confirm in Rust

Task 1.2 answers these.

| C++ fix | Question for Rust | Answer |
|---|---|---|
| `cac634fc` | Does the spectrogram allocate its render targets again after a failed allocation? | The failure panicked. The plot stays empty and allocates again at another size. |
| `276b81b5` | Does an open Settings or preset panel close when the host hides the editor? | Not needed. The panels are drawn inside the editor window and hide with it. |
| `23e07aea` | Does a numeric entry stay open while the editor resizes on Windows? | Yes. View tests cover the header, both band layouts, and the full-band panel. |

The Rust code already covers the dragged band highlight, rejection of an invalid saved editor size,
rejection of a non-finite Persistence, and loading the shown preset again.

## Target structure

The Rust adapters, state, and editor use `image_control_dsp` types and crate-level constants directly,
so a second plugin would have to copy most of that code.
The shared parts move into their own crates first, as `plugins/shared/` does for C++.

| Crate | Path under `plugins/` | Contents |
|---|---|---|
| `plugin-shared-dsp` | `shared-rs/crates/dsp` | Glides, convolver, crossover design, linear bank and its design thread, Linkwitz-Riley splitter, quadrature allpass, phase switch, stereo moments, peaks, analyzer, sample queue, denormal guard |
| `plugin-shared-framework` | `shared-rs/crates/framework` | Parameter registry, sound schema, state, presets, undo, A/B, runtime, and the VST3, CLAP, and AU adapters |
| `plugin-shared-ui` | `shared-rs/crates/ui` | Iced bridge and executor, themes, editor scale, widgets, toolbar, Settings sections, context menus, histories, and the particle renderer |
| `plugin-xtask` | `shared-rs/crates/xtask` | The bundler, with the plugin as an argument |
| `image-control-dsp`, `image-control-plugin-rs` | `image-control-rs/crates/` | The imager, and ImageControl's parameters, editor, and identity |
| `ms-control-dsp`, `ms-control-plugin-rs` | `ms-control-rs/crates/` | The strip and scope analysis, and MS Control's parameters, editor, and identity |

A plugin describes itself to the framework through one trait,
with its identity, parameter table, sound schema, bus layouts, processor, and editor.
The exported entry points stay in each plugin crate, because every plugin is its own library.
The framework builds without Iced or wgpu, so the state and host tests stay fast.
The Audio Unit shell in `image-control-rs/au/` moves to `shared-rs/au/`
and takes the identity of the plugin it is built for.

## Tasks

Each numbered item is one or more commits with the given prefix.
Every commit follows [Checks](#checks), and code that adds behavior adds its tests in the same commit.
The phases run in order. Phases 3 and 4 can overlap, and so can the scope tasks of phase 6 that share no files.

### Phase 1: Fix the known bugs

1. **1.1 Presets and host automation** (`image-control-rs:`, two commits).
   Write a test that automates a parameter between the request and the completion of a preset load, and one for a save.
   Write another where a failed operation completes after the active slot changed. All three must fail first.
   Then add a revision to `editing.rs` that counts local edits of the sound only, compare it when a load completes,
   accept every current save,
   and report an operation's own error before checking whether its request is stale.
   A local edit during a load must still reject the load.
2. **1.2 Unconfirmed fixes** (`image-control-rs:`, one commit per fix).
   Test the three questions in the table above, and fix what fails.

### Phase 2: Extract the shared crates

No task in this phase changes behavior, parameter metadata, state bytes, or the picture.

1. **2.1 Baseline** (`tests:`).
   Let the parity host take two bundles of the same implementation and require bit-identical output.
   Keep a Release VST3 built before the extraction as the reference for the rest of the phase.
   Commit literal version-1 and version-2 state and preset documents as test inputs where they are missing.
2. **2.2 Shared DSP** (`plugins:`).
   Move the convolver, crossover design, kernel worker, glides, moments, analyzer, queue, and denormal guard.
   Make the crossover and band counts generic, since `design_kernels` takes exactly three crossovers
   and the correlation monitor exactly four bands.
   Split the bank out of `multiband.rs`, which stays with the imager.
3. **2.3 Parameters and state** (`plugins:`, two commits).
   Move the parameter registry, then the state, preset, undo, and comparison code behind a sound schema.
   The schema names the plugin, its state version, the parameters that later versions added,
   its audition parameters, and its preset library.
4. **2.4 Host adapters** (`plugins:`, one commit per format).
   Make the runtime and the VST3, CLAP, and AU adapters generic over the plugin description.
   Let a plugin list its bus layouts, although ImageControl RS keeps mono to mono and stereo to stereo.
5. **2.5 User interface** (`plugins:`, two commits).
   Move the Iced bridge, executor, and deferred timer, then the widgets, toolbar, histories, and particle renderer.
   The WGSL files move with the renderer.
6. **2.6 Tooling** (`build:`, `ci:`).
   Turn the bundler into `plugin-xtask`, move the Audio Unit shell,
   and give the scripts a `--plugin` option where one script serves both plugins.
   Update the workspace members, `xtask.toml`, the hooks,
   and the path filters of `plugins.yml`, `pr-plugins.yml`, and `pr-image-control-rs.yml` in the commits
   that move the files.
7. **2.7 Close the phase** (`docs:`).
   Compare the bundles from before and after in every parity scenario, bit for bit.
   Compare the DSP and render benchmarks with the same baseline, since generic code can lose inlining.
   Run a guideline pass over the moved code, and update the layout in `plugins/AGENTS.md`
   and `image-control-rs/ARCHITECTURE.md`.

### Phase 3: ImageControl RS processing and state

1. **3.1 Idle linear bank** (`plugins:`).
   Write a failing test where the crossovers change while the bank is idle and processing then resumes.
   Let the bank adopt the newest finished kernels at once.
   Also compute the bank's filter outputs only when a control needs them, and check that the output stays identical.
2. **3.2 Minimum-phase filters** (`plugins:`, one commit per filter).
   Add the Linkwitz-Riley splitter for two to four bands at 24 and 48 dB per octave,
   and the quadrature allpass pair.
   Both run in double precision, and a crossover above 95 percent of the Nyquist frequency is designed at that frequency.
   Test flat band sums and the 90 degree phase against the analytical responses, not against recorded values.
   Add property tests for stability at any sample rate and any crossover glide.
3. **3.3 Phase switch** (`plugins:`).
   Fade out over 10 ms, switch while silent, and fade in over 10 ms.
   Test it with different host block splits, which must give the same output.
4. **3.4 Minimum-phase imager** (`image-control-rs:`, two commits).
   Add the band split with recovery, then the mode to `Imager`, with zero latency and no tail.
   Bypass crossfades to the dry input, neutral settings copy the allpassed reference exactly, and Delta is then silent.
   Preparation and reset settle the recovery crossfade.
   A block that leaves a filter state non-finite clears the states at its end.
   Linear mode must still be bit-identical to the reference bundle.
5. **3.5 Phase and Slope parameters** (`plugins:`, `image-control-rs:`).
   Add the choice kind and the not automatable flag to the registry and all three adapters.
   Append Phase as id 34, Linear by default, and Slope as id 35, 24 dB per octave by default. Neither is automatable.
   Raise the version of the AU callback table together with `ImageControlAUTable.h`.
   Move the state and preset formats to version 3, where versions 1 and 2 load as Linear with 24 dB per octave.
   Test the host index, the text conversion, the defaults for older documents, and round trips with proptest.
6. **3.6 Latency publication** (`plugins:`).
   Publish a Phase change at once from the user interface thread.
   From any other thread, set an atomic flag that a main-thread entry point or the deferred timer delivers.
   VST3 calls `restartComponent`, CLAP requests a restart because its latency may change only while inactive,
   and the AU notifies its latency property.
   A preparation on another thread sets the same flag, so an older report cannot win.
   Test each format through its host tests, including a state restore and a change without an open editor.
7. **3.7 Realized band responses** (`image-control-rs:`).
   Draw the linear-phase curves smoothed by the window's main lobe, and the Linkwitz-Riley curves in minimum phase,
   at the sample rate of the processor.
   Compare the model with the measured response of the real kernels and filters.
8. **3.8 Analyzer** (`plugins:`).
   Make the tier layout selectable, with the six tiers as ImageControl's choice and a single tier for the scope.
   Add the channel balance to each point. Existing points and particles stay identical.

### Phase 4: ImageControl RS editor

1. **4.1 Themes** (`plugins:`, two commits).
   Replace the color constants with a dark and a light palette that the widgets and the renderer read.
   Then add the shared preference file, read about once per second while an editor is open.
   Dark is the default, and a missing, malformed, or larger than 4096 byte file selects it.
   After a failed write, the chosen theme stays for the process.
   Test the text format against the same literals as the C++ tests, and that tests never touch the real file.
2. **4.2 Editor scale** (`plugins:`, `image-control-rs:`).
   Offer 100, 125, 150, and 200 percent through the scale factor of `iced_baseview`.
   The scale multiplies the size limits, and the saved size stays in unscaled logical pixels.
   Test pointer positions, resizing, and reopening at each scale in VST3 and CLAP.
3. **4.3 Meter range** (`plugins:`).
   Offer the top from -24 to +12 dBFS and the bottom from -60 to -24 dBFS in 6 dB steps,
   and keep the ends at least 12 dB apart by moving the other end.
   Place the ticks against the meters, and keep every tick of a horizontal scale.
4. **4.4 Settings** (`plugins:`, `image-control-rs:`).
   Describe each option once, for both Settings and the context menus.
   Add the Processing section with Phase and Slope, where Slope is dimmed in Linear,
   and the Interface section with the theme, editor scale, and meter range.
   Line the radio options up in columns, draw the callout opaque, and show the version in the footer.
5. **4.5 Full-band panel** (`image-control-rs:`, two commits).
   Replace the horizontal meters with tall vertical ones around a shared scale, with the held peaks below them.
   Give the collapsed rail room for its numbers, and draw the handles as visible chevrons.
   Then make the panel's history closable, with a row that restores it and the setting that hides it.
6. **4.6 Context menus** (`plugins:`, `image-control-rs:`, one commit per area).
   Add an Iced menu overlay with actions, checked options, and submenus.
   It opens on a right click, on Ctrl-click on macOS, and with Shift+F10 or the menu key on Windows.
   Cover the sliders, parameter buttons, meters, histories, full-band panel,
   band strips, toolbar, and spectrogram with the same entries as the C++ menus.
   Add the host's own items for a parameter through `IComponentHandler3` in VST3
   and the context menu extension in CLAP, where the host offers them.
   AUv2 has no such interface.
   Menu edits go through the same undo and gesture path as the controls.
7. **4.7 Position profile** (`image-control-rs:`).
   Average the levels of 128 position bins per tier in the worker, with Persistence as the time constant.
   Draw the strip beside the plot over a range of 36 dB, off by default.
   While it is off the worker averages nothing, and the profile fades after audio stops.

### Phase 5: MS Control RS processing and plugin

1. **5.1 New crates** (`ms-control-rs:`, `ci:`).
   Add the two crates with the identity, the parameter table, and a pass-through processor.
   Keep the host order of the C++ parameters, with the same ranges, defaults, and names.
   Pan law, Band count, Phase, and Slope are not automatable.
   Add the crates to the workspace, `xtask.toml`, the hooks, and the workflows in the same commits,
   with a `pr-ms-control-rs.yml` like the one of ImageControl RS.
2. **5.2 Strip without bands** (`ms-control-rs:`).
   Add Swap, Invert, Mid, Side, Width, both Pan laws, Output, Listen, and Bypass,
   each gliding over 20 ms from the first sample of the block that changed it.
   Neutral settings return the input bit for bit for every layout.
3. **5.3 Buses** (`ms-control-rs:`).
   Support mono to mono, stereo to stereo, and mono to stereo in all three formats.
   Processing before preparation stays within the buffer, and an invalid sample rate falls back to 48 kHz.
4. **5.4 Recovery and bands** (`ms-control-rs:`, two commits).
   Add the allpass recovery, then two to four bands with their trims and ordered crossovers.
   Neutral trims without a muting Solo skip the crossovers.
   A settled Bypass with active bands keeps the crossovers running,
   so the output after it does not depend on the block split.
5. **5.5 Audition switches** (`ms-control-rs:`).
   Add Delta, Mono, and the band solos.
   Delta subtracts a reference with the same phase as the processed signal, so it is silent when nothing changes.
6. **5.6 Linear-phase mode** (`ms-control-rs:`).
   Run the same strip controls on the output of the shared linear bank.
   Report its latency and tail, and switch through the shared phase switch and latency publication.
7. **5.7 State and presets** (`ms-control-rs:`).
   Define the sound schema at version 1, with Listen, Bypass, Delta, Mono, and the solos outside sounds.
   Commit literal state and preset documents that pin the format.

### Phase 6: MS Control RS editor and stereo scope

1. **6.1 Editor** (`ms-control-rs:`, one commit per card group).
   Build the cards from the shared widgets: the strip, the bands, the utility and Listen controls, and the meters.
   The content is 740 to 1600 logical pixels wide, and its height follows the band count.
   Dim the controls that have no effect for the layout and polarities,
   and show the crossover frequencies that the processor applies.
2. **6.2 Settings and menus** (`ms-control-rs:`).
   Add the Pan law, Phase, and Slope to the shared sections, and a context menu to every element.
3. **6.3 Scope tap and projections** (`ms-control-rs:`).
   Push the final stereo output into the shared queue only while the scope is open and running.
   The output never depends on the tap.
   Add the Lissajous and polar projections and the automatic gain, with property tests of their bounds.
4. **6.4 Scope pictures** (`ms-control-rs:`, one commit per item).
   Add the Level, Frequency, and Phase colors, the Mid/Side history,
   the time-domain particles as dots or a connected trace,
   and the frequency-domain particles of the Polar level and the Position histogram.
   Take the layer levels and brightness from the C++ code at the time of the task,
   because <https://github.com/Esgrove/AudioBatch/issues/48> may still tune them.
5. **6.5 Scope card** (`ms-control-rs:`, one commit per item).
   Add the card with its title row and handle, the two by two grid, and the scope options in Settings and the menu,
   with the C++ defaults.
   Opening the card widens the editor, and closing it restores the exact width.
   A closed scope has no tap and no particle passes. A paused one keeps its picture and requests no frames.
   Show the frame rate on request, and dim the card for a mono output.

### Phase 7: Verification and delivery

1. **7.1 Parity host** (`tests:`, two commits).
   Add minimum-phase scenarios for ImageControl, with both slopes, recovery, crossover glides, and a Phase switch.
   Then let the host load MS Control, with scenarios for each bus layout, band count, Pan law, Listen choice,
   audition switch, and phase mode.
   Keep the existing limits of 1e-5 peak and 1e-6 RMS of full scale, with exact neutral and null checks.
   A larger difference is a bug to explain, not a reason for a wider limit.
2. **7.2 Fuzzing** (`tests:`).
   Add cargo-fuzz targets for the state and preset documents of both plugins and for the theme preference,
   built without the editor, to `rust/fuzz/`, with seeds of every version and malformed ones.
   Run them from `rust/fuzz.sh`, `plugins.yml`, and `fuzz.yml`.
3. **7.3 Realtime and Miri** (`tests:`, `ci:`).
   Extend `rtsan.sh` with both phase modes, a Phase switch, off-thread latency flags, the scope tap with a drained
   and a full queue, and every MS Control bus layout.
   Add the generic adapters and MS Control's host lifecycle to the Miri run.
4. **7.4 Packaging** (`build:`).
   Build, install, and version MS Control RS with the existing scripts, including `plugins/bump-version.sh`,
   the third-party notices, and the license audit.
   The Rust plugins get no installer today, and this plan does not add one.
5. **7.5 Compare with C++ again** (`docs:`, plus fixes with their own prefix).
   Review `git log 01155c05..HEAD -- plugins/shared plugins/image-control plugins/ms-control`,
   and port what is new or record why it does not apply.
6. **7.6 Documentation** (`docs:`).
   Add a README and an `ARCHITECTURE.md` for MS Control RS and the shared crates, and update the ImageControl RS ones.
   Update the root and plugin `AGENTS.md` and the commands in `.agents/commands/` that list the Rust plugin.
   Run `/audit-docs` over these files and fix the drift it finds. Remove this plan.
7. **7.7 Final verification**.
   Run the full applicable checks of `.agents/commands/all-checks.md` for the `plugins` scope,
   and fix every finding, warning, and failure.
   Look at both editors in a real host, in both themes and at every scale,
   and measure the scope and spectrogram at 144 Hz.

## Checks

Every commit:

- Run `rsorder --fix` on the changed Rust code, then `slb --fix` on every changed file, then the `prek` hooks.
- Run the tests of the touched packages with `cargo test -p <package>`.
- Run `./build.sh --debug --test`, `./lint.sh --check`, and `./format.sh --check` from the Rust plugin's directory.
- Check changed scripts with shfmt and `shellcheck -x`, and Python scripts with ruff and ty through uv.
- Run `plugins/build.sh --test` when the C++ parity host changes.
- Stage explicit paths. Do not amend or push without being asked.

Every phase:

- Run a guideline pass that follows `.agents/commands/guidelines-review.md` over the changed files.
- Validate the VST3 with pluginval, and run the parity host against the C++ bundles.
- Compare the existing benchmarks with a matched baseline after changes to processing or rendering.

Left to CI when working on Windows:

- The Audio Unit build, its host tests, and auval.
- RealtimeSanitizer, Miri, fuzzing, and coverage.
- The macOS build, tests, and editor hosts.

No task waits for these to be complete, but a failure they report goes back to the task that caused it.

## Risks

- **The extraction is the largest change.**
  It touches almost every Rust plugin file, so other work on them should wait until phase 2 has landed.
  The bit-exact comparison and the pinned state documents catch behavior changes, but not a changed picture.
- **Latency changes differ between hosts.**
  Some hosts apply a new latency only after playback stops.
  The tests can prove the notification, not the host's reaction.
- **Minimum-phase results may differ in the last bits.**
  Compilers contract multiply-adds differently, and recursive filters carry the difference on.
  Double precision should keep it far below the parity limits.
- **Automatic tests do not judge the look.**
  The light theme, solid layers, and scope brightness need a review by eye on macOS and Windows.
