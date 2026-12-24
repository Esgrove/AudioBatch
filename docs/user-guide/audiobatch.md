# AudioBatch User Guide

AudioBatch measures the level and the loudness of audio files, plays them, and processes many of them at once.
It normalizes files to a level or a loudness, and renders them through a chain of plugins.

There are two versions with the same behavior, AudioBatch and AudioBatchRs.
This guide covers both, and says where they differ.

> Normalizing and processing replace the original files.
> The originals go to the system trash, but back up important files first.

## Quick start

### Measure a folder

1. Press Cmd+O (Ctrl+O on Windows) and choose a folder, or drop files and folders on the window.
   A dropped folder replaces the list, unless you hold Shift. Dropped files are added to it.
2. Wait until every row shows its levels. A file is measured once and remembered until it changes.
3. Click a column to sort by it, such as **LUFS** to find the loudest and the quietest files.

### Normalize files

1. Select the files, or press Cmd+A (Ctrl+A) for all.
2. Choose **Peak** or **Loudness**, and set the target.
3. Press **Normalize**.

The result is an AIFF file with the same name beside the original, with the tags and the artwork.

### Render files through plugins

1. Scan for plugins from the **Plugins** menu.
2. Press Cmd+E (Ctrl+E) to open the plugin chain, and add plugins to it.
3. Turn **Preview Plugin Chain** on, and play a file to hear the result.
4. Select the files and press **Process**.

## The window

### Results table

Right-click the header, or open **Options** and **Columns**, to choose the columns.
Right-click a file for everything that you can do with it.

