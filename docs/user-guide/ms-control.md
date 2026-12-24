# MS Control User Guide

MS Control sets the level, the width, and the position of a single track with Mid and Side.
It adds no latency by default, so it fits on every track of a mix, and in live use.
Up to four bands and a stereo scope are there when you need them.

This guide covers both versions, MS Control and MS Control RS.
They have the same controls and the same sound.

## Quick start

1. Insert MS Control on a track.
2. Lower **Width** to make the track narrower, or raise it to make it wider.
3. Use **Pan** to place it.
4. Press **Mono** to check that the track is still there in mono, and press it again.
5. Compare with **Bypass**. Match the loudness with **Output Gain** and check the channel peaks in the host.
6. If only the bass needs narrowing, reset the main Width to 1.00 and work on band 1 instead.

At its default settings the output is the input, bit for bit.

![Signal flow for stereo input.](diagrams/ms-control-flow.svg)

## Controls

### Global input controls

| Control          | What it does                                   |
| ---------------- | ---------------------------------------------- |
| **Swap L/R**     | Exchanges the left and the right channel       |
| **Invert Left**  | Turns the polarity of the left channel around  |
| **Invert Right** | Turns the polarity of the right channel around |

These switches affect the whole track before any split. Swap comes first, then the two polarity switches.
Use them for a reversed stereo recording or a known wiring error.
Inverting both reverses the waveform without changing the stereo balance.
It can change how the track adds to other microphones.

### Levels and image

| Control         | Range                   | What it does                                                                                  |
| --------------- | ----------------------- | --------------------------------------------------------------------------------------------- |
| **Mid**         | Off, −60 to +12 dB      | The level of the half-sum of the channels                                                     |
| **Side**        | Off, −60 to +12 dB      | The level of what differs between the channels. Off removes Side before Recover and Pan       |
| **Width**       | 0.00 to 2.00            | Scales the channel difference before Pan. 0 removes it, 1 keeps it and 2 raises it by 6.02 dB |
| **Recover**     | 0 to 200%               | Feeds a phase-shifted share of the Side removed by narrowing into Mid                         |
| **Pan**         | 100% left to 100% right | Moves the image toward one channel                                                            |
| **Output Gain** | −24 to +12 dB           | The level of the output                                                                       |

