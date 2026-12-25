# MS Control User Guide

Use MS Control to place a track in the mix, adjust its width or bring out a sound in the centre.
**Mid** is the average of the left and right channels, what you hear when you fold the track down to mono.
**Side** carries the difference between them.
You can adjust both across the whole track or work on up to four frequency bands separately.
For example, you can centre the low notes of a piano without narrowing the sound of the room above them.

MS Control adds no delay by default, so you can play or record through it.
At the default settings, the output matches the input bit for bit.
This guide covers MS Control and MS Control RS. Both versions have the same controls and sound.

## Quick start

1. Insert MS Control on a track and loop a few bars where you can hear it against the rest of the mix.
2. Turn **Width** down from 1.00 to bring the edges in, or up to spread them out.
   Listen for the point where the track starts to crowd another instrument.
3. Use **Pan** to place the track between the speakers.
4. Press **Mono**. Can you still pick out the tune and the start of each note? Press **Mono** again to return to stereo.
5. Switch **Bypass** on and off. Adjust **Output Gain** until both versions sound equally loud.
   Check the left and right peaks in your recording software (the host).
6. If you like the spread but the bass wanders,
   return the main **Width** to 1.00 and [narrow just the bass](#narrow-the-bass-of-a-track).

![Signal flow for stereo input.](diagrams/ms-control-flow.svg)

## Controls

### Global input controls

These switches affect the whole track before MS Control splits it into bands.
**Swap L/R** comes first, so **Invert Left** and **Invert Right** refer to the channels after the swap.

| Control          | What it does                                                                              |
| ---------------- | ----------------------------------------------------------------------------------------- |
| **Swap L/R**     | Exchanges left and right. Use it if the recording has the instruments on the wrong sides. |
| **Invert Left**  | Reverses the polarity of the left channel, turning peaks into dips and vice versa.        |
| **Invert Right** | Reverses the polarity of the right channel.                                               |

Use a single inversion to correct a known wiring error.
Inverting both channels leaves the stereo balance intact but reverses the whole waveform.
If several microphones picked up the same instrument, play them together while you compare.
A snare, for example, may sound fuller or thinner even though you hear little change on the track alone.

### Levels and image

| Control         | What to listen for                                                                                                               |                   Range |
| --------------- | -------------------------------------------------------------------------------------------------------------------------------- | ----------------------: |
| **Mid**         | Turn up what you'd hear in mono. Listen for the voice, kick or bass coming forward.                                              |      Off, −60 to +12 dB |
| **Side**        | Raise the channel difference to hear more of a stereo room or a pair of panned guitars. Off removes Side before Recover and Pan. |      Off, −60 to +12 dB |
| **Width**       | Scale the difference before Pan. 0.00 removes it, 1.00 keeps it and 2.00 doubles it (+6.02 dB).                                  |            0.00 to 2.00 |
| **Recover**     | Bring some of the room sound back into the centre after narrowing the track.                                                     |              0% to 200% |
| **Pan**         | Move the whole track towards one speaker.                                                                                        | 100% left to 100% right |
| **Output Gain** | Match the processed level to the original for a fair comparison.                                                                 |           −24 to +12 dB |

Try **Recover** if a chord sounds dry when you narrow it.
Listen to the reverb after the chord stops and turn Recover up until you hear enough of the tail.
One setting serves all bands. It adds sound only where the combined Width is below 1.00 and some Side gets through.
Turning Side off leaves nothing to recover, even at Width 0.00.
See [Width and Recover](#width-and-recover) for listening examples and the maths.

### Bands

Choose 2, 3 or 4 **Bands**. A crossover sets the frequency where one band gives way to the next.
Band 1 always covers the lowest notes. Each extra band adds another crossover.

| Crossover          | Band counts | Default frequency |
| ------------------ | ----------: | ----------------: |
| **Low Crossover**  |   2, 3 or 4 |            120 Hz |
| **Mid Crossover**  |      3 or 4 |            500 Hz |
| **High Crossover** |           4 |             5 kHz |

Neighbouring crossovers stay at least a third of an octave apart.
Use **Solo** to hear one or more bands alone as you move a crossover.
Then clear Solo to hear how the notes on either side of the split fit together.

Each band has its own **Mid**, **Side** and **Width** adjustments, called trims.
The host lists them as **Band 1: Mid** and so on.
Mid and Side trims add to the main settings in dB, while Width settings multiply.
For example, a main Width of 1.20 and a band Width of 0.75 give 0.90, so Recover can work in that band.
To narrow the whole track except for one band, set the main Width to 0.80 and that band's Width to 1.25.
Together they give 1.00, so that band keeps its original width and Recover adds nothing to it.
**Pan** moves the bands together after they rejoin.

On stereo input, each band also has three switches.

![From left to right: Swap L/R, Invert Left and Invert Right.](diagrams/channel-switches.png)

After the split, **Swap L/R** exchanges that band's channels.
**Invert Left** and **Invert Right** then reverse the polarity of the resulting channels
before Mid, Side, Width and Recover.
These switches are unavailable on mono input.

Reducing the band count hides the unused bands but keeps their trims and switches.
They take effect again when you bring those bands back.
Make the window taller to give each band slider its own line.

### Listening

| Control    | What you hear                                                                                                                                      |
| ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Listen** | **Stereo** plays the output. **Mid** or **Side** plays just that part through both speakers.                                                       |
| **Mono**   | Combines what you're hearing into mono, even with Bypass on.                                                                                       |
| **Delta**  | Plays the difference between the processed sound and a time-aligned, unprocessed copy of the audible bands. The subtraction happens before Listen. |
| **Bypass** | Passes the input through, skipping Delta and Listen but keeping Mono.                                                                              |

To hear just what a bass edit changes, solo band 1, leave **Output Gain** at 0 dB and switch on **Delta**.
Start with **Listen: Stereo**, then choose **Side** to hear the Side part of the difference through both speakers.
If you hear the bass player's pick as well as the low notes, try lowering the crossover.

**Before exporting**, return Listen to Stereo and turn off Solo, Delta, Mono and Bypass.
These controls affect the audio you export, but presets don't store them.

### Editing

Use **Undo** and **Redo** to step through your edits.
To compare two versions, copy **A** to **B** with the arrow button,
edit B, then switch between them as the same passage plays.
Each holds a complete sound. The arrow copies one sound over the other.
Use the preset menu to load, save, rename, delete, import or export sounds.

## Filter phase

<!-- include: crossover-phase.md -->

### When MS Control uses the crossovers

MS Control starts in **Minimum** mode. Leave it there to record or play live without added delay.
When all bands are audible, their trims are neutral and their switches are off, MS Control can skip the split.
The main controls still work. **Slope** affects only active Minimum crossovers.

In Minimum mode, setting **Recover** above 0% can shift the phase of the whole track even when it adds no sound.
If you're blending the track with an unprocessed copy, listen to both together.
If a kick loses its weight or a voice sounds hollow, try **Linear** with the host's delay compensation on.
Linear adds about 91 ms at 48 kHz even with neutral bands.

## Meters

The meters follow the final output, so they reflect **Listen**, **Bypass** and **Mono**.

| Meter                | How to read it                                                                                                                                                |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Mid** and **Side** | The bars show sample peaks and fall at 24 dB/s. Click a number to reset the highest peak held there. These aren't left and right channel peaks or true peaks. |
| **Correlation**      | The line shows how closely the channels move together, from −1 to +1. Yellow shows the trend and the trail shows the recent range.                            |
| **Width**            | Compares the typical levels of Side and Mid using their root mean square (RMS) ratio. At 0 there's no Side. Above 1, Side is stronger than Mid.               |

![Mid and Side have both peaked at −3.5 dBFS. The white lines mark 0 dBFS.](diagrams/ms-peak-meters.png)

The Width meter measures the sound, not the slider position.
One channel playing alone gives a width of 1 and no correlation reading.
If correlation stays below 0, press **Mono** and listen for notes that fade or disappear.
See [Correlation](#correlation) for more on the scale.

![With both channels playing, a width of 1.00 means Mid and Side are equally strong. Here the correlation reads +0.00.](diagrams/ms-meters.png)

A mono output has no stereo readings.
With **Listen: Side** on a stereo output, both speakers play the same sound, so the meters show Mid.
The scope deliberately draws Side sideways to help you recognise it.

## Stereo scope

Open the scope with the handle at the right edge or turn on **Show stereo scope** in Settings.
It shows the final output. Choose **Single** for one display or **Grid** for four.
To change displays, click the arrows or the display name, or press the Left and Right arrow keys.

![Mid points up and Side points sideways in the first three displays.](diagrams/stereo-image.svg)

| Display                | What it plots                                          | What to look for                                                                                                                                          |
| ---------------------- | ------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Lissajous**          | One point per left and right sample pair               | A vertical line means identical channels. A diagonal can mean one channel alone. A horizontal line means equal and opposite channels that cancel in mono. |
| **Polar sample**       | The same points folded into the upper half of a circle | Watch how far the trace spreads sideways as a narrow note opens into a wide echo.                                                                         |
| **Polar level**        | A direction and level for each frequency               | Louder sounds reach further out. A vertical beam suggests mono. A tilted beam can be a single panned source.                                              |
| **Mid/Side history**   | Recent Mid and Side peaks                              | Compare the first hit with the sound that trails away. Mid and Side can peak at different times.                                                          |
| **Position histogram** | Level by position from left to right                   | A centre peak means similar channel levels. The channels can still be out of phase.                                                                       |

With **Listen: Side**, expect a sideways trace in the sample views even though you hear Side equally in both speakers.

### Colours

Choose **Level** to see whether the widest points are loud hits or quiet echoes.
Lissajous and Polar sample use the louder channel of each sample pair.
Polar level uses the power at each frequency instead. The scale is in decibels relative to digital full scale (dBFS).

![Level colours.](diagrams/level-colours.svg)

Choose **Frequency** to see whether low and high frequencies spread equally far.
The sample plots separate lows, mids and highs at 250 Hz and 4 kHz, regardless of your audio crossover settings.
Polar level colours each frequency individually.

![Frequency colours.](diagrams/frequency-colours.svg)

Choose **Phase** to spot sounds that might cancel in mono.
The sample plots use short-term correlation (10 ms), so a brief flash can come and go faster than the meter responds.
Polar level compares how closely the channels agree in phase around each frequency (local spectral coherence).
If you see red on every snare hit, listen in mono for a change in the snap or body of the snare.

![Phase colours. Red warns of possible cancellation. Check in mono.](diagrams/phase-colours.svg)

### Placement

Choose **Placement** in Settings or the scope menu.
**Auto** puts the scope where there's most room and can move it as you resize the window.
Choose **Right**, **Left**, **Below** or **Above** to keep it on one side of the controls.
If the window is too small for both, the scope covers the controls.

## Recipes

### Narrow the bass of a track

1. Leave **Bands** at 2 and start with **Low Crossover** between 100 and 150 Hz.
2. Solo band 1.
   Move the crossover until you hear the low notes you want to centre without too much of the instrument above them.
3. Clear Solo and set band 1 **Width** to 0.00. Leave the main Width at 1.00 and Pan centred.
4. If the low notes lose body, try **Recover** at 50%.
   Play a run that crosses the split and listen for any note that suddenly gets louder or thinner.

### Make a track wider without losing it in mono

1. Try **Width** between 1.10 and 1.40. Listen for more space around the lead without losing its place in the centre.
2. If correlation stays below 0, ease Width back towards 1.00.
3. Switch **Mono** on and off. Can you still follow the lead and hear the start of each note?
   Widening alone doesn't raise the Mid level, but it can raise stereo peaks. Check both channels in the host.

### Bring a vocal forward

For a centred vocal, raise **Mid** by 1 to 2 dB or lower **Side** by the same amount.
Match the loudness with **Output Gain** and compare with Bypass.
Listen for clearer words in a busy chorus, then check whether the kick and bass now sound too loud.
Other centred sounds move with the vocal.

### Fix a track that disappears in mono

1. Switch between stereo and mono. If the sound nearly vanishes, look for a nearly horizontal Lissajous trace.
   The channels may have opposite polarity.
2. If the whole track disappears, try **Invert Right** on the input.
   If only the bass disappears, try **Invert Right** in band 1 instead.
3. Clear Solo and play the track with the rest of the mix. Listen especially to notes near the crossover.
   Undo the inversion if the centre thins out elsewhere.

If one channel arrives late, align the recordings instead. A polarity switch won't fix a timing difference.
If left and right are simply reversed, use **Swap L/R**.
With all polarity switches off, a second **Swap L/R** in one band restores
that band's original left and right positions.

### Place a mono track

Choose a mono input and stereo output. MS Control copies the input to both channels so you can place it with **Pan**.
With normal polarity there's no Side to widen. Inverting just one copy makes the two cancel in mono.
**Recover** is disabled on mono input.
On mono output, Pan has no effect and **Invert Left** reverses the single channel.

Try both **Pan law** settings as you move the track from the centre to one side.
**Transfer** moves the sound you turn down on one side to the other, so the receiving channel can get about 6 dB louder.
**Balance** leaves that channel alone. Watch the channel peaks and compare the level in mono too.

![Left and right output levels as you pan a mono track with Transfer and Balance.](diagrams/pan-laws.svg)

### Hear what is in the Side

Choose **Side** under **Listen**. Listen for reverb and echoes in the gaps between vocal lines.
If you hear a strong lead or kick that you expected in the centre, check for deliberate doubling or panning first.
Then return to **Stereo** and try **Mono** to hear whether anything important drops out.

## Settings

Click the gear or press **Cmd+comma** on macOS or **Ctrl+comma** on Windows.
Only Pan law, Phase and Slope in this menu change the sound.

### Processing settings

| Setting     | Choices           | When to change it                                                                                   |
| ----------- | ----------------- | --------------------------------------------------------------------------------------------------- |
| **Pan law** | Transfer, Balance | Use Transfer to move the attenuated sound across, or Balance to turn down only the far channel.     |
| **Phase**   | Minimum, Linear   | Choose between playing live and keeping a parallel copy aligned. See [Filter phase](#filter-phase). |
| **Slope**   | 24 or 48 dB/oct   | Choose how quickly the level falls per octave. Try 48 dB/oct for less overlap between bands.        |

To compare the pan laws, pan hard right with a sound that plays only on the left.
With **Transfer** you'll hear it on the right. With **Balance** it disappears.

You can't automate Pan law, band count, Phase or Slope in the host.

### Stereo scope settings

For a quiet track, raise scope **Gain** rather than Output Gain.
You'll see a larger trace without changing the mix or meters.
Use a short **Persistence** to follow individual drum hits or a longer one to see where the reverb lingers.

| Setting               | Choices                           | What it changes                                                    |
| --------------------- | --------------------------------- | ------------------------------------------------------------------ |
| **Show stereo scope** | On, Off                           | Opens or hides the scope.                                          |
| **Layout**            | Single, Grid                      | Shows one display or four.                                         |
| **Placement**         | Auto, Right, Left, Below, Above   | Positions the scope around the controls.                           |
| **Display**           | Five [scope views](#stereo-scope) | Chooses what to plot.                                              |
| **Rendering**         | Particles, Solid                  | Changes how the scope draws the sound.                             |
| **Colours**           | Level, Frequency, Phase           | Chooses what the colours represent.                                |
| **Trace**             | Dots, Connected                   | Shows separate points or joins them in Lissajous and Polar sample. |
| **Pause scope**       | On, Off                           | Freezes the picture while audio continues.                         |
| **Show frame rate**   | On, Off                           | Shows how often the scope redraws.                                 |

| Display adjustment | What it changes                   |                      Values |
| ------------------ | --------------------------------- | --------------------------: |
| **Persistence**    | Time for the trace to fade        |                 0.05 to 3 s |
| **Gain**           | Magnification of the sample plots | Auto, 0, 6, 12, 18 or 24 dB |
| **History span**   | Time shown in Mid/Side history    |           5, 10, 30 or 60 s |

### Interface settings

**Theme** switches every ImageControl and MS Control editor between Dark and Light.

| Setting                  | What it changes                     |           Range |
| ------------------------ | ----------------------------------- | --------------: |
| **Editor scale**         | Size of the window and its controls |    100% to 200% |
| **Meter range** (bottom) | Lowest level on the peak meters     | −60 to −24 dBFS |
| **Meter range** (top)    | Highest level on the peak meters    | −24 to +12 dBFS |

Choose **User guide** at the bottom of Settings to open this page.
Click the version number below it to copy it for a bug report.

## Keyboard and mouse

Click in the plugin window first. Shortcuts work when the host passes the keys through to the plugin.

| Action                   | macOS                        | Windows                  |
| ------------------------ | ---------------------------- | ------------------------ |
| Undo                     | Cmd+Z                        | Ctrl+Z                   |
| Redo                     | Cmd+Shift+Z or Cmd+Y         | Ctrl+Shift+Z or Ctrl+Y   |
| Toggle Bypass            | Cmd+B                        | Ctrl+B                   |
| Toggle Delta             | Cmd+D                        | Ctrl+D                   |
| Open Settings            | Cmd+comma                    | Ctrl+comma               |
| Change the scope display | Left or Right arrow          | Left or Right arrow      |
| Open a control's menu    | Right-click or Control-click | Right-click or Shift+F10 |

| Action                       | Gesture                                                  |
| ---------------------------- | -------------------------------------------------------- |
| Reset a slider               | Double-click it.                                         |
| Make fine adjustments        | Hold Shift while you drag, scroll or press an arrow key. |
| Enter an exact value         | Click the number, type the value and press Return.       |
| Enlarge one view in the grid | Double-click the view. Double-click again to return.     |

## Presets and projects

The host saves both **A** and **B** in your project. You can reopen it without the original preset files.
To reuse a sound in another project, save a preset.

| Saved in a preset                                                            | Left out of a preset                 |
| ---------------------------------------------------------------------------- | ------------------------------------ |
| Global input switches and each band's Swap L/R, Invert Left and Invert Right | Listen, Mono, Delta, Solo and Bypass |
| Gains, Width, Recover, Pan, band count, crossovers, Phase, Slope and Pan law | Display settings                     |

Older projects and presets that predate the band switches open with all three switches off in every band.

MS Control saves XML presets in the folders below.
For MS Control RS, replace `MSControl` with `MSControl RS` in each path.
The RS version saves JSON presets. The two formats aren't interchangeable.

| System  | MS Control preset folder                                  |
| ------- | --------------------------------------------------------- |
| macOS   | `~/Library/Application Support/esgrove/MSControl/Presets` |
| Windows | `%APPDATA%\esgrove\MSControl\Presets`                     |

## Troubleshooting

| What you notice                       | What to try                                                                                                                                     |
| ------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| You hear nothing                      | Turn off **Delta** and set **Listen** to Stereo. With no edits, the difference can be silence.                                                  |
| Side and Width are dimmed             | Check the input. A mono track has no Side to adjust.                                                                                            |
| Recover seems to do nothing           | Check for stereo input, listen for Side and check both Side gains. Main Width times band Width must be below 1.00.                              |
| Notes sound late as you play          | Choose **Minimum** instead of Linear in Settings.                                                                                               |
| A track sounds hollow with a dry copy | Try **Linear** with host delay compensation, or turn off Recover and undo the band edits. Minimum can shift the phase relative to the dry copy. |
| The level dips as you switch Phase    | Wait for the fade out and back in to finish before comparing settings.                                                                          |
| The scope is blank                    | Check for stereo output. The scope needs Direct3D 11 on Windows or Metal on macOS. Audio still works without it.                                |

<!-- include: stereo.md -->

<!-- include: width-recovery.md -->

## How MS Control combines the bands

### Main settings and band trims

MS Control combines the main settings with each band's trims before processing that band.
This matters for **Recover**: it responds to how much narrower the band becomes overall,
even when the main control widens the sound and the trim narrows it.

The gain controls use decibels, so their values add. Width already describes a proportion of the Side signal,
so the two Width settings multiply.
For one active band, let $m,s$ be the main Mid and Side gains in dB and $m_b,s_b$ the matching trims in dB.
Let $w_0,w_b$ be the main and band Width multipliers.
The effective linear gains $G_M,G_S$ and Width $w$ used in [Width and Recover](#width-and-recover) are

$$G_M=10^{(m+m_b)/20}, \qquad G_S=10^{(s+s_b)/20}, \qquad w=w_0 w_b$$

Off at either gain stage sets the corresponding gain to zero.
Both Width controls range from 0 to 2, so their product can reach 4.

Unlike ImageControl's full band Width, MS Control's main Width enters each band's recovery calculation
before the bands rejoin.
Every band uses the same Recover percentage. There's no second Width stage after Pan.

### Pan laws

Both pan laws turn down the channel you're moving away from.
**Transfer** adds that amount to the other channel. **Balance** leaves it out.
That difference determines what happens in mono. Transfer preserves the sum of the two channels,
while Balance can change the level and even which sounds remain in the mix.

Let $L,R$ be the left and right samples after the bands rejoin and $L',R'$ the panned samples before Output Gain.
For a pan to the right, $p$ runs from 0 at centre to 1 at hard right.
Let $k$ be 1 for Transfer and 0 for Balance:

$$L'=(1-p)L, \qquad R'=R+kpL$$

To pan left, exchange left and right throughout and use the positive distance from centre.
Keeping the sum constant doesn't guarantee constant power.
With Transfer at hard right, identical inputs double in amplitude on the right and equal but opposite inputs cancel.
Balance leaves the right channel unchanged, so a duplicated mono input loses 6.02 dB
when you pan hard right and listen in mono.

### Scope coordinates

In Lissajous, the difference between the channels moves the point sideways and their sum moves it vertically.
For a left and right sample pair $L,R$ in the scope feed, $x$ increases to the right and $y$ increases upwards.
Before display gain, the coordinates are

$$x=\frac{R-L}{\sqrt{2}}, \qquad y=\frac{L+R}{\sqrt{2}}$$

Polar sample folds the lower half of the plot through the origin by negating both coordinates when $y$ is negative.
With **Listen: Side**, MS Control reverses the right channel for the scope only, keeping Side horizontal in both views.

Polar level divides the spectrum into frequency slots called bins.
A bin's level on the meter scale sets its distance from the centre.
To find the angle, the scope compares the two channels over a 1/32-octave neighbourhood.
Let $P_L,P_R$ be the summed left and right spectral powers in that neighbourhood.
For each bin, multiply the left spectrum value by the complex conjugate of the right value.
Let $K$ be the sum of the real parts of those products.
For nonzero powers, the left-positive balance $b$ and signed coherence $c$ are

$$b=\frac{P_L-P_R}{P_L+P_R}, \qquad c=\frac{K}{\sqrt{P_L P_R}}$$

The angle $\theta$ from vertical is positive **left**.
The function $\mathrm{atan2}$ uses both signs to find the correct quadrant.
It gives the angle in radians from its second argument towards its first:

$$\theta=\frac{1}{2}\,\mathrm{atan2}\left(b,c\sqrt{1-b^2}\right)$$

Equal, in-phase channels point straight up.
With one channel alone, balance is +1 or −1 and coherence is undefined.
The scope places the sound 45° towards the active channel.
For nearly balanced bins with negative coherence,
it draws the sound on both horizontal edges so it doesn't jump between them.

The position histogram groups power by the difference in channel levels instead.
That's why equally loud channels with opposite polarity still appear in the centre of the histogram even
though they cancel in mono.

## Crossover design

<!-- include: crossover-design.md -->

<!-- include: glossary.md -->