| Column | What it tells |
| --- | --- |
| **Peak** | The highest sample, in dBFS |
| **True Peak** | The highest point of the wave between the samples, in dBTP. See [True peak](#true-peak) |
| **LUFS** | The integrated loudness of the whole file |
| **PLR** | True peak minus integrated loudness. Low values mean a dense, limited sound |
| **PSR** | True peak minus the loudest three seconds |
| **Crest factor** | Sample peak minus the RMS level |
| **DC** | A constant offset of the wave, which should be close to 0% |
| **Clips** | The number of samples at or above full scale |
| **Correlation** | How alike the two channels are, from −1 to +1 |

The last six are hidden at first.
Removing a file from the list never deletes it.
**Move Selected to Trash** does.
A removed file also stays out of the list when you rescan. Add it again to bring it back.

### Preview

Click the waveform or press Space to play the file.
**Preview view** shows the waveform, the spectrogram, or both.

- The **white line** is the playback position, and the grey line shows where you will land while you drag.
- **Yellow caps** on the waveform mark samples at or above full scale, and **orange caps** true peaks above it.
- **Show Loudness Graph** draws the loudness of the last three seconds as an orange-red line.
- With **Serato Waveform Colours**, files that Serato DJ has analyzed show its colours and cue points.

The spectrogram shows the time from left to right and the frequency from low to high.
If the highs end sharply at 16 to 20 kHz, the file may once have been compressed.
That is a hint and not proof.

### Gain of a file

The gain slider sets a gain for the selected files.
The preview plays it, and processing applies it before the first plugin.
It does not change the file by itself.
**Show custom gain estimates** shows the expected levels in parentheses beside the measured ones.

## Normalizing

| Mode | Target | What it does |
| --- | --- | --- |
| **Peak** | −12 to 0 dBFS | Brings the highest sample to the target. The loudness of the files still differs |
| **Loudness** | −24 to −6 LUFS | Brings every file to the same loudness, and keeps the true peak at −0.3 dBTP or lower |

Use Loudness when files should sound equally loud, such as in a playlist.
Use Peak when you want the most level without any other change.

| Use | A common target |
| --- | --- |
| Streaming services | −14 LUFS |
| Podcasts | −16 LUFS |
| European broadcast | −23 LUFS |
| Room for mastering | Peak at −6 dBFS |

Services change their targets, so check the current one of yours.

A file with high peaks can stay below its loudness target,
because the gain stops where the true peak reaches −0.3 dBTP.
AudioBatch never limits or clips a file to make it louder.
To go further, put a limiter in the plugin chain.
A silent file, or one that needs more than 40 dB of gain, is refused.

## Plugin chains

The chain holds effects that run one after another.
You can reorder them, turn each one on and off, and open its window.

| Version | Plugin formats |
| --- | --- |
| AudioBatch | VST3, and Audio Unit on macOS |
| AudioBatchRs | VST3 and CLAP |

- **Presets** save the chain with all plugin settings. The two versions cannot read each other's presets.
- **Preview Plugin Chain** plays the file through the chain while you change it.
- **Compensate Preview Plugin Latency** keeps the sound in step with the waveform.
  Without it, playback starts at once with the delay of the plugins, and the playhead waits until the file is heard.
- **Normalize** beside Process applies the normalization gain before the first plugin.
  The gain of a file, when it has one, is used instead.

The output is a 16-bit AIFF file.
AudioBatch removes the latency of the plugins, keeps up to 20 seconds of reverb tail for each plugin,
and cuts silence below −96 dBFS from the end, but never makes the file shorter than the original.

> AudioBatch adds no dither and no gain after the chain.
> Put a limiter and a dither plugin at the end of the chain when the sound needs them.
> The result tells when samples were clipped.

### Filter phase in a chain

Many equalizers, crossovers, and imaging plugins offer linear and minimum phase.
Rendering files is not live, and AudioBatch removes all latency, so latency is no reason to avoid linear phase here.

| Situation | Phase | Why |
| --- | --- | --- |
| Finished stereo files | Linear | It keeps the phase of the whole mix |
| Large boosts or cuts in the bass | Minimum | The ringing before a hit is longest there with linear phase |
| Drums and other sharp hits | Compare both | Linear adds a soft echo before the hit, and minimum rings after it |
| Files that will be mixed with the original | Linear | A phase shift causes comb filtering with the original |

![A short low hit through a crossover in both modes.](diagrams/ringing.svg)

## Files and formats

| Format | AudioBatch | AudioBatchRs |
| --- | --- | --- |
| WAV, AIFF, FLAC, MP3 | Yes | Yes |
| AAC, Apple Lossless | On macOS | Yes |
| Ogg Vorbis, Opus | Yes | No |

![The way of a file through AudioBatch.](diagrams/audiobatch-flow.svg)

- Normalizing keeps the sample rate, and the bit depth where AIFF supports it.
  32-bit float becomes 24-bit, and MP3 becomes 16-bit.
- Another file with the name of the output is kept, unless **Overwrite** is on.
- The output keeps the tags of every format, and the names, notes, and markers of an AIFF file.
  If the tags cannot be copied, the original stays as it was.
- **Cancel Run** keeps the finished files and leaves the others untouched.

On Windows, drives without a recycle bin, such as network shares, cannot take the original.
Copy the files to a local drive first.

## Recipes

### Normalize an album

Normalizing each file of an album to one loudness makes its quiet songs as loud as its loud ones.
To keep the differences, find the file with the highest **True Peak**, note how far it is from −0.3 dBTP,
select all files, and set that same gain for them.
Then press **Process**.
The chain needs at least one enabled plugin, such as a limiter that the gain does not reach.

### Find damaged files

1. Show the columns **Clips**, **DC**, and **Correlation**.
2. Sort by **Clips**. Many clips mean that the file was recorded or limited too loud.
3. Sort by **Correlation**. A value below 0 means that the file loses sound in mono.
4. A **DC** of more than about 1% costs headroom. A high-pass filter removes it.

### Compare a chain with the original

1. Select a file and play it.
2. Turn **Preview Plugin Chain** on and off.
3. Compare at the same loudness, because the louder one nearly always seems better.

## Command line

The commands are `audiobatch` and `audiobatch-rs`, with the same options.

```shell
# Measure a folder with its subfolders, loudest first
audiobatch -r -s lufs --reverse music

# Save the levels for a spreadsheet
audiobatch -r -o csv music > levels.csv

# Normalize to a peak, or to a loudness
audiobatch -n --peak -1 song.wav
audiobatch -r -n --lufs -14 album

# Render through a saved chain
audiobatch process --preset Master -r album

# List the known plugins, after a new scan
audiobatch list --rescan
```

| Option | What it does |
| --- | --- |
| `-r`, `--recurse` | Includes subfolders |
| `-f`, `--refresh` | Measures again instead of using remembered values |
| `-n`, `--normalize` | Normalizes the files |
| `--peak`, `--lufs` | Sets the target |
| `-F`, `--force` | Replaces an existing output file |
| `-D`, `--delete` | Deletes the originals for good instead of moving them to the trash |
| `-j`, `--jobs` | Sets how many files are handled at once |
| `-s`, `--sort` | Sorts by `peak`, `lufs`, `name`, or `path` |
| `-S`, `--reverse` | Reverses the order |
| `-o`, `--output` | Prints a `table`, `csv`, or `json` |

`audiobatch help process` and `audiobatch help list` show the options of those commands.
The exit code is 0 for success, 1 for wrong arguments, 2 when a file failed, and 130 after Ctrl-C.

## Settings

Audio Settings chooses the audio device, its sample rate, and its buffer size.
On Windows, playback needs an ASIO device.

| Setting | What it does |
| --- | --- |
| **Preview view** | Shows **Waveform**, **Spectrogram**, or both, **Both: side by side** or **Both: stacked** |
| **Preview plugin chain** | Plays files through the plugin chain |
| **Compensate plugin latency** | Keeps the sound of the chain in step with the waveform |
| **Continue playback when changing files** | Starts the next file that you select, if a file is playing |
| **Play from first cue point** | Starts at the first Serato cue point when it is in the first half of the file |
| **Serato waveform colours** | Colours the waveform from the Serato tag |
| **Show loudness graph** | Draws the short-term loudness, within the limits that you set |
| **Show custom gain estimates** | Shows the expected levels with the gain of a file |

The **Options** menu has these too, and some more:

| Option | What it does |
| --- | --- |
| **Collapse Bottom Section** | Leaves one row of the preview, so the list gets more room |
| **Overload indicators** | Marks **Peak overloads** and **True-peak overloads** on the waveform. **Overload vertical lines** extends the marks over its height |
| **Show Album Artwork** | Shows the cover beside the file name |
| **Columns** | Chooses the columns of the list |
| **Output Device** | Chooses the audio device |

## Keyboard shortcuts

| Action | macOS | Windows |
| --- | --- | --- |
| Choose a folder | Cmd+O | Ctrl+O |
| Add a folder | Cmd+Shift+O | Ctrl+Shift+O |
| Rescan | F5 | F5 |
| Select all files | Cmd+A | Ctrl+A |
| Play or stop | Space | Space |
| Stop and return to the start | Escape | Escape |
| Jump to a Serato hot cue | 1 to 8 | 1 to 8 |
| Cancel the run | Cmd+. | Ctrl+. |
| Show in the file manager | Cmd+R | Ctrl+R |
| Remove from the list | Delete | Delete |
| Move to the trash | Cmd+Backspace | Ctrl+Backspace |
| Move to the trash without asking | Cmd+Shift+Backspace | Ctrl+Shift+Backspace |
| Plugin chain | Cmd+E | Ctrl+E |
| Audio Settings | Cmd+P | Ctrl+P |
| Fold the bottom section | Cmd+Shift+Space | Ctrl+Shift+Space |

## Troubleshooting

| Problem | What to check |
| --- | --- |
| A file stays below the loudness target | Its true peak reached −0.3 dBTP. Use a limiter in the chain |
| A file already has the target and is skipped | An AIFF file that needs no change is not written again |
| Nothing plays on Windows | Choose an ASIO device in Audio Settings |
| Playback starts late with a chain | The plugins need their latency first. Turn **Compensate Preview Plugin Latency** off to start at once |
| A plugin is missing | Scan again. A plugin that crashed during a scan is on the blacklist |
| A processed file sounds different from the preview | Some plugins work differently in offline rendering |
| The output exists already | Turn **Overwrite** on, or move the old file away |
| The application closes with a plugin | The plugin crashed. Remove it from the chain, and look for an update |

## How it works

### Decibels

A level in decibels compares an amplitude $a$ with full scale, which is 1:

$$\mathrm{dBFS} = 20 \log_{10} |a|$$

6 dB is twice the amplitude, and a gain of $g$ dB multiplies the samples by $10^{g/20}$.

### True peak

The wave that a converter plays runs smoothly between the samples, and can be higher than all of them.
The true peak is measured with a filter that calculates points between the samples, four per sample at 44.1 and 48 kHz.

![The samples miss the top of this wave by 3 dB.](diagrams/true-peak.svg)

A true peak above 0 dBTP can distort in a converter or when the file is compressed to MP3 or AAC.

### Loudness

Loudness follows ITU-R BS.1770 and EBU R 128.
A filter first turns the sound into what the ear notices, with more highs and less deep bass.
The mean square $z_i$ of each channel $i$ then gives the loudness in LUFS:

$$L = -0.691 + 10 \log_{10} \sum_i G_i \, z_i$$

$G_i$ is 1 for the left, right, and centre channels, and 1.41 for the surround channels.

| Value | Measured over |
| --- | --- |
| Short-term loudness | The last three seconds, ten times per second |
| Integrated loudness | The whole file, without its quiet parts |

Integrated loudness is measured in blocks of 400 ms that start every 100 ms.
Two gates leave the quiet parts out.
Blocks below −70 LUFS never count.
The rest gives a first loudness $L_1$, and blocks more than 10 LU below that do not count either:

$$L_I = -0.691 + 10 \log_{10} \left( \frac{1}{N} \sum_{L_j \, > \, \max(-70, \; L_1 - 10)} \; \sum_i G_i \, z_{ij} \right)$$

$N$ is the number of blocks that count.
A mono file is measured as if it played on both speakers, so it reads the same as the same sound in stereo.

### Statistics

With the true peak $P_T$, the sample peak $P_S$, the integrated loudness $L_I$,
the highest short-term loudness $L_S$, and the RMS value of all samples:

$$
\mathrm{PLR} = P_T - L_I, \qquad
\mathrm{PSR} = P_T - L_S, \qquad
\mathrm{Crest} = 20 \log_{10} \frac{|a|_{\max}}{\mathrm{RMS}}
$$

The correlation of the channels, with their means $\bar{L}$ and $\bar{R}$:

$$
\rho = \frac{\sum_n (L_n - \bar{L})(R_n - \bar{R})}
{\sqrt{\sum_n (L_n - \bar{L})^2 \, \sum_n (R_n - \bar{R})^2}}
$$

### The gain of normalizing

For a target $T$, Peak and Loudness use these gains in dB:

$$g_{\mathrm{peak}} = T - P_S, \qquad g_{\mathrm{loudness}} = \min(T - L_I, \; -0.3 - P_T)$$

The first part of the minimum reaches the target, and the second keeps the true peak at −0.3 dBTP or lower.
A file at −20 LUFS with a true peak of −5 dBTP and a target of −14 LUFS needs 6 dB.
It gets 4.7 dB, and ends at −15.3 LUFS.

### Estimates with gain

**Show custom gain estimates** measures the file again with its gain and with every sample cut at full scale.
Its loudness $L_C$ is what hard clipping would give.
For gains from 0 to 6 dB, a formula that was fitted to a real limiter adds what a limiter costs:

$$L_{\mathrm{limiter}} = L_C - 0.3 - 1.348 \, d^{\,0.704}, \qquad d = \max(0, \; L_I + g - L_C)$$

It was measured on a few songs with one limiter, so take it as a hint.

### Spectrogram

Each column analyzes 4096 samples, and the next column starts 1024 samples later.
At 44.1 kHz that is 93 ms of sound every 23 ms.
The frequency axis follows the mel scale, which is close to how the ear hears pitch:

$$m = 2595 \log_{10} \left( 1 + \frac{f}{700 \, \mathrm{Hz}} \right)$$