**Recover** helps when narrowing makes a sound lose its reverb or its detail.
One Recover setting serves all bands.
It adds signal only where the combined Width is below 1 and Side is present and turned up.
In Minimum mode, nonzero Recover can still change the phase of the whole track even when it adds no signal.
See [Width and Recover](#width-and-recover) for listening examples and the signal math.

### Bands

**Bands** chooses 2, 3, or 4 bands.
On stereo input, each band has three icon toggles in addition to the global input switches.
Reducing the band count keeps the hidden bands' trims and switches.
They have no effect until those bands are active again.
Look for opposing arrows for **Swap** and a slashed circle marked **L** or **R** for polarity.
After the split, **Swap** exchanges the channels of that band,
then **Invert L** and **Invert R** reverse the polarity of the resulting channels.
This happens before Mid and Side gains, Width and Recover. The band switches are unavailable on mono input.

Each band has its own **Mid**, **Side** and **Width** trims.
Mid and Side levels add to the main settings in dB. Widths multiply.
For example, main Width 1.20 and band Width 0.75 give 0.90, so Recover can act in that band.
Pan moves the joined bands, not each band separately.
Hosts list them as **Band 1: Mid** and so on.
**Solo** plays one or several bands alone.

| Bands | Crossovers in use      | Default |
| ----- | ---------------------- | ------- |
| 2     | **Low Crossover**      | 120 Hz  |
| 3     | and **Mid Crossover**  | 500 Hz  |
| 4     | and **High Crossover** | 5 kHz   |

Neighbouring crossovers stay at least a third of an octave apart.
With neutral trims and band switches and all bands audible, the sound does not need a split.
The main controls still work, and Linear still adds delay.
Make the window taller to give each band slider a line of its own.

### Listening

| Control    | What it does                                                                            |
| ---------- | --------------------------------------------------------------------------------------- |
| **Listen** | **Stereo** plays the output. **Mid** and **Side** play only that part, on both speakers |
| **Mono**   | Folds what plays to mono, also while bypassed                                           |
| **Delta**  | Subtracts an aligned dry reference for the audible bands before Listen                  |
| **Bypass** | Passes the input through                                                                |

To hear just a bass edit, solo band 1, leave Output Gain at 0 dB and switch on Delta.
Listen in Stereo first, then select Side to hear the difference signal's Side on both speakers.
Bypass skips Delta and Listen, not Mono.
Before rendering, restore Stereo and clear Solo, Delta, Mono and Bypass.
These checks affect the output but are not in presets.

### Editing

**Undo** and **Redo** step through your own edits.
**A** and **B** hold two complete sounds to compare, and the arrow button copies one to the other.
The preset menu loads, saves, renames, deletes, imports, and exports sounds.

## Meters

The meters follow the final output, including Listen, Bypass and Mono.

- **Mid** and **Side** show sample peaks, not channel or true peaks.
  The bars fall at 24 dB per second, and the number keeps the highest peak until you click it.
- **Correlation** runs from −1 to +1. The line is live, the yellow highlight is the trend,
  and the trail is the recent range. [Correlation](#correlation) explains the numbers.
- **Width** is the measured Side-to-Mid RMS ratio, not the Width setting. Zero means no Side.
  Above 1 the Side is stronger. One channel alone gives width 1 and no correlation.

A mono output has no stereo readings. With **Listen: Side** on stereo output, both channels play the same signal,
so the meters show Mid even though the scope deliberately shows Side.

## Stereo scope

The handle at the right edge, or **Show stereo scope** in Settings, opens the scope.
It shows the output, after everything else.
**Single** shows one display and **Grid** four.
Choose a display with the arrows, its name, or the Left and Right keys.

![Mid points up and Side points sideways in the first three displays.](diagrams/stereo-image.svg)

| Display                | What it shows                                 | How to read it                                                                                                                           |
| ---------------------- | --------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| **Lissajous**          | Stereo sample pairs                           | A vertical line means identical channels, a diagonal can mean one channel alone, and a horizontal line means equal and opposite channels |
| **Polar sample**       | The same samples in a half disc               | As Lissajous, with everything folded to the upper half                                                                                   |
| **Polar level**        | The level of each frequency in its direction  | Louder is further out. A vertical beam suggests mono. A tilted beam can be a single panned source                                        |
| **Mid/Side history**   | Recent Mid and Side peaks                     | Compare attacks and tails. The peaks can occur at different times                                                                        |
| **Position histogram** | The level at each position from left to right | A central peak means similar channel levels, not necessarily matching phase                                                              |

With **Listen: Side** the speakers play the Side on both channels, which would look like mono.
The scope still draws it sideways, where the Side lies in the image,
so you can tell it from the Mid at a glance.

### Colours

**Level** uses the louder channel of each sample pair in Lissajous and Polar sample.
Polar level uses spectral power instead. The scale is in dBFS:

![Level colours.](diagrams/level-colours.svg)

**Frequency** separates the sample plots into low, middle and high components at 250 Hz and 4 kHz.
These boundaries do not follow the audio crossovers. Polar level colours individual frequencies:

![Frequency colours.](diagrams/frequency-colours.svg)

**Phase** uses short-term correlation (10 ms) in the sample plots, and local spectral coherence in Polar level.
The meter averages over a longer interval:

![Phase colours. Red warns of possible cancellation. Check in mono.](diagrams/phase-colours.svg)

### Placement

**Placement** in Settings and in the menu of the scope chooses its side of the controls.
**Auto** picks the larger place, and moves the scope when you resize the window.
**Right**, **Left**, **Below**, and **Above** keep it where it is.
In a window that is too small for both, the scope covers the controls.

## Recipes

### Narrow the bass of a track

1. Leave **Bands** at 2, and set the crossover to between 100 and 150 Hz.
2. Solo band 1, listen for how much of the instrument falls below the split, then clear Solo.
3. Set band 1 **Width** to 0.00. Leave main Width at 1.00 and Pan centred.
4. If the low notes lose body, try Recover at 50%. Listen again with the upper band playing.

### Make a track wider without losing it in mono

1. Raise **Width** to between 1.10 and 1.40.
2. Watch the correlation. Lower Width if it stays below 0.
3. Compare with **Mono** on and off. Listen for the lead and the attack, not just overall volume.
   Widening alone does not raise the Mid level, but it can raise stereo peaks.

### Bring a vocal forward

If the vocal is centred, raise **Mid** by 1 to 2 dB or lower **Side** by the same amount.
Compare at matched loudness. Other centred sounds will move with the vocal.

### Fix a track that disappears in mono

1. Compare stereo and mono. A nearly horizontal Lissajous trace suggests opposite polarity.
2. If the whole track is affected, try global **Invert Right**.
   If only the bass vanishes, try **Invert R** in band 1 instead.
3. Clear Solo and check the result with the other tracks, especially near the crossover.
   Undo the inversion if the centre thins out elsewhere. A timing mismatch calls for alignment, not a polarity switch.

If the channels are simply reversed, use **Swap** instead. Two swaps, one global and one in a band,
restore that band's original orientation when all polarity switches are off.

### Place a mono track

Use a mono input and stereo output. The input is copied to both sides, so **Pan** can place it.
With ordinary polarity there is no Side to widen. Inverting one copy makes the pair cancel in mono.
On mono input Recover is disabled. On mono output Pan has no effect, and **Invert Left** reverses the single channel.
Choose the **Pan law** in Settings by how much the level may rise:

![The level of both outputs for a mono track. Transfer adds the lost channel to the other one, up to 6 dB louder. Balance keeps the level of the other one.](diagrams/pan-laws.svg)

### Hear what is in the Side

Press **Side** in **Listen**.
Reverb and effects are normal there.
If a centred lead or kick is strong there, check for intentional doubling or panning before suspecting a phase problem.

## Settings

Open Settings with the gear or the keyboard shortcut below.
For a quiet track, raise scope Gain rather than Output Gain to enlarge the trace without changing the mix.
Use a short Persistence to follow attacks and a longer one to see where a reverb tail sits.

### Processing settings

Leave **Minimum** on for recording. Choose **Linear** for a parallel path with host delay compensation.
It adds about 91 ms at 48 kHz even with neutral bands. Slope only affects active Minimum crossovers.
Pan law, band count, Phase and Slope are not automatable.

| Setting     | Choices              | What it does                                                                    |
| ----------- | -------------------- | ------------------------------------------------------------------------------- |
| **Pan law** | Transfer, Balance    | Transfer moves the attenuated part across. Balance just turns down the far side |
| **Phase**   | Linear, Minimum      | The kind of the crossovers. See [Filter phase](#filter-phase)                   |
| **Slope**   | 24 dB/oct, 48 dB/oct | How steep the minimum-phase crossovers are                                      |

### Stereo scope settings

| Setting               | Choices                         | What it does                                               |
| --------------------- | ------------------------------- | ---------------------------------------------------------- |
| **Show stereo scope** | On or off                       | Opens the scope                                            |
| **Layout**            | Single, Grid                    | One display, or four                                       |
| **Placement**         | Auto, Right, Left, Below, Above | The side of the controls that the scope stands on          |
| **Display**           | Five displays                   | What the scope shows                                       |
| **Rendering**         | Particles, Solid                | How the scope is drawn                                     |
| **Colours**           | Level, Frequency, Phase         | What the colours of the scope tell                         |
| **Trace**             | Dots, Connected                 | Draws dots or a line in Lissajous and Polar sample         |
| **Persistence**       | 0.05 to 3 s                     | How long the picture takes to fade                         |
| **Gain**              | Auto, 0, 6, 12, 18 or 24 dB     | Enlarges the sample plots without changing audio or meters |
| **History span**      | 5, 10, 30 or 60 s               | How much time the Mid/Side history shows                   |
| **Pause scope**       | On or off                       | Stops the picture                                          |
| **Show frame rate**   | On or off                       | The refresh rate of the scope                              |

### Interface settings

| Setting          | Choices                     | What it does                                            |
| ---------------- | --------------------------- | ------------------------------------------------------- |
| **Theme**        | Dark, Light                 | The colours of every ImageControl and MS Control editor |
| **Editor scale** | 100 to 200%                 | The size of every control and of the window             |
| **Meter range**  | −60 to −24, −24 to +12 dBFS | The bottom and the top of the peak meters               |

Only Pan law, Phase, and Slope change the sound.
**User guide** at the bottom of Settings opens this page.
Click the version below it to copy it, such as for a bug report.

## Keyboard and mouse

The shortcuts work while the plugin window has the focus and the host passes the keys on.

| Action                          | macOS                        | Windows                  |
| ------------------------------- | ---------------------------- | ------------------------ |
| Undo                            | Cmd+Z                        | Ctrl+Z                   |
| Redo                            | Cmd+Shift+Z or Cmd+Y         | Ctrl+Shift+Z or Ctrl+Y   |
| Bypass                          | Cmd+B                        | Ctrl+B                   |
| Delta                           | Cmd+D                        | Ctrl+D                   |
| Settings                        | Cmd+comma                    | Ctrl+comma               |
| Change the display of the scope | Left and Right               | Left and Right           |
| Menu of an element              | Right-click or Control-click | Right-click or Shift+F10 |

| Control                            | Gesture                                                  |
| ---------------------------------- | -------------------------------------------------------- |
| Reset                              | Double-click the slider                                  |
| Fine steps                         | Hold Shift while you drag, scroll, or press an arrow key |
| Type a value                       | Click the number, type, and press Return                 |
| Show one display of the grid alone | Double-click it, and again to return                     |

## Presets and projects

A preset holds the global input switches and each band's **Swap**, **Invert L** and **Invert R** toggles.
It also holds the gains, Width, Recover, Pan, band count, crossovers, Phase, Slope and Pan law.
Listen, Mono, Delta, Solo, Bypass, and the display settings are not part of it.
The host saves both sounds, A and B, with the project, so a project never needs the preset files.
Older projects and presets without the band channel switches load with all three off in every band.
MS Control uses XML presets in the folders below.
MS Control RS uses separate JSON presets. Replace `MSControl` in each path with `MSControl RS`.
The files are not interchangeable.

| System  | Folder of the presets                                     |
| ------- | --------------------------------------------------------- |
| macOS   | `~/Library/Application Support/esgrove/MSControl/Presets` |
| Windows | `%APPDATA%\esgrove\MSControl\Presets`                     |

## Troubleshooting

| Problem                            | What to check                                                                                                  |
| ---------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| I hear nothing                     | Turn **Delta** off, and set **Listen** to Stereo                                                               |
| Side and Width are dimmed          | The track is mono, so it has no Side                                                                           |
| Recover does nothing               | Check stereo input, Side content and both Side gains. Main Width times band Width must be below 1              |
| Everything I play is late          | Phase is Linear. Choose Minimum in Settings                                                                    |
| A parallel track sounds hollow     | The phase shift of Minimum works against the dry copy. Choose Linear, or turn Recover and the band changes off |
| A switch briefly changes the level | Compare settled settings. Phase changes fade out and back in                                                   |
| The scope is empty                 | It needs a stereo output, and Direct3D 11 on Windows or Metal on macOS. The sound does not depend on it        |

<!-- include: stereo.md -->

<!-- include: width-recovery.md -->

## How MS Control combines the bands

### Main settings and band trims

For one active band, let $m,s$ be the main Mid and Side gains in dB and $m_b,s_b$ the matching trims in dB.
Let $w_0,w_b$ be the main and band Width multipliers.
The effective linear gains $G_M,G_S$ and Width $w$ for [Width and Recover](#width-and-recover) are

$$G_M=10^{(m+m_b)/20}, \qquad G_S=10^{(s+s_b)/20}, \qquad w=w_0 w_b$$

Off at either gain stage makes the corresponding gain zero.
Both Width controls range from 0 to 2, so the product can reach 4.
Unlike ImageControl's full band Width, the main Width here enters each band's recovery calculation before summation.
For example, main Width 0.80 and band Width 1.25 give unity, so that band contributes no recovered signal.
The same Recover percentage applies to every band. There is no second Width stage after Pan.

### Pan laws

Let $L,R$ be the left and right samples of the joined bands and $L',R'$ the panned samples before Output Gain.
For rightward Pan, $p$ runs from 0 at centre to 1 at hard right.
Let $k$ be 1 for Transfer and 0 for Balance:

$$L'=(1-p)L, \qquad R'=R+kpL$$

For leftward Pan exchange left and right throughout and use the positive distance from centre.
Transfer preserves the sum, not the power.
At hard right identical inputs double on the right and opposite inputs cancel.
Balance leaves the right channel unchanged, so a duplicated mono input loses 6.02 dB in the mono fold at hard right.

### Correlation and measured width

The meters use exponential averages with a 150 ms time constant.
Let $v_L,v_R$ be the left and right output variances (mean square minus squared mean)
and $c$ their covariance (mean product minus product of means).
Correlation $\rho$ and the measured Side-to-Mid RMS ratio $q$ are

$$\rho=\frac{c}{\sqrt{v_L v_R}}, \qquad q=\sqrt{\frac{v_L+v_R-2c}{v_L+v_R+2c}}$$

Correlation needs both channels above −100 dBFS RMS after centring.
If Mid is at or below that threshold, width is infinite with Side above threshold and unavailable otherwise.

### Scope coordinates

For a left and right sample pair $L,R$ in the scope feed, Lissajous uses horizontal coordinate $x$ positive right
and vertical coordinate $y$ positive up, before display gain:

$$x=\frac{R-L}{\sqrt{2}}, \qquad y=\frac{L+R}{\sqrt{2}}$$

Polar sample negates both coordinates when $y$ is negative. This folds opposite polarities through the origin.
Listen Side reverses the right channel for the scope only, keeping Side horizontal in these views.

Polar level uses a bin's level over the meter range for its radius.
Across a 1/32-octave neighbourhood, let $P_L,P_R$ be summed left and right spectral powers
and $K$ the sum of the real parts of each left spectrum value times the conjugate of its right counterpart.
For nonzero powers, the left-positive balance $b$ and signed coherence $c$ are

$$b=\frac{P_L-P_R}{P_L+P_R}, \qquad c=\frac{K}{\sqrt{P_L P_R}}$$

The angle $\theta$ from vertical is positive **left**.
Here $\mathrm{atan2}$ gives the quadrant-aware angle in radians from its second argument towards its first:

$$\theta=\frac{1}{2}\,\mathrm{atan2}\left(b,c\sqrt{1-b^2}\right)$$

Equal in-phase channels point up. With one channel alone the balance is +1 or −1 and coherence is undefined.
The display places the signal 45° towards the active channel.
Nearly balanced bins with negative coherence are drawn on both horizontal edges rather than jumping between sides.
The position histogram instead groups power by channel level difference,
so opposite but equally loud channels still appear in the centre.

## Filter phase

<!-- include: crossover-phase.md -->
