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
5. Press **Bypass** to compare with the original.

At its default settings the output is the input, bit for bit.

## Controls

### Input

| Control | What it does |
| --- | --- |
| **Swap L/R** | Exchanges the left and the right channel |
| **Invert Left** | Turns the polarity of the left channel around |
| **Invert Right** | Turns the polarity of the right channel around |

Invert one channel when a sound disappears in mono.
Inverting both changes nothing that you can hear on its own.

### Levels and image

| Control | Range | What it does |
| --- | --- | --- |
| **Mid** | Off, −60 to +12 dB | The level of what both channels share |
| **Side** | Off, −60 to +12 dB | The level of what differs between the channels. Off makes the track mono |
| **Width** | 0.00 to 2.00 | Multiplies Side after the levels. 0 is mono, 1 is unchanged, and 2 doubles Side |
| **Recover** | 0 to 200% | Adds the Side that Width below 1 removes back to Mid, turned by 90° in phase |
| **Pan** | 100% left to 100% right | Moves the image toward one channel |
| **Output Gain** | −24 to +12 dB | The level of the output |

**Recover** helps when narrowing makes a sound lose its reverb or its detail.
It has no effect while Width is 1 or higher, or while Side is off.

### Bands

**Bands** chooses 2, 3, or 4 bands.
Each band has its own **Mid**, **Side**, and **Width**, which add to the main controls:
levels in dB add up, and widths multiply.
Hosts list them as **Band 1: Mid** and so on.
**Solo** plays one or several bands alone.

| Bands | Crossovers in use | Default |
| --- | --- | --- |
| 2 | **Low Crossover** | 120 Hz |
| 3 | and **Mid Crossover** | 500 Hz |
| 4 | and **High Crossover** | 5 kHz |

Neighbouring crossovers stay at least a third of an octave apart.
While every band is at its default, the sound skips the crossovers and stays bit for bit the same.
A higher window gives each slider of a band a line of its own.

### Listening

| Control | What it does |
| --- | --- |
| **Listen** | **Stereo** plays the output. **Mid** and **Side** play only that part, on both speakers |
| **Mono** | Folds what plays to mono, also while bypassed |
| **Delta** | Plays only what the plugin changes. Silence means that it changes nothing |
| **Bypass** | Passes the input through |

These are for checking and not part of presets.
They do affect renders, so turn them off when you are done.

### Editing

**Undo** and **Redo** step through your own edits.
**A** and **B** hold two complete sounds to compare, and the arrow button copies one to the other.
The preset menu loads, saves, renames, deletes, imports, and exports sounds.

## Meters

- **Mid** and **Side** show the peaks of the output.
  The bars fall at 24 dB per second, and the number keeps the highest peak until you click it.
