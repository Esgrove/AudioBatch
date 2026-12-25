# ImageControl User Guide

ImageControl lets you adjust how wide a sound feels and where it sits between the left and right speakers.
Use it on a single track, a group of tracks or a full mix, from sound design through mixing and mastering.

You can shape the whole stereo image or work on one frequency range at a time.
Three adjustable crossovers divide the sound into four bands.
For example, you can bring the lowest frequencies to the centre while leaving the rest of the stereo image intact.
Each band has its own width, pan and Mid/Side levels.
You can also swap channels or reverse either channel's polarity in just that band.

The spatial spectrogram shows where different frequencies sit in the stereo image, before or after processing.
The correlation meters help you spot areas that might lose level in mono.
You can listen to a band on its own, check the mono mix or hear just what your changes add or remove.

ImageControl starts in **Linear** phase mode. At the default settings, the samples pass through unchanged,
but you hear them a little later. For live monitoring, **Minimum** adds no delay.
See [Linear phase latency](#linear-phase-latency) for the delay at your sample rate.

This guide covers ImageControl and ImageControl RS.

## Quick start

1. Insert ImageControl on a stereo track or bus and loop a busy passage.
   In the spectrogram, bass appears on the left and treble on the right.
   Sounds in the left channel sit near the top and sounds in the right channel near the bottom.
2. Turn **Width** on **Low** down to 0.00 to bring the bass to the centre.
3. Raise **Width** on **High** to about 1.20. Listen for more space around the highest sounds.
4. Press **Mono**. Does anything important get quieter or disappear? Press **Mono** again to return to stereo.
5. Switch **Bypass** on and off. Adjust **Output Gain** until both versions sound equally loud.
   Check the left and right peaks in your recording software (the host).
6. If the edits affect too much or too little of the sound, [move the crossovers](#crossovers).

![Signal flow for stereo input.](diagrams/image-control-flow.svg)

## Controls

### Band controls

**Low**, **Low Mid**, **High Mid** and **High** each have the same controls.
Solo a band to hear what falls inside it, then listen to the whole mix as you adjust it.

| Control     |                   Range | What to listen for                                                                                 |
| ----------- | ----------------------: | -------------------------------------------------------------------------------------------------- |
| **Mid**     |      Off, −60 to +12 dB | Adjust the part you hear when the left and right channels are averaged to mono.                    |
| **Side**    |      Off, −60 to +12 dB | Adjust the difference between channels. Off removes Side before Recover and Pan.                   |
| **Width**   |            0.00 to 2.00 | Try 0.00 for mono before Pan, 1.00 to leave Side alone or 2.00 to double its amplitude (+6.02 dB). |
| **Recover** |               0 to 200% | Bring some of the room sound back into the centre after narrowing the band.                        |
| **Pan**     | 100% left to 100% right | Move the band towards one channel after adjusting its width.                                       |
| **Solo**    |               On or off | Hear just this band, or solo several bands to hear them together.                                  |
| **Link**    |               On or off | Move Mid to change Side by the same amount. Listen to the whole band get louder or quieter.        |

Use **Side** when you want a level change in dB.
If you want to narrow a band but keep some ambience in mono, lower **Width** instead.
Start with **Recover** at 0% and bring it up while listening in mono.
Listen for detail that fades away as you narrow the band, then check how much of it returns.

Recover adds no signal at Width 1.00 or above, with Side off or when the band has no Side content.
In Minimum mode, a nonzero Recover setting can still change phase across the mix.
See [Width and Recover](#width-and-recover) for listening examples and the maths behind the controls.

On stereo input, three switches let you correct the channels in just one band.
You'll find them above the Mid, Side, Width and Pan values even when the strip is compact.
Expand the strip for Recover and Link, and in ImageControl RS for the band's Solo button too.

![From left to right: Swap L/R, Invert Left and Invert Right.](diagrams/channel-switches.png)

**Swap L/R** exchanges the two channels first.
**Invert Left** and **Invert Right** then reverse the polarity of the selected channel,
turning peaks into dips and vice versa.

For example, with **Swap L/R** and **Invert Left** on,
you hear the original right channel on the left with its polarity reversed.
All three switches act before the Mid and Side gains, Width and Recover.
On mono input the switches are unavailable, but you can still adjust Mid and solo bands.

When you automate a band, your host lists its controls by band name in ImageControl.
ImageControl RS numbers the bands from 1 to 4 instead, starting from **Low**.
For example, **Low: Mid** and **Low: Swap L/R** are **Band 1 Mid** and **Band 1 Swap L/R** in RS.

### Crossovers

Drag a crossover line in the spectrogram to change which frequencies go into the bands on either side.
Double-click the line to reset it. Neighbouring crossovers stay at least a third of an octave apart.

The last two columns show the names you'll see when you automate a crossover in your host.

| Between              | Default | ImageControl   | RS          |
| -------------------- | ------: | -------------- | ----------- |
| Low and Low Mid      |  100 Hz | Low Crossover  | Crossover 1 |
| Low Mid and High Mid |  500 Hz | Mid Crossover  | Crossover 2 |
| High Mid and High    |   5 kHz | High Crossover | Crossover 3 |

If widening **High** affects more of the sound than you intended, solo it and move the top crossover up.
You'll hear the lower frequencies drop out of that band. Clear Solo to check the result in context.

### Full band controls

The panel on the right adjusts the mix after the four bands come back together.
Click the chevron or turn on **Show full band controls** in Settings to open it.
Hiding the panel leaves its settings in effect.

| Control   |              Range | What it changes                                                 | Host name        |
| --------- | -----------------: | --------------------------------------------------------------- | ---------------- |
| **Mid**   | Off, −60 to +12 dB | Mid level of the combined bands                                 | Full Band: Mid   |
| **Side**  | Off, −60 to +12 dB | Side level of the combined bands                                | Full Band: Side  |
| **Width** |       0.00 to 2.00 | Scales all Side content, including any created by the band pans | Full Band: Width |

If none of the band pans seem to move the sound, check full band **Side** and **Width** first.
Turning Side off or setting Width to 0.00 removes the differences you just created.

To hear how the two Width controls interact, solo a band with audible Side, centre its Pan and set the gains to 0 dB.
Turn on **Recover**. Set the band's Width to 0.80 and full band Width to 1.25.
The original Side level returns, but the recovered sound stays in Mid.
Reverse the two Width settings and you get the same Side level without recovery.

### Header

| Control               | How to use it                                                                               |
| --------------------- | ------------------------------------------------------------------------------------------- |
| **Undo** and **Redo** | Step through your edits. These exclude host automation and display settings.                |
| **A** and **B**       | Compare two complete sounds. Use the arrow to copy one to the other before trying a change. |
| **Presets**           | Load, save, rename, delete, import or export sounds.                                        |
| **Pre** and **Post**  | Switch the spectrogram between the input and the output.                                    |
| **Output Gain**       | Adjust the output from −24 to +12 dB to match the bypassed level.                           |
| **Mono**              | Fold the output to mono. Turn it off after checking the mix unless you want a mono render.  |
| **Delta**             | Hear the difference between the audible bands and their time-aligned dry reference.         |
| **Bypass**            | Hear the input at the current latency. Mono still folds it down.                            |

## Filter phase

<!-- include: crossover-phase.md -->

## Displays

### Spatial spectrogram

The plot uses height for stereo position and horizontal distance for pitch.
For example, a centred 100 Hz tone appears near the left edge, halfway up.
Pan it left and it moves up. Raise its frequency and it moves right.

| Read the plot | What it shows                                                                           |
| ------------- | --------------------------------------------------------------------------------------- |
| Left to right | Frequency, from 16 Hz to 20 kHz. Analysis starts at 20 Hz.                              |
| Top to bottom | Stereo position, from the left channel through the centre to the right channel.         |
| Brightness    | Relative level. Brightness adapts to the signal, so use the meters for absolute levels. |

![The 100 Hz tone sits in the centre. The 1 kHz tone leans left and the 8 kHz tone leans right.](diagrams/spatial-spectrogram.svg)

Position depends only on the level difference between channels.
A sound that's equally loud in both channels sits in the centre even if the channels are opposite in polarity.
If it sounds wide in stereo but vanishes in mono, check the phase colours and correlation meters.

![Distance from the centre as the level difference grows. Midpoint and Edge in Settings move the two marked points.](diagrams/position-curve.svg)

Choose **Colour: Frequency** to follow a frequency range as it moves around the stereo image.

![Frequency colours.](diagrams/frequency-colours.svg)

Choose **Colour: Phase coherence** to see how the channels relate at each frequency.
If you see red near the centre, press **Mono** and listen for a note dropping in level or losing its body.

![Phase coherence colours. Red warns of cancellation, especially at equal channel levels.](diagrams/phase-colours.svg)

Low and high frequencies can start together even if the lows appear later on the display.
The display needs a longer stretch of audio to resolve low notes.
If you're following a fast pan in the bass, loop the passage and watch the same frequency on each pass.
See [Spectrogram analysis](#spectrogram-analysis) for the timing table
and how the display calculates position and colour.

### Position profile

Turn on **Show position profile** in Settings to see where the mix carries the most energy.
The blue strip at the left edge of the spectrogram combines all frequencies at each stereo position.
Read it from top to bottom just like the plot: left, centre, right.
Inside the strip, the further the curve reaches to the right, the louder that position is.

![Follow the three tones from the spectrogram example. The 1 kHz tone peaks near L, 100 Hz at C and 8 kHz near R. The centre reaches furthest.](diagrams/position-profile.png)

Here, 0 dB means the loudest position in the mix, not the clipping point.
The vertical lines mark steps of 12 or 24 dB below that level.
On the logarithmic scale the strip spans 16 to 24 Hz. On the Mel scale it stays the same width as you resize the plot.
Increase **Profile range** to see quieter positions.
Compare **Pre** and **Post** over the same passage.
If the curve grows on one side, solo each band in turn to find which range shifted the balance.

### Correlation meters

Each band meter reads from −1 to +1 after Pan and Solo.
The full band meter reads the sum after the full band controls but before Output Gain, Delta and Mono.
That's why pressing **Mono** doesn't necessarily send the meters to +1.

| Indicator        | How to read it                                                                                  |
| ---------------- | ----------------------------------------------------------------------------------------------- |
| Line             | Current correlation. The line turns from blue to orange below zero.                             |
| Yellow highlight | Recent trend. The number follows this trend unless you turn off **Smooth correlation numbers**. |
| Trail            | Range of recent readings                                                                        |

![The orange line has dipped to −0.25, left of the white zero mark. The number still follows the yellow trend at +0.38.](diagrams/correlation-meter.png)

If the line dips below zero, replay that passage in mono.
Listen for sounds that get thinner or disappear, especially if the yellow highlight stays negative.
A blank reading can mean either channel is too quiet to measure. It doesn't mean zero correlation.
See [Correlation](#correlation) for help interpreting the numbers.

### History

Turn on **Show correlation and width history** to follow a passage in the graph below the meters.
The newest reading is on the right. Look for changes in width as one section fades into the next.

| Trace                                              | Bottom |       Top |
| -------------------------------------------------- | -----: | --------: |
| Yellow: correlation                                |     −1 |        +1 |
| Blue: measured width (Side RMS divided by Mid RMS) |      0 | 2 or more |

![The centre line marks 1 for width and 0 for correlation. Replay the part where blue rises above it and yellow dips below, this time in mono.](diagrams/stereo-history.png)

The blue trace measures the sound, not the Width setting.
It can rise as the left and right channels become more different, even if you haven't touched a control.

### Peak meters

The full band panel shows Mid peaks in blue and Side peaks in green, after all processing including Mono.
These are sample peaks, not left and right channel peaks or true peaks.
Check your host's output meters too, especially after panning a band hard to one side.

| Indicator        | Hold time | Fall rate |
| ---------------- | --------: | --------: |
| Bar              |      None |   24 dB/s |
| Thin peak marker |       1 s |   12 dB/s |

![The Mid bar has fallen to −12 dBFS. The thin marker sits at −9 dBFS and the highest peak so far was −3.0 dBFS.](diagrams/peak-meters.png)

Click the number to reset it before playing the loudest passage.
It keeps the highest peak until you click again and stands out above 0 dBFS.

## Recipes

### Make the bass mono

1. Loop a passage with low-frequency detail. Try the lowest crossover between 100 and 150 Hz.
2. Centre **Pan** on **Low** and set its **Width** to 0.00.
   Listen near the crossover. The next band overlaps there, so you may still hear some stereo width.
3. If the bass loses body, try raising **Recover** on **Low** to 50% and then towards 100%.
   Compare in mono and stereo. Check that the low end still sounds full without overpowering the rest.

### Widen the highs safely

1. Start with **Width** at 1.10 on **High** and try moving towards 1.40.
   Listen for a wider image at the top without shifting the centre of the mix.
2. Watch the band's correlation meter. Back off Width if the reading stays below 0.
3. Press **Mono** and check whether any high-frequency detail disappears.
   Return to stereo and compare with **Bypass** at the same loudness.

### Fix a sound that disappears in mono

1. Choose **Colour: Phase coherence** and look for red where you hear the problem.
2. Solo that band and switch **Mono** on and off. If the sound nearly vanishes, try **Invert Right** in that band.
3. Clear Solo. Compare stereo and mono again, listening for any new dips near the crossover.
   Keep the inversion only if it helps the whole mix. Reversing polarity won't correct a timing offset.
4. If you're hearing diffuse ambience rather than a wiring error, undo the inversion.
   Try **Width** at 0.70 and **Recover** at 50%. Narrowing alone won't bring back missing Mid.

If the same polarity error affects the whole recording, correct it at the source or with MS Control's input switches.
If the left and right channels are simply the wrong way round, use **Swap L/R** instead.

### Move a sound without moving the rest

1. Solo the band containing the sound. Bring the crossovers in around it and listen for what else shares the band.
2. Clear **Solo** and move the band's **Pan** a little at a time.
   If another sound moves with it, adjust the nearest crossover to leave more of that sound outside the band.

Pan moves everything in the band. At a hard pan, the peak in the destination channel can rise by up to 6 dB.
Check the channel meters in your host.

### Hear what you changed

Set **Output Gain** to 0 dB and turn **Mono** off. Turn on **Delta**, then solo the band you edited.
For example, after widening **High**, listen for lower frequencies in Delta. If you hear too much, raise the crossover.

Delta subtracts the matching dry bands, not the entire mix. You'll also hear any change in level.
Turn off Delta and Solo before judging the balance.

## Settings

Only **Phase** and **Slope** in Settings change the sound.
You can adjust the display while you listen without affecting the render.

### Processing settings

Use **Linear** when mixing with host delay compensation and **Minimum** when playing live.
In Minimum mode, try the steeper slope if you hear too much of a neighbouring sound move with your edit.
Presets store both settings, but you can't automate them.

| Setting   | Choices              | When to change it                                                                    |
| --------- | -------------------- | ------------------------------------------------------------------------------------ |
| **Phase** | Linear, Minimum      | Choose the crossover type for mixing or live use. See [Filter phase](#filter-phase). |
| **Slope** | 24 dB/oct, 48 dB/oct | Choose how steeply the minimum-phase crossovers separate adjacent bands.             |

### Appearance settings

| Setting             | Choices                    | What changes                                                                 |
| ------------------- | -------------------------- | ---------------------------------------------------------------------------- |
| **Colour**          | Frequency, Phase coherence | Follow frequency ranges or look for possible cancellation in mono.           |
| **Frequency scale** | Logarithmic, Mel           | Logarithmic gives each octave equal space. Mel gives less space to the bass. |
| **Rendering**       | Particles, Solid layers    | Draw the spectrogram as individual particles or solid layers.                |
| **Contrast**        | 0 to 100%                  | Increase contrast to make louder sounds stand out against quieter ones.      |

### Stereo position settings

If small pan moves are hard to see near the centre, lower **Midpoint**.
These settings change where sounds appear, not where you hear them.

| Setting            | Level difference | Where the sound appears             |
| ------------------ | ---------------: | ----------------------------------- |
| **Midpoint (50%)** |       3 to 24 dB | Halfway from the centre to the edge |
| **Edge (99%)**     |      12 to 60 dB | 99% of the way to the edge          |

Edge must be at least 3 dB above Midpoint.

### Correlation settings

For a mono check, turn on band correlation and choose **Colour: Phase coherence**.
Compare **Pre** and **Post** in the spectrogram to see whether a red patch was already in the input.

| Setting                                | Choices                  | What changes                                          |
| -------------------------------------- | ------------------------ | ----------------------------------------------------- |
| **Show band correlation**              | On or off                | Show a correlation meter for each band.               |
| **Smooth correlation numbers**         | On or off                | Follow the trend instead of the live reading.         |
| **Show correlation and width history** | On or off                | Add a history graph for each band.                    |
| **History span**                       | 5, 10, 30 or 60 s        | Choose how much of the passage stays visible.         |
| **History shows**                      | Both, Correlation, Width | Choose which traces to draw.                          |
| **Show full band controls**            | On or off                | Open or hide the panel on the right.                  |
| **Show full band history**             | On or off                | Show the history of the combined bands in that panel. |

### Display behavior settings

| Setting                       | Choices     | What changes                                                                                               |
| ----------------------------- | ----------- | ---------------------------------------------------------------------------------------------------------- |
| **Persistence**               | 0.05 to 3 s | Shorten the fade of the plot, trends and profile to separate attacks. Lengthen it to follow a reverb tail. |
| **Maximize spectrogram**      | On or off   | Enlarge the plot and move the labels inside it.                                                            |
| **Show position profile**     | On or off   | Show the energy at each stereo position as a curve.                                                        |
| **Profile range**             | 24 to 60 dB | Choose how far below the loudest position the curve reaches.                                               |
| **Hide spectrogram**          | On or off   | Leave just the controls in view.                                                                           |
| **Stop spectrogram analysis** | On or off   | Reduce processor and graphics work without stopping audio processing.                                      |
| **Show frame rate**           | On or off   | Display the spectrogram's refresh rate.                                                                    |

### Interface settings

| Setting          | Choices                                        | What changes                                                    |
| ---------------- | ---------------------------------------------- | --------------------------------------------------------------- |
| **Theme**        | Dark, Light                                    | Change the colours of every ImageControl and MS Control editor. |
| **Editor scale** | 100 to 200%                                    | Resize the window and all its controls.                         |
| **Meter range**  | Bottom: −60 to −24 dBFS. Top: −24 to +12 dBFS. | Set the lower and upper limits of the peak meters.              |

Choose **User guide** at the bottom of Settings to open this page.
Click the version number below it to copy it into a bug report.

## Keyboard and mouse

Click inside the plugin window first. Shortcuts work when the window has focus and the host passes the keys through.

| Action                          | macOS                        | Windows                  |
| ------------------------------- | ---------------------------- | ------------------------ |
| Undo                            | Cmd+Z                        | Ctrl+Z                   |
| Redo                            | Cmd+Shift+Z or Cmd+Y         | Ctrl+Shift+Z or Ctrl+Y   |
| Toggle Bypass                   | Cmd+B                        | Ctrl+B                   |
| Toggle Delta                    | Cmd+D                        | Ctrl+D                   |
| Solo the band under the pointer | S                            | S                        |
| Open Settings                   | Cmd+comma                    | Ctrl+comma               |
| Show shortcuts                  | F1                           | F1                       |
| Open a control's menu           | Right-click or Control-click | Right-click or Shift+F10 |

| Action                | Gesture                                                                      |
| --------------------- | ---------------------------------------------------------------------------- |
| Reset a slider        | Double-click it.                                                             |
| Make fine adjustments | Hold Shift while dragging, scrolling or pressing an arrow key.               |
| Enter an exact value  | Click the number, type the value and press Return.                           |
| Move a crossover      | Drag its line in the spectrogram.                                            |
| Move a whole band     | Drag sideways inside the band. The crossovers at its edges move with it.     |
| Adjust a band's Mid   | Hold Cmd (Ctrl on Windows) and drag up or down inside the band, or scroll.   |
| Adjust a band's Side  | Scroll inside the band, or hold Option (Alt on Windows) and drag up or down. |

## Presets and projects

Your host saves both **A** and **B** in the project. You don't need the preset files to reopen it.
Save a preset when you want to use the same sound in another project.

A preset stores the crossovers, Phase, Slope, band gains, Width, Recover, Pan,
**Swap L/R**, **Invert Left**, **Invert Right**, the full band controls, Output Gain and Mono.
It leaves out Solo, Delta, Bypass, Link and the display settings.
Older projects and presets without the channel switches open with all three switches off in every band.

ImageControl saves XML presets in these folders:

| System  | Preset folder                                                |
| ------- | ------------------------------------------------------------ |
| macOS   | `~/Library/Application Support/esgrove/ImageControl/Presets` |
| Windows | `%APPDATA%\esgrove\ImageControl\Presets`                     |

For ImageControl RS, replace `ImageControl` in the path with `ImageControl RS`.
It saves JSON presets separately. The two formats aren't interchangeable.

## Troubleshooting

| What you notice                         | What to try                                                                                                                             |
| --------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| Notes sound late as you play            | Choose **Phase: Minimum** in Settings while recording to avoid the delay of Linear phase.                                               |
| Tracks play out of time with each other | Turn on delay compensation in your host.                                                                                                |
| You hear nothing                        | Turn off **Delta** and check whether you've soloed a silent band.                                                                       |
| Width makes no difference               | Identical channels have no Side to widen. You can still use Pan to move the sound on a stereo bus.                                      |
| Recover makes no difference             | Check that the band has Side content, Side isn't Off and band Width is below 1.00. Narrowing the full band doesn't drive Recover.       |
| You hear a soft echo just before a hit  | Try Minimum phase or smaller differences between adjacent bands to reduce pre-ringing from Linear phase.                                |
| The spectrogram is blank                | Check **Stop spectrogram analysis**. The display needs Direct3D 11 on Windows or Metal on macOS. Audio processing doesn't depend on it. |
| Bass appears later than treble          | Longer analysis windows delay the picture, not the bass. See [Spectrogram analysis](#spectrogram-analysis).                             |

<!-- include: stereo.md -->

<!-- include: width-recovery.md -->

## How ImageControl combines the bands

### Band gains and full band Width

ImageControl adjusts width at two points in the signal path.
Within each band, narrowing the sound reduces Side and gives **Recover** some signal to bring back into Mid.
After Pan and the band mix, full band **Width** scales all the Side that's present at that point,
including differences between the channels that Pan created.
It leaves Mid alone, so it can't undo what Recover added earlier.

The controls express gain in decibels and recovery as a percentage.
The first step is to turn both into factors that can multiply the audio samples directly.

For one band, let $m$ and $s$ be the Mid and Side settings in dB,
$w$ the Width multiplier and $r$ the Recover setting in percent.
ImageControl converts these settings to linear Mid and Side gains $G_M,G_S$
and a recovery factor $a$ for [Width and Recover](#width-and-recover):

$$G_M=10^{m/20}, \qquad G_S=10^{s/20}, \qquad a=r/100$$

Off means zero gain. Only the band's own $w$ determines how much Side narrowing removes for recovery.
ImageControl then pans each band, adds the audible bands together and applies the full band controls once.

Let $M_t,S_t$ be the Mid and Side of that sum, $g_M,g_S$ the linear full band gains converted as above,
and $W$ the full band Width. The signals $M_o,S_o$ just before Output Gain are

$$M_o=g_M M_t, \qquad S_o=g_S W S_t$$

### Band Pan

Pan moves part of one channel into the other. Whatever comes out of the left channel goes into the right,
or vice versa. That keeps the mono sum unchanged, even though the peak level in either channel can change.

Let $L,R$ be the band's left and right samples after Width and Recover, and $L',R'$ the panned samples.
For a rightward pan amount $p$ from 0 (centre) to 1 (hard right),

$$L'=(1-p)L, \qquad R'=R+pL$$

For a leftward pan, exchange left and right throughout and use the positive distance from centre.
At hard right, two identical inputs double in the right channel, while equal and opposite inputs cancel.

## Spectrogram analysis

The spectrogram estimates how much sound each channel carries at each frequency and how the two channels relate.
It needs enough audio to tell nearby frequencies apart, but the more audio it includes in each reading,
the harder it is to tell exactly when a change happened.

ImageControl uses six frequency ranges to balance those two needs.
It looks further back for bass detail and uses shorter stretches of audio to follow quick changes in the highs.
These ranges are independent of the four processing bands, so moving a crossover doesn't change the timing of the display.

### Why the bass appears later

In 20 ms, a 60 Hz tone completes just over one cycle. An 8 kHz tone completes 160.
That short stretch of audio contains very little information to distinguish 60 Hz from, say, 62 Hz.
A longer stretch gives the two waves time to drift apart.
**Only the picture takes longer. The analyser doesn't delay the sound.**

Each reading covers a stretch of recent audio called a **window**.
A fast Fourier transform (FFT) measures the signal at evenly spaced frequencies called **bins**.
**Bin spacing** is the distance between those frequencies within one range.

Successive windows overlap, so the analyser can update often even when it needs a long history.
**Update every** tells you how often it takes a new reading.
**Centre delay** tells you how far back the middle of the window falls, where the audio has the most influence.
The table shows rounded values for **48 kHz** audio.

| Frequency (Hz) | Bin spacing (Hz) | Window (ms) | Approx. centre delay (ms) | Update every (ms) |
| -------------: | ---------------: | ----------: | ------------------------: | ----------------: |
|          20–80 |             0.73 |       682.7 |                     341.3 |              42.7 |
|         80–160 |             1.46 |       341.3 |                     170.7 |              21.3 |
|        160–320 |             2.93 |       170.7 |                      85.3 |              10.7 |
|        320–640 |             5.86 |        85.3 |                      42.7 |              10.7 |
|       640–4000 |            11.72 |        42.7 |                      21.3 |              10.7 |
|    4000–20 000 |            23.44 |        21.3 |                      10.7 |              10.7 |

For a **60 Hz** bass note, the display gets a new reading every **42.7 ms**.
Each reading looks back **682.7 ms**, giving the most weight to the middle, about **341.3 ms** ago.
This way of fading the edges is called a _Hann window_. A short hit tends to look brightest near the middle.
At **8 kHz**, that point is only **10.7 ms** behind the sound.

These aren't fixed waits before the first dot appears. The analyser starts with silence for any missing history.
A hit can show up early and grow brighter. Waiting for the next reading can add up to one update interval,
and the screen refresh takes time too.

**Other sample rates.** At 44.1 kHz the same samples cover more time.
The lowest range spans 743.0 ms, with a centre delay of about 371.5 ms and an update every 46.4 ms.
At 88.2 and 96 kHz the analyser doubles the sample counts, so the timings match 44.1 and 48 kHz respectively.

**How to calculate the table.**
At 48 kHz, the windows use 32 768 samples in the lowest range, then half as many in each successive range, down to 1024.
Between readings, the analyser takes in 2048 new samples in the lowest range,
1024 in the next and 512 in each remaining range.
This step is called the _hop_.

For a window of $N$ samples, a hop of $H$ samples and a sample rate $f_s$ in Hz,
the window length $T$, approximate centre delay $t$ and time between readings $U$ are in seconds:

$$T=N/f_s, \qquad t\approx N/(2f_s), \qquad U=H/f_s$$

Multiply by 1000 to get milliseconds.
For the frequency calculation, the analyser pads the window with another $N$ zeros,
so the spacing between bins is $f_s/(2N)$ Hz.
This gives more points to draw without adding audio history.
It doesn't mean two notes one bin apart are easy to separate.

### How the spectrogram places and colours a sound

Position and phase colour answer different questions. Which channel is louder at this frequency?
And when the channels play together, do their waves reinforce each other or cancel?
Two equally loud signals always appear in the centre, but their phase colour can span the whole scale.

A tone rarely falls exactly on a bin, so its energy can spread across several nearby bins.
The display can estimate the tone's frequency between bins and uses each bin's own power for brightness.
For position and phase colour it considers a narrow range of frequencies together, spanning 1/32 of an octave.

The ratio of the two channels' powers gives the level difference.
For phase colour, the analyser measures how much the waves reinforce or oppose each other.
It scales that measurement by the levels of both channels so turning them up together doesn't change the colour.
Let $P_L,P_R$ be the summed left and right spectral powers in that neighbourhood.
To get $K$, multiply each left spectrum value by the conjugate of its right counterpart and sum the real parts.
For two nonzero powers, the absolute level difference $d$ in dB and signed coherence $C$ are

$$d=10\left|\log_{10}(P_L/P_R)\right|, \qquad C=\frac{K}{\sqrt{P_L P_R}}$$

The vertical bars take the absolute value. The factor 10 converts the base-ten logarithm of a power ratio to dB.
The louder channel determines the direction.
The fractional distance $h$ from centre to edge uses a scale $a$ in dB and a dimensionless exponent $b$:

$$h=\tanh\left((d/a)^b\right)$$

The hyperbolic tangent $\tanh$ compresses positive values towards 1 so even large differences fit on the display.
Midpoint and Edge set $a$ and $b$ so their level differences give distances of 0.50 and 0.99 respectively.
If only one channel is active, the sound appears at that edge.
Its phase colour uses +1 as a fallback, not a measured correlation.

Particle brightness uses a tilt of 3 dB/octave around 1 kHz and a range of 36 dB below an adaptive reference.
A dim haze extends up to another 24 dB below that range.
Before applying the tilt, the display discards bins below −90 dB relative to a full-scale sine in one channel.

## Crossover design

<!-- include: crossover-design.md -->

<!-- include: glossary.md -->
