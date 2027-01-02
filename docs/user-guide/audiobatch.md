# AudioBatch User Guide

Use AudioBatch to compare levels and loudness, listen to your files and process a whole folder at once.
You can normalize tracks to a peak or loudness target, or run them through a chain of plugins.

This guide covers AudioBatch and AudioBatchRs. They work the same way unless the guide notes a difference.

> Normalizing and processing replace the original files.
> The originals go to the system trash, but back up important files first.

## Quick start

### Measure a folder

1. Press Cmd+O (Ctrl+O on Windows) and choose a folder, or drop files and folders on the window.
   Dropping files adds them to the list. Dropping a folder replaces the list. Hold Shift to add the folder instead.
2. Watch for the readings to appear. If any are missing, check **Status** for errors.
   AudioBatch remembers the measurements until the file changes.
3. Click **LUFS-I** to compare whole tracks. A track at −12 LUFS measures louder than one at −18 LUFS.
   Sort by **True Peak** instead to find files with the least room for a boost.

Opening, measuring and playing files leave the audio untouched.

### Normalize files

1. Make a copy of one file and select the copy in the table.
2. Choose **Peak** to set the highest sample level in dBFS or **Loudness** to match tracks in LUFS.
   Set your target.
3. Press **Normalize**. The output is an AIFF file in the source folder, with the same base name.
4. Check **Status**, **Peak**, **True Peak** and **LUFS-I** on the result and listen to it.
   If it sounds right, select the remaining files and repeat. Cmd+A (Ctrl+A) selects all rows.

