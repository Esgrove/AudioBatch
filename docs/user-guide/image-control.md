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
3. Solo **Low** and move the first crossover until you hear the bass you want to narrow.
   Clear Solo, centre its **Pan** and pull its **Width** down to 0.00.
4. Raise **Width** of the **High** band to about 1.20 to open the highs.
5. Press **Mono** and check that nothing important disappears. Press it again to turn it off.
6. Compare with **Bypass** and adjust **Output Gain** until both versions sound equally loud.
   Check left and right peaks in the host before rendering.

At its default settings ImageControl changes nothing.
With the default Linear phase the output is then the input bit for bit, only later by the latency.

> The default Linear phase adds a latency of about 90 ms.
> Choose **Phase: Minimum** in Settings for recording and live use.
> [Filter phase](#filter-phase) tells which to use when.

![Signal flow for stereo input.](diagrams/image-control-flow.svg)

## Controls

### Band controls

Each of the four bands, **Low**, **Low Mid**, **High Mid**, and **High**, has the same controls.
On stereo input, use the three icon toggles to correct just that band.
Look for opposing arrows for **Swap L/R** and a slashed circle marked **L**
or **R** for **Invert Left** or **Invert Right**.
Compact strips keep these switches above the Mid, Side, Width and Pan values.
Expand the strip for Recover and Link. In ImageControl RS, expand it for the band's Solo button too.
After the split, **Swap** exchanges left and right,
then **Invert L** and **Invert R** reverse the polarity of the resulting channels.
For example, **Swap** followed by **Invert L** flips the original right channel.
These switches act before Mid and Side gains, Width and Recover.
On mono input the switches are unavailable, but you can still adjust Mid and solo bands.

| Control     | Range                   | What it does                                                                                  |
| ----------- | ----------------------- | --------------------------------------------------------------------------------------------- |
| **Mid**     | Off, −60 to +12 dB      | The level of the half-sum of the channels                                                     |
| **Side**    | Off, −60 to +12 dB      | The level of what differs between the channels. Off removes Side before Recover and Pan       |
| **Width**   | 0.00 to 2.00            | Scales the channel difference before Pan. 0 removes it, 1 keeps it and 2 raises it by 6.02 dB |
| **Recover** | 0 to 200%               | Feeds a phase-shifted share of the Side removed by narrowing into Mid                         |
| **Pan**     | 100% left to 100% right | Moves the band toward one channel, after its width                                            |
| **Solo**    | On or off               | Plays this band only. Solo several bands to hear them together                                |
| **Link**    | On or off               | An edit of Mid moves Side by the same amount, so the whole band gets louder or quieter        |

Use **Side** for a level change in dB. Use **Width** to narrow a band if you want to keep some ambience in mono.
Start with **Recover** at zero and raise it while comparing in mono.
It adds no signal at Width 1 or above, with Side off, or without Side content.
In Minimum mode a nonzero Recover setting can still change phase across the mix.
See [Width and Recover](#width-and-recover) for listening examples and the signal math.

### Crossovers

Three crossovers divide the bands, at 100 Hz, 500 Hz, and 5 kHz by default.
In the host, look for **Low Crossover**, **Mid Crossover**, and **High Crossover**
or, in ImageControl RS, **Crossover 1**, **Crossover 2**, and **Crossover 3**.
Drag a line in the spectrogram to move a crossover, and double-click it to reset it.
Neighbouring crossovers stay at least a third of an octave apart.

### Full band controls

The panel at the right edge works on the joined bands.
Open it with its chevron, or with **Show full band controls** in Settings.
Hiding the panel does not reset the sound. If all four pans seem ineffective, check full band Side and Width first.

| Control   | Range              | What it does                                                             |
| --------- | ------------------ | ------------------------------------------------------------------------ |
| **Mid**   | Off, −60 to +12 dB | The level of Mid of the whole output                                     |
| **Side**  | Off, −60 to +12 dB | The level of Side of the whole output                                    |
| **Width** | 0.00 to 2.00       | Multiplies Side of the whole output, including what the band pans create |

Hosts list them as **Full Band: Mid**, **Full Band: Side**, and **Full Band: Width**.

### Header

| Control               | What it does                                                                           |
| --------------------- | -------------------------------------------------------------------------------------- |
| **Undo** and **Redo** | Step through your own edits. Host automation and display settings are not part of them |
| **A** and **B**       | Two complete sounds to compare. The arrow button copies one to the other               |
| **Presets**           | Load, save, rename, delete, import, and export sounds                                  |
| **Pre** and **Post**  | Choose whether the spectrogram shows the input or the output                           |
| **Output Gain**       | The level of the output, from −24 to +12 dB                                            |
| **Mono**              | Folds the output to mono. It is part of the sound and of renders, so turn it off again |
| **Delta**             | Plays the change against an aligned reference for the audible bands                    |
| **Bypass**            | Restores the input at the current latency. Mono still folds it down                    |

## Displays

### Spatial spectrogram

- **Sideways** is the frequency, from 16 Hz at the left to 20 kHz at the right. Analysis starts at 20 Hz.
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

![Phase coherence colours. Red warns of cancellation, especially at equal channel levels. Check in mono.](diagrams/phase-colours.svg)

### Position profile

**Show position profile** in Settings draws a curve over the left end of the spectrogram, between 16 and 24 Hz.
It shows how much sound lies at each stereo position, at the same heights as the spectrogram.
The loudest position reaches the furthest, and the lines mark every 12 or 24 dB below it.
**Profile range** sets how far down the curve reaches.

### Correlation meters

Each band has a meter from −1 to +1 after its Pan and Solo.
The full band meter reads the sum after the full band controls, before Output Gain, Delta and Mono.
Pressing Mono therefore need not move these readings to +1.

- The **line** is the correlation right now.
- The **yellow highlight** is its trend, and the number follows it unless **Smooth correlation numbers** is off.
- The **trail** is the range that it covered recently.

A missing reading can mean too little signal in either channel, not zero correlation.
[Correlation](#correlation) explains the numbers.

### History

**Show correlation and width history** adds a graph below the meters.
Yellow is the correlation, from −1 at the bottom to +1 at the top.
Blue shows measured width, not the knob setting. The scale runs from zero to a Side RMS level twice that of Mid.
Wider signals also reach the top.
The newest reading is at the right edge.

### Peak meters

The full band panel shows the peaks of Mid in blue and of Side in green, after everything else, including Mono.
These are sample peaks, not left/right or true peaks. The bars fall at 24 dB per second.
The thin marker holds the recent peak for one second, and then falls at 12 dB per second.
The number keeps the highest peak until you click it, and stands out above 0 dBFS.

## Recipes

### Make the bass mono

1. Move the lowest crossover to between 100 and 150 Hz.
2. Set **Width** of **Low** to 0.00 and centre its Pan. The next band still overlaps near the crossover.
3. If the bass loses body, raise **Recover** of **Low** to between 50 and 100%.

### Widen the highs safely

1. Set **Width** of **High** to between 1.10 and 1.40.
2. Watch the correlation of the band. Lower Width if it stays below 0.
3. Press **Mono**, and check that cymbals and vocals keep their level.

### Fix a sound that disappears in mono

1. Choose **Colour: Phase coherence**, and look for red parts.
2. Solo the suspect band and switch **Mono** on and off. If it nearly vanishes, try **Invert R** in that band.
3. Clear Solo. Compare the kick, bass and centre image in stereo and mono, including notes near the crossover.
   Keep the inversion only if it helps in context. A time offset is not a polarity reversal.
4. For diffuse ambience rather than a wiring error, undo the inversion and try Width 0.70 and Recover 50%.
   Narrowing alone does not restore missing Mid.

If the same polarity error affects the whole recording, correct it at the source or with MS Control's input switches.
Use **Swap** instead if only the placement is reversed, for example when the high percussion is on the wrong side.

### Move a sound without moving the rest

1. **Solo** the band that holds the sound, and narrow it with the crossovers around it.
2. Turn **Solo** off, and use **Pan** of that band.

A band that is panned all the way can peak up to 6 dB higher in its channel, so check the host's channel meters.

### Hear what you changed

Start with **Output Gain** at 0 dB and **Mono** off. Turn **Delta** on, then solo the band you edited.
Delta subtracts the corresponding dry bands, not the entire mix. A level change also appears in Delta.
Turn Delta and Solo off before judging the balance.

## Settings

For a placement check, choose **Colour: Frequency** and enable the position profile.
For a mono check, switch to **Phase coherence**, show band correlation and compare **Pre** with **Post**.
Shorten Persistence to separate attacks, or lengthen it to follow a reverb tail.

### Processing settings

Use **Linear** for a delay-compensated mix. Choose **Minimum** to play live.
Try the steeper slope if too much of a neighbouring sound moves with your edit.
Phase and Slope are preset settings, not automation controls.

| Setting   | Choices              | What it does                                                  |
| --------- | -------------------- | ------------------------------------------------------------- |
| **Phase** | Linear, Minimum      | The kind of the crossovers. See [Filter phase](#filter-phase) |
| **Slope** | 24 dB/oct, 48 dB/oct | How steep the minimum-phase crossovers are                    |

### Appearance settings

| Setting             | Choices                    | What it does                                                            |
| ------------------- | -------------------------- | ----------------------------------------------------------------------- |
| **Colour**          | Frequency, Phase coherence | What the colours of the spectrogram tell                                |
| **Frequency scale** | Logarithmic, Mel           | Logarithmic gives each octave the same room. Mel gives less to the bass |
| **Rendering**       | Particles, Solid layers    | How the spectrogram is drawn                                            |
| **Contrast**        | 0 to 100%                  | How much loud sound stands out against quiet sound                      |

### Stereo position settings

| Setting            | Choices     | What it does                                                                  |
| ------------------ | ----------- | ----------------------------------------------------------------------------- |
| **Midpoint (50%)** | 3 to 24 dB  | The level difference that is drawn half way to the edge                       |
| **Edge (99%)**     | 12 to 60 dB | The difference drawn 99% of the way to the edge, at least 3 dB above Midpoint |

### Correlation settings

| Setting                                | Choices                  | What it does                                       |
| -------------------------------------- | ------------------------ | -------------------------------------------------- |
| **Show band correlation**              | On or off                | The correlation meter of each band                 |
| **Smooth correlation numbers**         | On or off                | Numbers that follow the trend, or the live reading |
| **Show correlation and width history** | On or off                | The history graphs of the bands                    |
| **History span**                       | 5, 10, 30 or 60 s        | How much time the history graphs show              |
| **History shows**                      | Both, Correlation, Width | What the history graphs show                       |
| **Show full band controls**            | On or off                | The panel at the right edge                        |
| **Show full band history**             | On or off                | The history graph in that panel                    |

### Display behavior settings

| Setting                       | Choices     | What it does                                                    |
| ----------------------------- | ----------- | --------------------------------------------------------------- |
| **Persistence**               | 0.05 to 3 s | How long the picture, the trends, and the profile take to fade  |
| **Maximize spectrogram**      | On or off   | A larger plot with its labels inside                            |
| **Show position profile**     | On or off   | The curve of the energy at each position                        |
| **Profile range**             | 24 to 60 dB | How far down the profile reaches                                |
| **Hide spectrogram**          | On or off   | Leaves only the controls                                        |
| **Stop spectrogram analysis** | On or off   | Saves processor and graphics work. The sound is still processed |
| **Show frame rate**           | On or off   | The refresh rate of the spectrogram                             |

### Interface settings

| Setting          | Choices                     | What it does                                            |
| ---------------- | --------------------------- | ------------------------------------------------------- |
| **Theme**        | Dark, Light                 | The colours of every ImageControl and MS Control editor |
| **Editor scale** | 100 to 200%                 | The size of every control and of the window             |
| **Meter range**  | −60 to −24, −24 to +12 dBFS | The bottom and the top of the peak meters               |

Only Phase and Slope change the sound.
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
| Solo the band under the pointer | S                            | S                        |
| Settings                        | Cmd+comma                    | Ctrl+comma               |
| List of shortcuts               | F1                           | F1                       |
| Menu of an element              | Right-click or Control-click | Right-click or Shift+F10 |

| Control               | Gesture                                                  |
| --------------------- | -------------------------------------------------------- |
| Reset                 | Double-click the slider                                  |
| Fine steps            | Hold Shift while you drag, scroll, or press an arrow key |
| Type a value          | Click the number, type, and press Return                 |
| Move a crossover      | Drag its line in the spectrogram                         |
| Move a band           | Drag sideways inside it                                  |
| Change Mid of a band  | Cmd (Ctrl on Windows) and drag up or down, or scroll     |
| Change Side of a band | Option (Alt on Windows) and drag up or down, or scroll   |

## Presets and projects

A preset holds the crossovers, Phase, Slope, the band gains, Width, Recover, Pan,
**Swap**, **Invert L**, **Invert R**, the full band controls, Output Gain and Mono.
Solo, Delta, Bypass, Link, and the display settings are not part of it.
The host saves both sounds, A and B, with the project, so a project never needs the preset files.
Older projects and presets without the band channel switches load with all three off in every band.
ImageControl uses XML presets in the folders below.
ImageControl RS uses separate JSON presets. Replace `ImageControl` in each path with `ImageControl RS`.
The files are not interchangeable.

| System  | Folder of the presets                                        |
| ------- | ------------------------------------------------------------ |
| macOS   | `~/Library/Application Support/esgrove/ImageControl/Presets` |
| Windows | `%APPDATA%\esgrove\ImageControl\Presets`                     |

## Troubleshooting

| Problem                                       | What to check                                                                                               |
| --------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| Everything I play is late                     | Linear phase is on. Choose **Phase: Minimum** in Settings while you record                                  |
| Tracks are out of time                        | Turn delay compensation on in the host                                                                      |
| I hear nothing                                | Turn **Delta** off, and check that no silent band is soloed                                                 |
| Width does nothing                            | Identical channels have no Side. Pan can still move them on a stereo bus                                    |
| Recover does nothing                          | Check for Side content, a band Width below 1 and Side above Off. Full band narrowing does not drive Recover |
| A hit has a soft echo before it               | That is the pre-ringing of Linear. Try Minimum, or smaller differences between the bands                    |
| The spectrogram is empty                      | It needs Direct3D 11 on Windows or Metal on macOS. The sound does not depend on it                          |
| Bass appears later than treble in the picture | The analysis needs longer windows for low frequencies. The sound is not late                                |

<!-- include: stereo.md -->

<!-- include: width-recovery.md -->

## How ImageControl combines the bands

### Band gains and full band Width

For one band, let $m$ and $s$ be its Mid and Side settings in dB,
$w$ its Width multiplier and $r$ its Recover setting in percent.
The linear Mid and Side gains $G_M,G_S$ and recovery factor $a$ for [Width and Recover](#width-and-recover) are

$$G_M=10^{m/20}, \qquad G_S=10^{s/20}, \qquad a=r/100$$

Off means zero gain. Only this band's $w$ determines the fraction of Side removed for recovery.
Pan acts next. The full band stage acts once on the sum of the audible, panned bands.
Let $M_t,S_t$ be the Mid and Side of that sum, $g_M,g_S$ the linear full band gains converted as above,
and $W$ the full band Width. The signals $M_o,S_o$ before Output Gain are

$$M_o=g_M M_t, \qquad S_o=g_S W S_t$$

With centred pans, a band Width of 0.80 followed by full band Width 1.25 restores the original Side level at unity gains.
Any recovered signal stays in Mid. Reversing those Width settings gives the same Side level but no recovery.

### Band Pan

Let $L,R$ be the band's left and right samples after Width and Recover, and $L',R'$ the panned samples.
For a rightward pan amount $p$ from 0 (centre) to 1 (hard right),

$$L'=(1-p)L, \qquad R'=R+pL$$

For leftward Pan exchange left and right throughout and use the positive distance from centre.
The sum stays constant. At hard right two identical inputs double in the right channel, while opposite inputs cancel.

### Correlation and measured width

The meters use exponential averages with a 150 ms time constant.
For the left and right samples, let $v_L,v_R$ be the variances (mean square minus squared mean)
and $c$ the covariance (mean product minus product of means).
Correlation $\rho$ and the measured Side-to-Mid RMS ratio $q$ are

$$\rho=\frac{c}{\sqrt{v_L v_R}}, \qquad q=\sqrt{\frac{v_L+v_R-2c}{v_L+v_R+2c}}$$

Correlation needs both channel powers above −100 dBFS RMS. A single active channel has width 1 but no correlation.
If Mid falls to that threshold or below, width is infinite with sufficient Side and unavailable otherwise.

### Spectrogram analysis

Six time scales use Hann windows, from about 683 ms for bass to 21 ms for treble at 48 kHz.
For a window of $N$ audio samples at sample rate $f_s$ in Hz,
its duration $T$ and the age $t$ of its centre at completion, in seconds, are

$$T=N/f_s, \qquad t\approx N/(2f_s)$$

The approximation sign means the centre is about half a window old, ignoring sample rounding.
These are analysis times, not plugin latency. The display can refine a tone's frequency between bins.
Each bin keeps its own power for brightness, but position and phase colour use a 1/32-octave neighbourhood.
Let $P_L,P_R$ be the summed left and right spectral powers there
and $K$ the sum of the real parts of each left spectrum value times the conjugate of its right counterpart.
For two nonzero powers, the absolute level difference $d$ in dB and signed coherence $C$ are

$$d=10\left|\log_{10}(P_L/P_R)\right|, \qquad C=\frac{K}{\sqrt{P_L P_R}}$$

The vertical bars take the absolute value. The factor 10 converts the base-ten logarithm of a power ratio to dB.
The louder channel determines the direction.
The fractional distance $h$ from centre to edge uses a scale $a$ in dB and a dimensionless exponent $b$:

$$h=\tanh\left((d/a)^b\right)$$

The hyperbolic tangent $\tanh$ compresses positive values towards 1, so even large differences fit the display.
Midpoint and Edge determine $a$ and $b$ by requiring distances of 0.50 and 0.99 respectively.
A single active channel goes to its edge.
Its phase colour uses +1 as a fallback, not a measured correlation.

Particle brightness uses a 3 dB/octave tilt around 1 kHz and a 36 dB range below an adaptive reference.
A dim haze extends up to another 24 dB.
Bins below −90 dB relative to a full-scale sine in one channel are discarded before the tilt.

## Filter phase

<!-- include: crossover-phase.md -->