- **Correlation** runs from −1 to +1. The line is live, the yellow highlight is the trend,
  and the trail is the recent range. [Correlation](#correlation) explains the numbers.
- **Width** is the level of Side relative to Mid. 0 is mono, and above 1 the Side is louder.

## Stereo scope

The handle at the right edge, or **Show stereo scope** in Settings, opens the scope.
It shows the output, after everything else.
**Single** shows one display and **Grid** four.
Choose a display with the arrows, its name, or the Left and Right keys.

![Mid points up and Side points sideways in the first three displays.](diagrams/stereo-image.svg)

| Display | What it shows | How to read it |
| --- | --- | --- |
| **Lissajous** | Every sample | A vertical line is mono, a cloud is wide, and a horizontal line is out of phase |
| **Polar sample** | The same samples in a half disc | As Lissajous, with everything folded to the upper half |
| **Polar level** | The level of each frequency in its direction | Louder is further out. A narrow beam is mono, and a fan is wide |
| **Mid/Side history** | The recent levels of Mid and Side | The closer Side comes to Mid, the wider the sound |
| **Position histogram** | The level at each position from left to right | A peak in the middle is centred, and a broad line is spread out |

With **Listen: Side** the speakers play the Side on both channels, which would look like mono.
The scope still draws it sideways, where the Side lies in the image,
so you can tell it from the Mid at a glance.

### Colours

**Level** tells how loud each sample is, in dBFS:

![Level colours.](diagrams/level-colours.svg)

**Frequency** tells which part of the spectrum a sound is in:

![Frequency colours.](diagrams/frequency-colours.svg)

**Phase** tells how the channels relate:

![Phase colours. Red parts disappear in mono.](diagrams/phase-colours.svg)

### Placement

**Placement** in Settings and in the menu of the scope chooses its side of the controls.
**Auto** picks the larger place, and moves the scope when you resize the window.
**Right**, **Left**, **Below**, and **Above** keep it where it is.
In a window that is too small for both, the scope covers the controls.

## Recipes

### Narrow the bass of a track

1. Leave **Bands** at 2, and set the crossover to between 100 and 150 Hz.
2. Set **Width** of band 1 to 0.00.

### Make a track wider without losing it in mono

1. Raise **Width** to between 1.10 and 1.40.
2. Watch the correlation. Lower Width if it stays below 0.
3. Compare with **Mono** on and off. The level should stay close.

### Bring a vocal forward

Raise **Mid** by 1 to 2 dB instead of the whole track, or lower **Side** by the same amount.

### Fix a track that disappears in mono

1. Look at Lissajous. A horizontal shape means that the channels are opposite.
2. Press **Invert Left** or **Invert Right**, and keep it if the shape turns upright.
3. If the shape stays round, lower **Width** and raise **Recover** instead.

### Place a mono track

Use **Pan**.
Side, Width, Recover, and Swap are dimmed, because a mono track has no Side.
Choose the **Pan law** in Settings by how much the level may rise:

![The level of both outputs for a mono track. Transfer adds the lost channel to the other one, up to 6 dB louder. Balance keeps the level of the other one.](diagrams/pan-laws.svg)

### Hear what is in the Side

Press **Side** in **Listen**.
Reverb and effects are normal there.
A lead vocal or a kick in the Side is a sign of a phase problem.

## Filter phase

**Phase** and **Slope** in Settings choose the crossovers of the bands.
Minimum is the default here, because it adds no latency.
They matter only while a band differs from its default, or while Recover is on.

<!-- include: crossover-phase.md -->

## Settings

### Processing settings

| Setting | Choices | What it does |
| --- | --- | --- |
| **Pan law** | Transfer, Balance | How Pan moves the sound |
| **Phase** | Linear, Minimum | The kind of the crossovers. See [Filter phase](#filter-phase) |
| **Slope** | 24 dB/oct, 48 dB/oct | How steep the minimum-phase crossovers are |

### Stereo scope settings

| Setting | Choices | What it does |
| --- | --- | --- |
| **Show stereo scope** | On or off | Opens the scope |
| **Layout** | Single, Grid | One display, or four |
| **Placement** | Auto, Right, Left, Below, Above | The side of the controls that the scope stands on |
| **Display** | Five displays | What the scope shows |
| **Rendering** | Particles, Solid | How the scope is drawn |
| **Colours** | Level, Frequency, Phase | What the colours of the scope tell |
| **Trace** | Dots, Connected | Draws the samples as dots or as a line |
| **Persistence** | 0.05 to 3 s | How long the picture takes to fade |
| **Gain** | Auto, 0 to 24 dB | Enlarges the picture of quiet sounds. It does not change the sound |
| **History span** | 5 to 60 s | How much time the Mid/Side history shows |
| **Pause scope** | On or off | Stops the picture |
| **Show frame rate** | On or off | The refresh rate of the scope |

### Interface settings

| Setting | Choices | What it does |
| --- | --- | --- |
| **Theme** | Dark, Light | The colours of every ImageControl and MS Control editor |
| **Editor scale** | 100 to 200% | The size of every control and of the window |
| **Meter range** | −60 to −24, −24 to +12 dBFS | The bottom and the top of the peak meters |

Only Pan law, Phase, and Slope change the sound.
**User guide** at the bottom of Settings opens this page.
Click the version below it to copy it, such as for a bug report.

## Keyboard and mouse

The shortcuts work while the plugin window has the focus and the host passes the keys on.

| Action | macOS | Windows |
| --- | --- | --- |
| Undo | Cmd+Z | Ctrl+Z |
| Redo | Cmd+Shift+Z or Cmd+Y | Ctrl+Shift+Z or Ctrl+Y |
| Bypass | Cmd+B | Ctrl+B |
| Delta | Cmd+D | Ctrl+D |
| Settings | Cmd+comma | Ctrl+comma |
| Change the display of the scope | Left and Right | Left and Right |
| Menu of an element | Right-click or Control-click | Right-click or Shift+F10 |

| Control | Gesture |
| --- | --- |
| Reset | Double-click the slider |
| Fine steps | Hold Shift while you drag, scroll, or press an arrow key |
| Type a value | Click the number, type, and press Return |
| Show one display of the grid alone | Double-click it, and again to return |

## Presets and projects

A preset holds every sound setting, including the band count, the crossovers, Phase, Slope, and the Pan law.
Listen, Mono, Delta, Solo, Bypass, and the display settings are not part of it.
The host saves both sounds, A and B, with the project, so a project never needs the preset files.

| System | Folder of the presets |
| --- | --- |
| macOS | `~/Library/Application Support/esgrove/MSControl/Presets` |
| Windows | `%APPDATA%\esgrove\MSControl\Presets` |

## Troubleshooting

| Problem | What to check |
| --- | --- |
| I hear nothing | Turn **Delta** off, and set **Listen** to Stereo |
| Side and Width are dimmed | The track is mono, so it has no Side |
| Recover does nothing | It needs **Width** below 1 and **Side** above Off |
| Everything I play is late | Phase is Linear. Choose Minimum in Settings |
| A parallel track sounds hollow | The phase shift of Minimum works against the dry copy. Choose Linear, or turn Recover and the band changes off |
| Turning Recover on or off clicks softly | Minimum fades between two phase responses for 20 ms. Leave it on, or choose Linear |
| The scope is empty | It needs a stereo output, and Direct3D 11 on Windows or Metal on macOS. The sound does not depend on it |

<!-- include: stereo.md -->

## How it works

![The signal flow. Every change glides over 20 ms, so no control clicks.](diagrams/ms-control-flow.svg)

### Levels, Width, and Recover

The main controls and the trims of a band work together.
With the levels $g_M$ and $g_S$ in dB of the main controls, $m$ and $s$ of the band, and the widths $w_0$ and $w_b$:

$$G_M = 10^{(g_M + m)/20}, \qquad G_S = 10^{(g_S + s)/20}, \qquad w = w_0 \, w_b$$

$$M' = G_M M + r \, \max(0, 1 - w) \, G_S \, Q(S)$$

$$S' = w \, G_S \, S$$

$r$ is Recover from 0 to 2, and $Q(S)$ is the Side with every frequency turned by 90°.
Without that turn, adding the Side to the Mid would only bring back the left channel, because $M + S = L$.

![The Side that Width leaves, and the part of the removed Side that Recover adds to Mid.](diagrams/recover.svg)

### Recover without latency

A filter cannot turn every frequency by exactly 90° without a delay.
MS Control instead passes the Mid and the Side through two different chains of allpass filters,
which keep every level and shift the phase.
Their phases are not flat, but they differ by 90° to within 1° from 20 Hz to 20 kHz.
Each section of the chains, with its coefficient $a$, is:

$$A(z) = \frac{a - z^{-2}}{1 - a \, z^{-2}}, \qquad |A| = 1$$

This is why Recover shifts the phase of the whole track while it is on.
With Linear phase, a symmetric filter does the same with latency and without that shift.

### Pan

For a Pan of $p$ to the right, from 0 to 1, Transfer moves signal to the other channel:

$$L' = (1 - p) \, L, \qquad R' = R + p \, L$$

Balance only turns one channel down:

$$L' = (1 - p) \, L, \qquad R' = R$$

### Crossovers

The minimum-phase crossovers are Linkwitz-Riley filters, which are a Butterworth low-pass filter applied twice.
With $s = jf/f_c$, the 24 dB/oct low-pass and high-pass filters are:

$$
H_{\mathrm{low}} = \left( \frac{1}{s^2 + \sqrt{2} \, s + 1} \right)^2, \qquad
H_{\mathrm{high}} = \left( \frac{s^2}{s^2 + \sqrt{2} \, s + 1} \right)^2
$$

At the crossover both are at −6 dB and in phase, so they add to exactly one in level.
The sum turns the phase by 180° at the crossover, and by 360° far above it.
With 48 dB/oct both numbers double.
A band below a further crossover passes the allpass of that crossover too,
so all bands have the same phase and add up without a dip.

The linear-phase crossovers are symmetric filters of 8193 samples at 48 kHz.
Their latency is half of the filter and one block of 256 samples:

$$T = \frac{4096 + 256}{48\,000 \, \mathrm{Hz}} = 90.7 \, \mathrm{ms}$$

### Correlation and width

The meters average the products of the channels with a time constant of 150 ms, after removing any DC offset.
With the averages $\sigma_L^2$, $\sigma_R^2$, and $c$ of $L^2$, $R^2$, and $LR$:

$$
\rho = \frac{c}{\sigma_L \, \sigma_R}, \qquad
\mathrm{width} = \sqrt{\frac{\sigma_L^2 + \sigma_R^2 - 2c}{\sigma_L^2 + \sigma_R^2 + 2c}}
$$

### Scope displays

Lissajous draws each sample at a point that is the stereo image turned by 45°, so Mid points up:

$$x = \frac{R - L}{\sqrt{2}}, \qquad y = \frac{L + R}{\sqrt{2}}$$

Polar sample mirrors the points with a negative $y$ through the centre,
so both halves of a wave lie on top of each other.

Polar level gives each frequency one direction, from the balance $b$ of the channels and their coherence $c$:

$$\theta = \frac{1}{2} \, \mathrm{atan2} \left( b, \; c \, \sqrt{1 - b^2} \right), \qquad b = \frac{|X_R|^2 - |X_L|^2}{|X_R|^2 + |X_L|^2}$$

$\theta$ is 0 for mono, ±45° for a single channel, and ±90° for opposite channels.

With **Listen: Side** both speakers play $S$, which would be a vertical line.
The scope turns the right channel around again, so the sound lies along $x$, the direction of the Side.
