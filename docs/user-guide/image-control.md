# ImageControl User Guide

ImageControl changes the width and the stereo position of a sound in four frequency bands,
and shows where in the stereo image each frequency lies.
It is made for the stereo bus and for mastering, and works on any stereo track.

This guide covers both versions, ImageControl and ImageControl RS.
They have the same controls and the same sound.

## Quick start

1. Insert ImageControl on a stereo track or on the stereo bus, before the limiter.
2. Play the loudest part of the song.
   The spectrogram shows bass at its left end and treble at its right end,
   with the left channel at the top and the right channel at the bottom.
3. Pull **Width** of the **Low** band down to 0.00 to make the bass mono.
4. Raise **Width** of the **High** band to about 1.20 to open the highs.
5. Press **Mono** and check that nothing important disappears. Press it again to turn it off.
6. Press **Bypass** to compare with the original.

At its default settings ImageControl changes nothing.
With the default Linear phase the output is then the input bit for bit, only later by the latency.

> The default Linear phase adds a latency of about 90 ms.
> Choose **Phase: Minimum** in Settings for recording and live use.
> [Filter phase](#filter-phase) tells which to use when.

## Controls

### Band controls

Each of the four bands, **Low**, **Low Mid**, **High Mid**, and **High**, has the same controls.

| Control | Range | What it does |
| --- | --- | --- |
| **Mid** | Off, −60 to +12 dB | The level of what both channels share |
| **Side** | Off, −60 to +12 dB | The level of what differs between the channels. Off makes the band mono |
| **Width** | 0.00 to 2.00 | Multiplies Side after the levels. 0 is mono, 1 is unchanged, and 2 doubles Side |
| **Recover** | 0 to 200% | Adds the Side that Width below 1 removes back to Mid, turned by 90° in phase |
| **Pan** | 100% left to 100% right | Moves the band toward one channel, after its width |
| **Solo** | On or off | Plays this band only. Solo several bands to hear them together |
| **Link** | On or off | An edit of Mid moves Side by the same amount, so the whole band gets louder or quieter |

**Width and Side do almost the same thing.**
Use Side for a level in dB, and Width for the amount of stereo.
Width is also what Recover follows.

**Recover** helps when narrowing makes a sound lose its reverb or its detail.
It has no effect while Width is 1 or higher, or while Side is off.
Start at 100% and lower it until the band sounds natural.

### Crossovers

Three crossovers divide the bands, at 100 Hz, 500 Hz, and 5 kHz by default.
Hosts list them as **Low Crossover**, **Mid Crossover**, and **High Crossover**.
Drag a line in the spectrogram to move a crossover, and double-click it to reset it.
Neighbouring crossovers stay at least a third of an octave apart.

### Full band controls

The panel at the right edge works on the joined bands.
Open it with its chevron, or with **Show full band controls** in Settings.

| Control | Range | What it does |
| --- | --- | --- |
| **Mid** | Off, −60 to +12 dB | The level of Mid of the whole output |
| **Side** | Off, −60 to +12 dB | The level of Side of the whole output |
| **Width** | 0.00 to 2.00 | Multiplies Side of the whole output, including what the band pans create |

Hosts list them as **Full Band: Mid**, **Full Band: Side**, and **Full Band: Width**.

### Header

| Control | What it does |
| --- | --- |
| **Undo** and **Redo** | Step through your own edits. Host automation and display settings are not part of them |
| **A** and **B** | Two complete sounds to compare. The arrow button copies one to the other |
| **Presets** | Load, save, rename, delete, import, and export sounds |
| **Pre** and **Post** | Choose whether the spectrogram shows the input or the output |
| **Output Gain** | The level of the output, from −24 to +12 dB |
| **Mono** | Folds the output to mono. It is part of the sound and of renders, so turn it off again |
| **Delta** | Plays only what the plugin changes. Silence means that it changes nothing |
| **Bypass** | Passes the input through, with the same latency, so the timing does not jump |

## Displays

### Spatial spectrogram

- **Sideways** is the frequency, from 16 Hz at the left to 20 kHz at the right.
- **Up and down** is the stereo position, with the left channel at the top, the centre in the middle,
  and the right channel at the bottom.
- **Brightness** is the level. It adapts to the material, so it is not an absolute level meter.

The position follows only the level difference between the channels.
A sound of equal level in both channels stands in the centre even when it is out of phase.
Use the phase colours or the correlation meters to see that.

![How far from the centre a sound is drawn, by how much louder it is in one channel. Midpoint and Edge in Settings move the two marked points.](diagrams/position-curve.svg)

With **Colour: Frequency**, the colours tell the frequency:

![Frequency colours.](diagrams/frequency-colours.svg)

With **Colour: Phase coherence**, the colours tell how the channels relate at each frequency:

![Phase coherence colours. Red parts disappear in mono, so narrow that band or check it in mono.](diagrams/phase-colours.svg)

### Position profile

**Show position profile** in Settings draws a curve over the left end of the spectrogram, between 16 and 24 Hz.
It shows how much sound lies at each stereo position, at the same heights as the spectrogram.
The loudest position reaches the furthest, and the lines mark every 12 or 24 dB below it.
**Profile range** sets how far down the curve reaches.

### Correlation meters

Each band has a meter from −1 to +1, and the full band panel has one for the whole output.

- The **line** is the correlation right now.
- The **yellow highlight** is its trend, and the number follows it.
- The **trail** is the range that it covered recently.

A meter without a reading means that the band is silent, or that one channel is.
[Correlation](#correlation) explains the numbers.

### History

**Show correlation and width history** adds a graph below the meters.
Yellow is the correlation, from −1 at the bottom to +1 at the top.
Blue is the width, from mono at the bottom to 2 at the top, where Side is twice as loud as Mid.
The newest reading is at the right edge.

### Peak meters

The full band panel shows the peaks of Mid in blue and of Side in green, after everything else, including Mono.
The bars fall at 24 dB per second.
The thin marker holds the recent peak for one second, and then falls at 12 dB per second.
The number keeps the highest peak until you click it, and stands out above 0 dBFS.

## Recipes

### Make the bass mono

1. Move the lowest crossover to between 100 and 150 Hz.
2. Set **Width** of **Low** to 0.00.
3. If the bass loses body, raise **Recover** of **Low** to between 50 and 100%.

### Widen the highs safely

1. Set **Width** of **High** to between 1.10 and 1.40.
2. Watch the correlation of the band. Lower Width if it stays below 0.
3. Press **Mono**, and check that cymbals and vocals keep their level.

### Fix a sound that disappears in mono

1. Choose **Colour: Phase coherence**, and look for red parts.
2. Lower **Width** of the band that holds them until the red turns purple.
3. Raise **Recover** until the detail returns.
4. Compare with **Mono** on and off.

If every band is red and the correlation stays near −1, one channel has the wrong polarity.
Invert it with MS Control instead of narrowing it here.

### Move a sound without moving the rest

1. **Solo** the band that holds the sound, and narrow it with the crossovers around it.
2. Turn **Solo** off, and use **Pan** of that band.

A band that is panned all the way can peak up to 6 dB higher in its channel, so check the peak meters.

### Hear what you changed

Turn **Delta** on.
What you hear is the difference between the output and the input, and nothing else.

## Filter phase

**Phase** and **Slope** are in the Processing section of Settings.
They are part of the sound and of presets, but hosts cannot automate them.

<!-- include: crossover-phase.md -->

## Settings

### Processing settings

| Setting | Choices | What it does |
| --- | --- | --- |
| **Phase** | Linear, Minimum | The kind of the crossovers. See [Filter phase](#filter-phase) |
| **Slope** | 24 dB/oct, 48 dB/oct | How steep the minimum-phase crossovers are |

### Appearance settings

| Setting | Choices | What it does |
| --- | --- | --- |
| **Colour** | Frequency, Phase coherence | What the colours of the spectrogram tell |
| **Frequency scale** | Logarithmic, Mel | Logarithmic gives each octave the same room. Mel gives less to the bass |
| **Rendering** | Particles, Solid layers | How the spectrogram is drawn |
| **Contrast** | 0 to 100% | How much loud sound stands out against quiet sound |

### Stereo position settings

| Setting | Choices | What it does |
| --- | --- | --- |
| **Midpoint (50%)** | 3 to 24 dB | The level difference that is drawn half way to the edge |
| **Edge (99%)** | 12 to 60 dB | The level difference that is drawn at the edge |

### Correlation settings

| Setting | Choices | What it does |
| --- | --- | --- |
| **Show band correlation** | On or off | The correlation meter of each band |
| **Smooth correlation numbers** | On or off | Numbers that follow the trend, or the live reading |
| **Show correlation and width history** | On or off | The history graphs of the bands |
| **History span** | 5 to 60 s | How much time the history graphs show |
| **History shows** | Both, Correlation, Width | What the history graphs show |
| **Show full band controls** | On or off | The panel at the right edge |
| **Show full band history** | On or off | The history graph in that panel |

### Display behavior settings

| Setting | Choices | What it does |
| --- | --- | --- |
| **Persistence** | 0.05 to 3 s | How long the picture, the trends, and the profile take to fade |
| **Maximize spectrogram** | On or off | A larger plot with its labels inside |
| **Show position profile** | On or off | The curve of the energy at each position |
| **Profile range** | 24 to 60 dB | How far down the profile reaches |
| **Hide spectrogram** | On or off | Leaves only the controls |
| **Stop spectrogram analysis** | On or off | Saves processor and graphics work. The sound is still processed |
| **Show frame rate** | On or off | The refresh rate of the spectrogram |

### Interface settings

| Setting | Choices | What it does |
| --- | --- | --- |
| **Theme** | Dark, Light | The colours of every ImageControl and MS Control editor |
| **Editor scale** | 100 to 200% | The size of every control and of the window |
| **Meter range** | −60 to −24, −24 to +12 dBFS | The bottom and the top of the peak meters |

Only Phase and Slope change the sound.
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
| Solo the band under the pointer | S | S |
| Settings | Cmd+comma | Ctrl+comma |
| List of shortcuts | F1 | F1 |
| Menu of an element | Right-click or Control-click | Right-click or Shift+F10 |

| Control | Gesture |
| --- | --- |
| Reset | Double-click the slider |
| Fine steps | Hold Shift while you drag, scroll, or press an arrow key |
| Type a value | Click the number, type, and press Return |
| Move a crossover | Drag its line in the spectrogram |
| Move a band | Drag sideways inside it |
| Change Mid of a band | Cmd (Ctrl on Windows) and drag up or down, or scroll |
| Change Side of a band | Option (Alt on Windows) and drag up or down, or scroll |

## Presets and projects

A preset holds the crossovers, Phase, Slope, every band and full band control, the output gain, and Mono.
Solo, Delta, Bypass, Link, and the display settings are not part of it.
The host saves both sounds, A and B, with the project, so a project never needs the preset files.

| System | Folder of the presets |
| --- | --- |
| macOS | `~/Library/Application Support/esgrove/ImageControl/Presets` |
| Windows | `%APPDATA%\esgrove\ImageControl\Presets` |

## Troubleshooting

| Problem | What to check |
| --- | --- |
| Everything I play is late | Linear phase is on. Choose **Phase: Minimum** in Settings while you record |
| Tracks are out of time | Turn delay compensation on in the host |
| I hear nothing | Turn **Delta** off, and check that no silent band is soloed |
| Width and Pan do nothing | The track is mono, or identical in both channels, so it has no Side |
| Recover does nothing | It needs **Width** below 1 and **Side** above Off |
| A hit has a soft echo before it | That is the pre-ringing of Linear. Try Minimum, or smaller differences between the bands |
| The spectrogram is empty | It needs Direct3D 11 on Windows or Metal on macOS. The sound does not depend on it |
| Bass appears later than treble in the picture | The analysis needs longer windows for low frequencies. The sound is not late |

<!-- include: stereo.md -->

## How it works

![The signal flow. Every change glides over 20 ms, so no control clicks.](diagrams/image-control-flow.svg)

### Levels, Width, and Recover

In each band, with the levels $g_M$ and $g_S$, the Width $w$, and Recover $r$ from 0 to 2:

$$M' = g_M M + r \, \max(0, 1 - w) \, g_S \, Q(S)$$

$$S' = w \, g_S \, S$$

A level of $g$ decibels multiplies the signal by $10^{g/20}$.
$Q(S)$ is the Side with every frequency turned by 90°.
Without that turn, adding the Side to the Mid would only bring back the left channel, because $M + S = L$.

![The Side that Width leaves, and the part of the removed Side that Recover adds to Mid.](diagrams/recover.svg)

### Pan

Pan moves signal from one channel to the other instead of only turning one down.
For a Pan of $p$ to the right, from 0 to 1:

$$L' = (1 - p) \, L, \qquad R' = R + p \, L$$

### Linear-phase crossovers

Each crossover at $f_c$ starts from a low-pass filter whose gain falls within one octave:

$$
H(f) = \begin{cases}
1 & \log_2 \frac{f}{f_c} \le -\frac{1}{2} \\
\frac{1}{2} \left( 1 - \sin \left( \pi \log_2 \frac{f}{f_c} \right) \right) & \left| \log_2 \frac{f}{f_c} \right| < \frac{1}{2} \\
0 & \log_2 \frac{f}{f_c} \ge \frac{1}{2}
\end{cases}
$$

The filter is symmetric in time, so it delays every frequency by the same $H$ samples, half of its length.
The bands are differences of the three low-pass outputs $F_0$, $F_1$, $F_2$ and the delayed input $x_H$:

$$B_0 = F_0, \quad B_1 = F_1 - F_0, \quad B_2 = F_2 - F_1, \quad B_3 = x_H - F_2$$

Their sum is always the delayed input, whatever the crossovers are.

![The gain of the four bands. The slopes of neighbouring bands always add to one.](diagrams/linear-bands.svg)

The latency is $H$ and one processing block of 256 samples:

$$T = \frac{H + 256}{f_s} = \frac{4096 + 256}{48\,000 \, \mathrm{Hz}} = 90.7 \, \mathrm{ms}$$

$H$ doubles with the sample rate, so the latency stays near 90 ms at higher rates.
Below about 60 Hz the crossovers are wider than an octave, because the filter cannot resolve narrower ones.

### Minimum-phase crossovers

These are Linkwitz-Riley filters, which are a Butterworth low-pass filter applied twice.
With $s = jf/f_c$, the 24 dB/oct low-pass and high-pass filters are:

$$
H_{\mathrm{low}} = \left( \frac{1}{s^2 + \sqrt{2} \, s + 1} \right)^2, \qquad
H_{\mathrm{high}} = \left( \frac{s^2}{s^2 + \sqrt{2} \, s + 1} \right)^2
$$

At the crossover both are at −6 dB and in phase, so they add to exactly one in level.
The sum turns the phase by 180° at the crossover, and by 360° far above it.
With 48 dB/oct both numbers double.

### Correlation and width

The meters average the products of the channels with a time constant of 150 ms, after removing any DC offset.
With the averages $\sigma_L^2$, $\sigma_R^2$, and $c$ of $L^2$, $R^2$, and $LR$:

$$
\rho = \frac{c}{\sigma_L \, \sigma_R}, \qquad
\mathrm{width} = \sqrt{\frac{\sigma_L^2 + \sigma_R^2 - 2c}{\sigma_L^2 + \sigma_R^2 + 2c}}
$$

### Spectrogram

Six analyses run side by side, with long windows for the bass and short ones for the treble.
At 48 kHz the windows last from 683 ms at the lowest frequencies to 21 ms at the highest.
A long window tells close bass notes apart, but reacts later:

$$T_{\mathrm{window}} = \frac{N}{f_s}, \qquad T_{\mathrm{delay}} \approx \frac{N}{2 f_s}$$

The drawn distance from the centre depends on the level difference $d$ between the channels:

$$\mathrm{position} = \tanh \left( \left( \frac{d}{a} \right)^b \right)$$

$a$ and $b$ follow from the **Midpoint** and **Edge** settings, which give 50% and 99% of the way.
The phase colours show the coherence of the two channels at each frequency, with the spectra $X_L$ and $X_R$:

$$C = \frac{\mathrm{Re} \left( X_L \, X_R^* \right)}{|X_L| \, |X_R|}$$

Brightness covers 36 dB below the loudest recent sound, after a tilt of 3 dB per octave,
because music has less energy in the highs.
Sound below −90 dBFS is not drawn.