Each file gets its own gain. To preserve differences between songs, see [Normalize an album](#normalize-an-album).

### Render files through plugins

1. Scan for plugins from the **Plugins** menu.
2. Press Cmd+E (Ctrl+E) to open the plugin chain, and add plugins to it.
3. Turn **Preview Plugin Chain** on, and play a file to hear the result.
4. Select a test copy and press **Process**.
   Check for clipping and listen to the last few seconds. Does the reverb fade naturally or cut off?
   Adjust the chain if needed before processing the rest.

## The window

### Results table

Right-click the header or choose **Options** → **Columns** to pick the readings you want to see.
Right-click a file to see the actions available for it.

| Column                           | Unit | What it shows                                                   |
| -------------------------------- | ---- | --------------------------------------------------------------- |
| **Peak**, **Peak L**, **Peak R** | dBFS | Largest sample magnitude overall, on the left and on the right  |
| **True Peak**                    | dBTP | Estimated maximum, including peaks between samples              |
| **LUFS-I**                       | LUFS | Integrated loudness across the track                            |
| **LUFS-S**                       | LUFS | Highest short-term loudness, useful for comparing loud passages |
| **Gain**                         | dB   | Your custom input gain, not a change to the source measurements |

The peak readings use decibels relative to full scale (dBFS) and decibels true peak (dBTP).
Loudness uses loudness units relative to full scale (LUFS), and gain uses decibels (dB).

**Peak L**, **Peak R** and **Gain** are hidden by default.
So are these six extra columns, which describe the source audio.

| Column    | Unit or range   | What it shows                                                       |
| --------- | --------------- | ------------------------------------------------------------------- |
| **PLR**   | dB              | True peak minus integrated loudness                                 |
| **PSR**   | dB              | Whole-file true peak minus maximum short-term loudness              |
| **Crest** | dB              | How far the sample peak sits above the root mean square (RMS) level |
| **DC**    | % of full scale | Largest channel average by magnitude                                |
| **Clips** | Samples         | Count at or beyond either full-scale limit, across all channels     |
| **Corr**  | −1 to +1        | Stereo correlation over the whole file                              |

Press Delete to remove a file from the list without deleting it from disk.
It stays off the list even after a rescan. Add it again to bring it back.
Use **Move Selected to Trash** only if you want to discard the file itself.

### Preview

Click the waveform or press Space to play the file.
**Preview view** shows the waveform, the spectrogram, or both.

- The **white line** follows playback. As you drag, the grey line shows where you’ll land.
- **Yellow caps** mark samples at or above full scale (0 dBFS).
  **Orange caps** mark true peaks above full scale (0 dBTP).
- **Show Loudness Graph** draws an orange-red line. Each point shows loudness in LUFS over the preceding three seconds.
- With **Serato Waveform Colours**, files that Serato DJ has analyzed show its colours and cue points.

Read the file spectrogram from left to right for time and from bottom to top for frequency.
Try showing both views to see which frequencies stand out at a spike in the waveform.
A sharp cutoff between 16 and 20 kHz can hint at earlier lossy compression, but it doesn’t prove it.

### Gain of a file

Select one or more rows and choose a gain between −12 dB and +12 dB with the slider.
AudioBatch remembers each file’s setting, updates the waveform and plays the preview at the new level.
The source audio stays unchanged. Return the slider to 0 dB to clear the custom gain.

Turn on **Show custom gain estimates** to see predictions in parentheses beside the measurements.
For example, adding 3 dB to a file peaking at −2 dBFS predicts +1 dBFS at the plugin input.
That warns of possible overload, even if the loudness estimate looks reasonable.
The [estimates](#estimates-with-gain) do not measure the plugin output.

- **Normalize** calculates a gain from the source measurements and your target, not from the slider.
- **Process** applies custom gain before the first plugin, instead of any requested pre-plugin normalization.
  To use the same normalization rule for every file, clear custom gain on the whole selection first.

## Normalizing

| Mode         |   Target range | What to expect                                                       |
| ------------ | -------------: | -------------------------------------------------------------------- |
| **Peak**     |  −12 to 0 dBFS | Sets the sample peak without limiting true peak or matching loudness |
| **Loudness** | −24 to −6 LUFS | Aims for the integrated loudness target with a −0.3 dBTP ceiling     |

Both modes turn each file up or down by a fixed amount, the same for every channel.
Neither compresses the music or limits individual hits.

**Leave space for mixing.** If a drum loop peaks at −2 dBFS, setting **Peak** to −6 dBFS turns it down by 4 dB.
The quiet notes drop by 4 dB too. Turning the loop down can’t restore peaks that clipped during recording.

**Match a playlist.** Suppose two tracks measure −20 LUFS. Both need a 6 dB boost to reach −14 LUFS.
Only the first has enough room below the true-peak ceiling.

| Track | Source true peak | Gain applied | Expected loudness |
| ----- | ---------------: | -----------: | ----------------: |
| A     |          −8 dBTP |        +6 dB |          −14 LUFS |
| B     |          −5 dBTP |      +4.7 dB |        −15.3 LUFS |

For a closer match without changing the dynamics, try −16 LUFS instead.
Both tracks have room for the 4 dB boost.

| Use                       | A common target |
| ------------------------- | --------------: |
| Streaming services        |        −14 LUFS |
| Podcasts                  |        −16 LUFS |
| European broadcast        |        −23 LUFS |
| Room for mastering (Peak) |         −6 dBFS |

These are starting points, not delivery specifications.
Check the required loudness and true-peak limit separately. A service may require more headroom than −0.3 dBTP.
Measure the final delivery file, especially after resampling or lossy encoding.

Neither mode can normalize silence. **Loudness** also needs a measurable integrated value.
For a short sound with a peak but no **LUFS-I**, try **Peak** instead.
AudioBatch refuses a calculated boost above 40 dB rather than silently applying less.
For example, going from −50 dBFS to −6 dBFS takes 44 dB.
Check the recording first: you’d raise the noise floor by 44 dB too.

## Plugin chains

Plugins run in order. You can rearrange them, switch each one on or off and open its window to adjust the sound.
For example, put an equalizer before a compressor if you want a bass cut to affect how the compressor responds.

| Version      | Plugin formats                |
| ------------ | ----------------------------- |
| AudioBatch   | VST3, and Audio Unit on macOS |
| AudioBatchRs | VST3 and CLAP                 |

- **Presets** save the chain with all plugin settings. The two versions cannot read each other’s presets.
- **Preview Plugin Chain** plays the file through the chain while you change it.
- **Compensate Preview Plugin Latency** keeps the sound in step with the waveform.
  With compensation off, playback starts immediately, but you hear the plugins’ delay.
  The playhead waits until you hear the file.
- **Normalize** beside **Process** sets the level going into the first plugin.
  A file’s custom gain takes priority.
  If normalization fails, AudioBatch lets you know and keeps the input level unchanged.
  Processing continues. Plugins can change both peaks and loudness, so check the output against your target.

**Process** writes a 16-bit AIFF file.
AudioBatch compensates for plugin latency and keeps up to 20 seconds of reverb tail per plugin.
It trims trailing silence below −96 dBFS without making the file shorter than the original.

> AudioBatch adds no dither and no gain after the chain.
> Put a limiter and a dither plugin at the end of the chain when the sound needs them.
> Check the result to see whether any samples clipped.

### Filter phase in a chain

Many equalizers, crossovers and imaging plugins let you choose between linear and minimum phase.
Delay compensation lines up the render with the source, but it can’t undo changes to the shape of a hit.
Try both modes on a kick drum after a pause. The pause makes it easier to hear ringing just before the kick.

| Situation                                  | Phase        | Why                                                                                 |
| ------------------------------------------ | ------------ | ----------------------------------------------------------------------------------- |
| Finished stereo files                      | Linear       | Preserves relative timing across frequencies after delay compensation               |
| Large boosts or cuts in the bass           | Minimum      | With linear phase, ringing before a hit lasts longest in the bass                   |
| Drums and other sharp hits                 | Compare both | Listen for ringing before the hit with linear phase and after it with minimum phase |
| Files that will be mixed with the original | Linear       | Check the sum for cancellations caused by timing or phase differences               |

![A short low hit through a crossover in both modes.](diagrams/ringing.svg)

## Files and formats

| Format               | AudioBatch | AudioBatchRs |
| -------------------- | ---------- | ------------ |
| WAV, AIFF, FLAC, MP3 | Yes        | Yes          |
| AAC, Apple Lossless  | On macOS   | Yes          |
| Ogg Vorbis, Opus     | Yes        | No           |

![How a file moves through AudioBatch.](diagrams/audiobatch-flow.svg)

- Normalizing preserves the sample rate and, where AIFF supports it, the bit depth.
  AudioBatch converts 32-bit float to 24-bit and MP3 to 16-bit.
- If another file already has the output name, AudioBatch leaves it alone unless you turn on **Overwrite**.
- AudioBatch copies tags from every supported format. For AIFF, it also keeps names, notes and markers.
  If it can’t copy the tags, it leaves the original untouched.
- **Cancel Run** keeps the finished files and leaves the others untouched.

On Windows, AudioBatch can’t move originals to the recycle bin on drives that don’t have one, such as network shares.
Copy the files to a local drive first.

Windows also allows broken characters in file names that are not valid Unicode.
AudioBatch skips such files and shows their number in the status bar. Rename them to add them to the list.

## Recipes

### Normalize an album

If you normalize each song separately, a quiet interlude may end up as loud as the song that follows it.
Use one gain setting for the whole album to preserve the contrast.
This lets you choose how much headroom to leave, not a target album loudness in LUFS.

1. Sort by **True Peak**. If the highest reading is −3.5 dBTP, a shared boost of 2.5 dB leaves 1 dB of headroom.
2. Select the album and set the slider to +2.5 dB. Leave pre-plugin **Normalize** off.
3. **Process** needs an enabled plugin. Use a gain plugin set to 0 dB with no other processing.
   A compressor or limiter can change the balance between songs.
4. Test copies of the interlude and the loudest song first. Both peaks should rise by about 2.5 dB.
   Check the transition by ear. If you need to retain more than 16 bits, do not use this render path.

### Find damaged files

1. Show **Clips**, **DC** and **Corr**. Use them to decide where to listen first.
2. Sort by **Clips** and listen around the yellow marks.
   One full-scale sample doesn’t necessarily mean audible distortion.
   A count of zero can be misleading too: someone may have turned the recording down after it clipped.
3. For negative **Corr**, compare stereo and mono playback. Listen for voices or bass that disappear.
   A positive average can still hide cancellation in one passage.
4. Check large **DC** readings against the channel values. A sustained offset leaves less room on one side of the wave.
   A short asymmetric sound can also have a nonzero average, so listen before filtering.

### Compare a chain with the original

1. Play a familiar passage, such as a drum fill followed by a pause.
2. Clear custom gain and switch **Preview Plugin Chain** on and off over the same passage.
3. Use the plugin output control to match listening levels. That way, a simple boost won’t sway your comparison.
4. Render a copy and compare **LUFS-I**, **LUFS-S** and **True Peak** with the original.
   Listen for changes to the attack of each hit and the way the sound fades into the pause.

## Command line

Use `audiobatch` for AudioBatch or `audiobatch-rs` for AudioBatchRs. Both accept the same options.
The first two examples only measure files. Try the normalization and processing commands on copies first.

```shell
# Measure a folder with its subfolders, loudest first
audiobatch -r -s lufs --reverse music

# Save the levels for a spreadsheet
audiobatch -r -o csv music > levels.csv

# Set the song peak to −1 dBFS or normalize each album track to a target of −14 LUFS
audiobatch -n --peak -1 song.wav
audiobatch -r -n --lufs -14 album

# Render through a saved chain
audiobatch process --preset Master -r album

# Scan again and list the known plugins
audiobatch list --rescan
```

| Option              | What it does                                                       |
| ------------------- | ------------------------------------------------------------------ |
| `-r`, `--recurse`   | Includes subfolders                                                |
| `-f`, `--refresh`   | Measures again instead of using remembered values                  |
| `-n`, `--normalize` | Normalizes the files                                               |
| `--peak`, `--lufs`  | Sets the sample peak target in dBFS or the loudness target in LUFS |
| `-F`, `--force`     | Replaces an existing output file                                   |
| `-D`, `--delete`    | Deletes the originals for good instead of moving them to the trash |
| `-j`, `--jobs`      | Sets how many files are handled at once                            |
| `-s`, `--sort`      | Sorts by `peak`, `lufs`, `name`, or `path`                         |
| `-S`, `--reverse`   | Reverses the order                                                 |
| `-o`, `--output`    | Prints a `table`, `csv`, or `json`                                 |

Run `audiobatch help process` or `audiobatch help list` for the options specific to each command.
If you’re writing a script, check the exit code before moving on to the next batch.

| Exit code | Meaning                                                                                      |
| --------: | -------------------------------------------------------------------------------------------- |
|         0 | Success                                                                                      |
|         1 | Invalid arguments, or an error that stopped the run, such as a plugin chain that cannot load |
|         2 | At least one file failed                                                                     |
|       130 | You interrupted the run with Ctrl-C                                                          |

## Settings

Open **Audio Settings** to choose your playback device, sample rate (Hz) and buffer size (samples).
On Windows, choose an ASIO device for playback.

| Setting                                   | What it does                                                                                           |
| ----------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| **Preview view**                          | Choose **Waveform**, **Spectrogram**, **Both: side by side** or **Both: stacked**                      |
| **Preview plugin chain**                  | Plays files through the plugin chain                                                                   |
| **Compensate plugin latency**             | Keeps the sound of the chain in step with the waveform                                                 |
| **Continue playback when changing files** | Starts a newly selected file if you’re already listening to one, and plays the next file when one ends |
| **Play from first cue point**             | Starts at the first Serato cue point when it is in the first half of the file                          |
| **Serato waveform colours**               | Colours the waveform from the Serato tag                                                               |
| **Show loudness graph**                   | Plot short-term loudness within the limits you set in LUFS                                             |
| **Show custom gain estimates**            | See how each file’s custom gain could affect its levels                                                |
| **Theme**                                 | Choose **Dark** or **Light** colours, or **System** to follow your computer                            |

You’ll also find these settings in **Options**, along with the following controls:

| Option                      | What it does                                                                                                               |
| --------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| **Collapse Bottom Section** | Keep one preview row to make more room for files                                                                           |
| **Overload indicators**     | Mark **Peak overloads** and **True-peak overloads** on the waveform. Use **Overload vertical lines** for full-height marks |
| **Show Album Artwork**      | Show the cover beside the file name                                                                                        |
| **Columns**                 | Choose which columns appear in the list                                                                                    |
| **Output Device**           | Choose where to play the audio                                                                                             |

### Cache size

AudioBatch remembers the results of every file it has analyzed, so unchanged files load at once.
Set how much disk space this cache can use under **Cache** in **Audio Settings**:

| Setting          | What it does                                                                                                       |
| ---------------- | ------------------------------------------------------------------------------------------------------------------ |
| **Spectrograms** | Space for the spectrograms of the files you open, 1 GB by default. Choose **Off** to draw them again every time    |
| **Total size**   | Space for the whole cache, 5 GB by default. Files with a custom gain stay in the cache, even when it is full       |

A full cache drops its oldest entries first.
AudioBatch analyzes those files again when you next add them, and draws a spectrogram again when you open the file.
Both versions of AudioBatch share the cache and its limits, and so does the command line.

## Keyboard shortcuts

| Action                           | macOS               | Windows              |
| -------------------------------- | ------------------- | -------------------- |
| Choose a folder                  | Cmd+O               | Ctrl+O               |
| Add a folder                     | Cmd+Shift+O         | Ctrl+Shift+O         |
| Rescan                           | F5                  | F5                   |
| Select all files                 | Cmd+A               | Ctrl+A               |
| Play or stop                     | Space               | Space                |
| Stop and return to the start     | Escape              | Escape               |
| Jump to a Serato hot cue         | 1 to 8              | 1 to 8               |
| Cancel the run                   | Cmd+.               | Ctrl+.               |
| Show in the file manager         | Cmd+R               | Ctrl+R               |
| Remove from the list             | Delete              | Delete               |
| Move to the trash                | Cmd+Backspace       | Ctrl+Backspace       |
| Move to the trash without asking | Cmd+Shift+Backspace | Ctrl+Shift+Backspace |
| Open the plugin chain            | Cmd+E               | Ctrl+E               |
| Open Audio Settings              | Cmd+P               | Ctrl+P               |
| Fold the bottom section          | Cmd+Shift+Space     | Ctrl+Shift+Space     |

## Troubleshooting

| Problem                                       | What to check                                                                                                                      |
| --------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| A track falls short of the loudness target    | Check **True Peak**. If the ceiling limited the boost, lower the common target or preview a limiter before rendering copies        |
| AudioBatch skips a file already at the target | AudioBatch skips rewriting AIFF files that need no change                                                                          |
| Nothing plays on Windows                      | Choose an ASIO device in **Audio Settings**                                                                                        |
| Playback starts late with plugins             | AudioBatch waits to compensate for plugin delay. Turn off **Compensate Preview Plugin Latency** to start immediately               |
| A plugin is missing                           | Scan again. If the plugin crashed an earlier scan, first remove it from the blacklist in the plugin manager, because scans skip it |
| A render sounds different from the preview    | Some plugins behave differently when rendering offline. Compare a short test render with the preview                               |
| The output file already exists                | Move the old file first or turn on **Overwrite** to replace it                                                                     |
| AudioBatch closes when you use a plugin       | The plugin may have crashed. Remove it from the chain and check for an update                                                      |

## How it works

### Decibels

A level in dBFS compares a sample with full scale. A gain in dB tells you how much to change it.
Samples at half full scale, positive or negative, measure about −6.02 dBFS.
Adding 6.02 dB nearly doubles their magnitude. It does not mean the sound seems twice as loud.

$$P = 20 \log_{10} |a|, \qquad b = a \times 10^{g/20}$$

Think of the two formulas as answering different questions.

**How high is this sample?** The input $a$ is a signed fraction of full scale.
For a level reading, +0.5 and −0.5 count equally. The bars in $|a|$ mean we use the magnitude and ignore the sign.
The file peak uses the largest magnitude across all samples and channels.

The base-ten logarithm $\log_{10}$ tells us which power of ten gives that magnitude.
For example, 0.1 is ten to the power −1, so the factor of 20 for amplitude ratios gives a level $P$ of −20 dBFS.
Zero has no finite logarithm. Silence corresponds to negative infinity, not 0 dBFS.

**What happens when I change the gain?** The output $b$ is a signed fraction of full scale too.
For a gain $g$ in dB, ten raised to the power $g/20$ gives the unitless multiplier.
This time the sign matters: the multiplication ($\times$) applies to the original signed sample.
At 0 dB the multiplier is 1, so nothing changes. Negative gain makes the sample smaller without reversing polarity.

### True peak

The reconstructed waveform can crest between stored samples.
For example, **Peak** at −0.5 dBFS and **True Peak** at +0.2 dBTP are consistent:
no stored sample reaches full scale, but the reconstructed signal may exceed it.

The meter compares the sample peak with peaks it estimates between samples by interpolation.
How closely it checks depends on the file’s sample rate.

|      Source sample rate | Measurement rate | Example                                   |
| ----------------------: | ---------------: | ----------------------------------------- |
|            Below 96 kHz |               4× | 48 kHz becomes a 192 kHz measurement grid |
| 96 kHz to below 192 kHz |               2× | 96 kHz becomes a 192 kHz measurement grid |
|       192 kHz and above |               1× | The meter uses the stored samples alone   |

The grid and interpolation filter have finite resolution, so they can’t predict the exact output of every converter.

![The samples miss the top of this wave by 3 dB.](diagrams/true-peak.svg)

A true peak above 0 dBTP can distort in a converter or when the file is compressed to MP3 or AAC.

### Loudness

Why does one chorus jump out even after you’ve matched two songs at −16 LUFS?
Check **LUFS-S**. The loudest passage might measure −14 LUFS in one song and −10 LUFS in the other.
Matching integrated loudness doesn’t guarantee the songs will sound equally loud.

The graph tracks a moving three-second window, normally updated every 100 milliseconds (ms).
Missing history at the start counts as silence. **LUFS-S** reports the maximum, not the last point.
**LUFS-I** uses complete 400 ms blocks starting every 100 ms and excludes sufficiently quiet blocks.
A 200 ms hit can have a short-term reading but no integrated value.

#### From samples to loudness

The ITU-R BS.1770 measurement used for EBU R 128 starts with a filter called K-weighting.
It reduces deep bass and emphasizes higher frequencies.
AudioBatch then squares the filtered samples so positive and negative values don’t cancel each other out.
Here’s how the channels contribute to the loudness of one window:

$$E = \sum_i G_i \, z_i, \qquad L = -0.691 + 10 \log_{10}(E)$$

Each channel $i$ contributes its average squared sample value $z_i$ times its weight $G_i$.
The average is relative to full scale squared. The weights have no units.
The sum $\sum_i$ combines those contributions into $E$, a weighted mean-square value with no units.

| Channel                                                |    Weight |
| ------------------------------------------------------ | --------: |
| Front left, right and centre                           |    1 each |
| Surround left and right                                | 1.41 each |
| Low-frequency effects in a standard six-channel layout |         0 |
| Mono                                                   |         2 |

Why does mono count twice? It’s like sending the same signal to both stereo channels.
That gives a reading about 3.01 loudness units (LU) higher than counting the mono signal just once.

The second formula converts $E$ to loudness $L$ in LUFS.
The base-ten logarithm $\log_{10}$ takes $E$ as its input.
The factor is 10 rather than 20 because the samples are already squared.
The −0.691 calibration offset sets the loudness scale. Zero energy has no finite loudness.

#### Which blocks count?

A long silent intro shouldn’t make a song measure much quieter. Two thresholds, called gates, decide which blocks count.

1. AudioBatch averages the energies of blocks at or above −70 LUFS,
   then converts that average to a preliminary loudness $L_1$ in LUFS.
   It averages energy, not the LUFS readings themselves.
2. The relative gate sits 10 LU below that reading. LU measures a difference, not an absolute level.
   Blocks must pass both gates. If the preliminary reading is −20 LUFS, the stricter gate is −30 LUFS.
   A block at −31 LUFS drops out, but one at −29 LUFS counts.
3. AudioBatch averages the remaining energies and converts the result to loudness once more.
   If no blocks qualify, there’s no integrated reading.

$$H = \max(-70, L_1 - 10), \qquad L_I = -0.691 + 10 \log_{10}\left(\frac{\sum_{L_j \geq H} E_j}{N}\right)$$

The higher of the two thresholds ($\max$) becomes the gate $H$ in LUFS.
For each block $j$, the loudness $L_j$ in LUFS decides whether its unitless weighted energy $E_j$ counts.
A block right on the threshold counts too ($L_j \geq H$).
The total energy of those blocks divided by their number $N$ gives the average.
The same base-ten conversion and calibration as for a single block give the integrated loudness $L_I$ in LUFS.

### Statistics

#### Peak and average levels

How far above the rest of the track does the highest peak sit?
Suppose the true peak is −1 dBTP, integrated loudness is −15 LUFS and maximum short-term loudness is −10 LUFS.

- Compared with the whole track, the peak-to-loudness ratio (PLR) is 14 dB.
- Compared with the loudest three seconds, the peak-to-short-term ratio (PSR) is 9 dB.

The peak can occur outside the loudest passage. Neither number tells you whether someone used a limiter.

$$\mathrm{PLR} = P_T - L_I, \qquad \mathrm{PSR} = P_T - L_S$$

Both comparisons start with the whole-file true peak $P_T$ in dBTP.
The subscripts tell you which loudness reading to subtract: integrated $L_I$ or maximum short-term $L_S$, both in LUFS.
The difference is in dB. Without the corresponding loudness reading, the ratio is undefined.

$$\mathrm{Crest} = 20 \log_{10} \frac{|a|_{\max}}{\mathrm{RMS}}$$

**Crest** compares the largest absolute sample value $|a|_{\max}$ with the root mean square ($\mathrm{RMS}$) level.
Unlike loudness, RMS includes silence and DC and gives every sample across all channels equal weight.
It’s the nonnegative square root of the average of the squared samples.
The two amplitudes have the same units, so their ratio has none.
As with other amplitude ratios, 20 times the base-ten logarithm gives the crest factor in dB.
For a peak of 0.8 and an RMS of 0.2 relative to full scale, the ratio is 4 and the crest factor is about 12.04 dB.
For digital silence both values are zero, so the ratio is undefined.

#### Offset, overloads and stereo correlation

**DC** shows how far the most offset channel sits from zero on average.
AudioBatch averages each channel with the signs intact, then takes the largest magnitude.
If the averages are −0.01 and +0.004 relative to full scale, the table shows 1%, not an average of the two channels.

**Clips** counts individual samples, not separate incidents.
One stereo frame at full scale on both sides adds two to the count.

**Corr** compares simultaneous changes in the left and right channels after removing their means:

$$
\rho = \frac{\sum_n (L_n - \bar{L})(R_n - \bar{R})}
{\sqrt{\sum_n (L_n - \bar{L})^2 \, \sum_n (R_n - \bar{R})^2}}
$$

The correlation coefficient $\rho$ (rho) tells you how closely the two channels move together. It has no units.
At frame $n$, $L_n$ and $R_n$ are the left and right samples as fractions of full scale, not loudness readings.
The bars in $\bar{L}$ and $\bar{R}$ mark each channel’s average.

Each pair of parentheses shows how far a sample is above or below its own channel’s average.
When both samples are above their averages, or both below, multiplying those differences gives a positive number.
When they’re on opposite sides, the product is negative.
The top of the fraction adds up those products over all frames ($\sum_n$).

The bottom accounts for differences in level, so turning one side down a little doesn’t weaken the correlation.
Each channel has its own sum of squared differences.
The square root of the product of those two sums gives the nonnegative denominator.

- Identical varying channels give +1. Reverse the polarity of one and you get −1.
  At equal levels they’ll cancel completely when you sum them to mono.
- Near zero means there’s little linear relationship at zero delay. The signals aren’t necessarily independent.
- A constant channel makes the denominator zero, so AudioBatch omits **Corr**.
  It also omits the reading for more than two channels. Mono reads +1 by convention.

### The gain of normalizing

AudioBatch applies the same gain in dB to every sample, then rounds the result to the available output bit depth.

$$g_{\mathrm{peak}} = T_P - P_S, \qquad g_{\mathrm{loudness}} = \min(T_L - L_I, C - P_T)$$

**Peak** asks how far the measured sample peak $P_S$ is from your target $T_P$, both in dBFS.
The target minus the measurement gives the gain $g_{\mathrm{peak}}$ in dB. True peak doesn’t limit it.

**Loudness** compares two possible gains:

- How much would bring the integrated loudness $L_I$ to your target $T_L$, both in LUFS?
  Each 1 LU difference calls for 1 dB of gain as long as the same blocks pass the gates.
- How much room is there between the measured true peak $P_T$ in dBTP and the ceiling $C$ of −0.3 dBTP?
  AudioBatch uses at least the sample peak magnitude for the true peak.

The smaller gain ($\min$) becomes $g_{\mathrm{loudness}}$ in dB, even if that means turning the file down.

For instance, a file already at the requested loudness but peaking at +0.7 dBTP gets −1 dB, not 0 dB.
Its loudness should fall about 1 LU. The absolute loudness gate can change which blocks count after gain,
and output rounding can alter peaks slightly. Check the measured result for a strict delivery limit.

### Estimates with gain

A peak estimate adds your gain in dB to the source reading in dBFS or dBTP.
Loudness is trickier: what happens if the boost pushes samples past full scale?

AudioBatch tries the gain on a separate copy of the decoded samples.
It sets any sample below −1 to −1 and any sample above +1 to +1, where ±1 represents full scale.
This is **hard clipping**. AudioBatch measures loudness again, including the gates,
and uses the highest short-term reading for the **LUFS-S** estimate.
It doesn’t edit the file or insert a limiter in your chain.

For **LUFS-I** only, gains from 0 through +6 dB also include a correction based on measurements of one limiter preset:

$$d = \max(0, L_I + g - L_C), \qquad L_{\mathrm{limiter}} \approx L_C - 0.3 - 1.348 \, d^{0.704}$$

Imagine turning up a track by $g$ dB.
At 1 LU per decibel, you’d expect the original integrated loudness $L_I$ to rise by that many loudness units.
The hard-clipped copy may measure less than that.
The gap between the expected reading and the clipped reading $L_C$ (both in LUFS) is the loss $d$ in LU.
The $\max$ keeps that loss at zero if the clipped reading is higher than expected.

The $\approx$ is a reminder that $L_{\mathrm{limiter}}$ is an estimate in LUFS, not a measurement of your limiter.
It starts from $L_C$ and subtracts the preset’s 0.3 LU offset and an extra reduction that grows with the loss.
That reduction, in LU, is 1.348 times the numerical loss in LU raised to the power 0.704.
The fitted coefficients shown here are rounded.

For example, starting at −12 LUFS with +3 dB gain gives a nominal −9 LUFS.
If hard clipping measures −10 LUFS, the loss is 1 LU and the estimate is about −11.65 LUFS.
The fit used 24 measurements of four music tracks from −13.33 to −8.68 LUFS.
Other material or limiter settings can behave differently.
Outside the 0 to +6 dB range, the integrated estimate uses hard clipping alone.

### Spectrogram

AudioBatch shows the whole **file** from left to right.
For mono and stereo files, it examines 4096 samples per channel at a time and moves forward 1024 samples each time.
The windows overlap, so a single short hit can show up in several of them.

| File sample rate | Sound in each window | Time between window starts |
| ---------------: | -------------------: | -------------------------: |
|         44.1 kHz |              92.9 ms |                    23.2 ms |
|           48 kHz |              85.3 ms |                    21.3 ms |

At 44.1 kHz, each step of about 23 ms still includes about 93 ms of sound.
These times describe the file analysis, not how often a live display refreshes.

**ImageControl** uses six window lengths for its live spatial spectrogram.
At 48 kHz they range from about 683 ms for bass to 21 ms for treble.
Bass can appear later than treble on that display without any delay in the sound.

AudioBatch uses a Hann window to taper the edges of each section before measuring its frequencies.
For stereo, it averages the power in the two channels so opposite polarities don’t cancel.
For long files, it groups windows into at most 4096 columns and keeps the highest power in each frequency row per column.
A bright spot can therefore represent a sound much shorter than the width of its column.

The 512 rows run from 0 Hz to half the sample rate (24 kHz for a 48 kHz file).
Equal spacing on the mel scale gives low frequencies more room per hertz than high frequencies.

$$m = 2595 \log_{10} \left( 1 + \frac{f}{700 \, \mathrm{Hz}} \right)$$

Frequency $f$ tells you how many cycles occur per second, in hertz (Hz).
The mel value $m$ tells you where that frequency sits on the vertical scale.
The formula compares $f$ with 700 Hz, so the ratio has no units.
Adding 1 puts 0 Hz at 0 mels. The base-ten logarithm and the scale factor of 2595 mels set the spacing.
For example, 1000 Hz maps to about 1000 mels, but 2000 Hz maps to only about 1521 mels.
That’s why the first 1000 Hz takes up more space than the next 1000 Hz.
