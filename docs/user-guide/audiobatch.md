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
2. Wait for the levels or check **Status** for errors. AudioBatch remembers measurements until the file changes.
3. Click **LUFS-I** to compare whole tracks. A track at −12 LUFS measures louder than one at −18 LUFS.
   Sort by **True Peak** instead to find files with the least room for a boost.

Opening, measuring and playing files leave the audio untouched.

### Normalize files

1. Start with a copy of one file. Select it in the table.
2. Choose **Peak** for a sample ceiling or **Loudness** to match tracks, then set the target.
3. Press **Normalize**. The output is an AIFF file in the source folder, with the same base name.
4. Check **Status**, **Peak**, **True Peak** and **LUFS-I** on the result and listen to it.
   If it sounds right, select the remaining files and repeat. Cmd+A (Ctrl+A) selects all rows.

Each file gets its own gain. To preserve differences between songs, see [Normalize an album](#normalize-an-album).

### Render files through plugins

1. Scan for plugins from the **Plugins** menu.
2. Press Cmd+E (Ctrl+E) to open the plugin chain, and add plugins to it.
3. Turn **Preview Plugin Chain** on, and play a file to hear the result.
4. Press **Process** on one test copy.
   Listen to the end for cut-off effects and check for clipping before running the batch.

## The window

### Results table

Right-click the header, or open **Options** and **Columns**, to choose the columns.
Right-click a file for everything that you can do with it.

| Column                           | What it tells                                                                                             |
| -------------------------------- | --------------------------------------------------------------------------------------------------------- |
| **Peak**, **Peak L**, **Peak R** | Largest sample magnitude overall, on the left and on the right, in decibels relative to full scale (dBFS) |
| **True Peak**                    | Estimated maximum including peaks between samples, in decibels true peak (dBTP)                           |
| **LUFS-I**                       | Integrated loudness in loudness units relative to full scale (LUFS), for comparing tracks                 |
| **LUFS-S**                       | Highest short-term loudness in LUFS, for comparing loud passages                                          |
| **Gain**                         | Custom input level change in decibels (dB), not a change to the measured source                           |
| **PLR**                          | True peak minus integrated loudness, in dB                                                                |
| **PSR**                          | Whole-file true peak minus maximum short-term loudness, in dB                                             |
| **Crest**                        | Sample peak above the root mean square (RMS) level, in dB                                                 |
| **DC**                           | Largest absolute channel average, as a percentage of full scale                                           |
| **Clips**                        | Count of samples at or beyond either full-scale limit, summed across channels                             |
| **Corr**                         | Whole-file stereo correlation, from −1 to +1                                                              |

The last six statistics describe the source and are hidden by default.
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

Select one or more rows and move the gain slider between −12 and +12 dB.
AudioBatch remembers the setting for each file, changes the waveform and plays the preview at the new level.
The source audio stays unchanged. Return the slider to 0 dB to clear the custom gain.

Turn on **Show custom gain estimates** to see predictions in parentheses beside the measurements.
For example, adding 3 dB to a file peaking at −2 dBFS predicts +1 dBFS at the plugin input.
That warns of possible overload, even if the loudness estimate looks reasonable.
The [estimates](#estimates-with-gain) do not measure the plugin output.

- **Normalize** calculates a gain from the source measurements and your target, not from the slider.
- **Process** applies custom gain before the first plugin, instead of any requested pre-plugin normalization.
  To use the same normalization rule for every file, clear custom gain on the whole selection first.

## Normalizing

| Mode         | Target         | What it does                                                            |
| ------------ | -------------- | ----------------------------------------------------------------------- |
| **Peak**     | −12 to 0 dBFS  | Sets the sample peak. It does not constrain true peak or match loudness |
| **Loudness** | −24 to −6 LUFS | Aims for the integrated loudness target, subject to a −0.3 dBTP ceiling |

Both modes apply one constant gain to all channels of each file. Neither compresses the music or limits individual hits.

- **Leave space for mixing.** A drum loop peaking at −2 dBFS needs 4 dB of attenuation to reach −6 dBFS.
  Its quiet notes also drop by 4 dB. This cannot restore peaks that were clipped in the recording.
- **Match a playlist.** Two tracks at −20 LUFS each need a 6 dB boost to reach −14 LUFS.
  A track at −8 dBTP has room for it. One at −5 dBTP gets only 4.7 dB and should reach about −15.3 LUFS.
  Try a lower common target if you want both to match without changing their dynamics.

| Use                | A common target |
| ------------------ | --------------- |
| Streaming services | −14 LUFS        |
| Podcasts           | −16 LUFS        |
| European broadcast | −23 LUFS        |
| Room for mastering | Peak at −6 dBFS |

These are starting points, not delivery specifications.
Check the required loudness and true-peak limit separately. A service may require more headroom than −0.3 dBTP.
Measure the final delivery file, especially after resampling or lossy encoding.

Neither mode can normalize silence. **Loudness** also needs a measurable integrated value.
For a short sound with a peak but no **LUFS-I**, try **Peak** instead.
AudioBatch refuses a calculated boost above 40 dB rather than silently applying less.
For example, raising a peak from −50 to −6 dBFS would need 44 dB. Check the recording and its noise floor first.

## Plugin chains

The chain holds effects that run one after another.
You can reorder them, turn each one on and off, and open its window.

| Version      | Plugin formats                |
| ------------ | ----------------------------- |
| AudioBatch   | VST3, and Audio Unit on macOS |
| AudioBatchRs | VST3 and CLAP                 |

- **Presets** save the chain with all plugin settings. The two versions cannot read each other's presets.
- **Preview Plugin Chain** plays the file through the chain while you change it.
- **Compensate Preview Plugin Latency** keeps the sound in step with the waveform.
  Without it, playback starts at once with the delay of the plugins, and the playhead waits until the file is heard.
- **Normalize** beside Process applies the normalization gain before the first plugin.
  Custom gain takes precedence. If normalization fails, processing continues with unchanged input level and a notice.
  Plugins can change both peaks and loudness, so this target is not an output guarantee.

The output is a 16-bit AIFF file.
AudioBatch removes the latency of the plugins, keeps up to 20 seconds of reverb tail for each plugin,
and cuts silence below −96 dBFS from the end, but never makes the file shorter than the original.

> AudioBatch adds no dither and no gain after the chain.
> Put a limiter and a dither plugin at the end of the chain when the sound needs them.
> The result tells when samples were clipped.

If a filter changes the attack of drums or bass, compare its [phase settings](#filter-phase-in-a-chain).

## Files and formats

| Format               | AudioBatch | AudioBatchRs |
| -------------------- | ---------- | ------------ |
| WAV, AIFF, FLAC, MP3 | Yes        | Yes          |
| AAC, Apple Lossless  | On macOS   | Yes          |
| Ogg Vorbis, Opus     | Yes        | No           |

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

To keep a quiet interlude quieter than the next song, use the same gain throughout.
This sets album headroom, not an album LUFS target.

1. Sort by **True Peak**. If the highest reading is −3.5 dBTP, a shared boost of 2.5 dB leaves 1 dB of headroom.
2. Select the album and set the slider to +2.5 dB. Leave pre-plugin **Normalize** off.
3. **Process** needs an enabled plugin. Use a gain plugin set to 0 dB with no other processing.
   A compressor or limiter can change the balance between songs.
4. Test copies of the interlude and the loudest song first. Both peaks should rise by about 2.5 dB.
   Check the transition by ear. If you need to retain more than 16 bits, do not use this render path.

### Find damaged files

1. Show **Clips**, **DC** and **Corr**. Treat them as clues, not verdicts.
2. Sort by **Clips** and listen around yellow marks. A single full-scale sample need not be distorted.
   Conversely, turning down an already clipped recording can leave a count of zero.
3. For negative **Corr**, compare stereo and mono playback. Listen for voices or bass that disappear.
   A positive average can still hide cancellation in one passage.
4. Check large **DC** readings against the channel values. A sustained offset leaves less room on one side of the wave.
   A short asymmetric sound can also have a nonzero average, so listen before filtering.

### Compare a chain with the original

1. Select a file and play it.
2. Clear custom gain and turn **Preview Plugin Chain** on and off over the same passage.
3. Match the listening levels with the plugin output control so a boost alone does not sway the comparison.
4. Render a copy.
   Compare **LUFS-I**, **LUFS-S** and **True Peak** with the original,
   then listen for changes in attacks and tails.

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

| Option              | What it does                                                       |
| ------------------- | ------------------------------------------------------------------ |
| `-r`, `--recurse`   | Includes subfolders                                                |
| `-f`, `--refresh`   | Measures again instead of using remembered values                  |
| `-n`, `--normalize` | Normalizes the files                                               |
| `--peak`, `--lufs`  | Sets the target                                                    |
| `-F`, `--force`     | Replaces an existing output file                                   |
| `-D`, `--delete`    | Deletes the originals for good instead of moving them to the trash |
| `-j`, `--jobs`      | Sets how many files are handled at once                            |
| `-s`, `--sort`      | Sorts by `peak`, `lufs`, `name`, or `path`                         |
| `-S`, `--reverse`   | Reverses the order                                                 |
| `-o`, `--output`    | Prints a `table`, `csv`, or `json`                                 |

`audiobatch help process` and `audiobatch help list` show the options of those commands.
The exit code is 0 for success, 1 for wrong arguments, 2 when a file failed, and 130 after Ctrl-C.

## Settings

Audio Settings chooses the audio device, its sample rate, and its buffer size.
On Windows, playback needs an ASIO device.

| Setting                                   | What it does                                                                              |
| ----------------------------------------- | ----------------------------------------------------------------------------------------- |
| **Preview view**                          | Shows **Waveform**, **Spectrogram**, or both, **Both: side by side** or **Both: stacked** |
| **Preview plugin chain**                  | Plays files through the plugin chain                                                      |
| **Compensate plugin latency**             | Keeps the sound of the chain in step with the waveform                                    |
| **Continue playback when changing files** | Starts the next file that you select, if a file is playing                                |
| **Play from first cue point**             | Starts at the first Serato cue point when it is in the first half of the file             |
| **Serato waveform colours**               | Colours the waveform from the Serato tag                                                  |
| **Show loudness graph**                   | Draws the short-term loudness, within the limits that you set                             |
| **Show custom gain estimates**            | Shows the expected levels with the gain of a file                                         |

The **Options** menu has these too, and some more:

| Option                      | What it does                                                                                                                        |
| --------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| **Collapse Bottom Section** | Leaves one row of the preview, so the list gets more room                                                                           |
| **Overload indicators**     | Marks **Peak overloads** and **True-peak overloads** on the waveform. **Overload vertical lines** extends the marks over its height |
| **Show Album Artwork**      | Shows the cover beside the file name                                                                                                |
| **Columns**                 | Chooses the columns of the list                                                                                                     |
| **Output Device**           | Chooses the audio device                                                                                                            |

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
| Plugin chain                     | Cmd+E               | Ctrl+E               |
| Audio Settings                   | Cmd+P               | Ctrl+P               |
| Fold the bottom section          | Cmd+Shift+Space     | Ctrl+Shift+Space     |

## Troubleshooting

| Problem                                            | What to check                                                                                                                   |
| -------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| A file stays below the loudness target             | Check **True Peak**. If the ceiling constrained the gain, lower the common target or audition a limiter before rendering copies |
| A file already has the target and is skipped       | An AIFF file that needs no change is not written again                                                                          |
| Nothing plays on Windows                           | Choose an ASIO device in Audio Settings                                                                                         |
| Playback starts late with a chain                  | The plugins need their latency first. Turn **Compensate Preview Plugin Latency** off to start at once                           |
| A plugin is missing                                | Scan again. A plugin that crashed during a scan is on the blacklist                                                             |
| A processed file sounds different from the preview | Some plugins work differently in offline rendering                                                                              |
| The output exists already                          | Turn **Overwrite** on, or move the old file away                                                                                |
| The application closes with a plugin               | The plugin crashed. Remove it from the chain, and look for an update                                                            |

## How it works

### Decibels

A level in dBFS compares a sample with full scale. A gain in dB tells you how much to change it.
Samples at half full scale, positive or negative, measure about −6.02 dBFS.
Adding 6.02 dB nearly doubles their magnitude. It does not mean the sound seems twice as loud.

$$P = 20 \log_{10} |a|, \qquad b = a \times 10^{g/20}$$

- $a$ is the signed input sample as a fraction of full scale and $b$ is the output in the same units.
  The bars in $|a|$ take the magnitude, ignoring the sign. $P$ is its level in dBFS.
  The file peak uses the largest magnitude across all samples and channels.
- The equals sign gives the result of the calculation on its right.
  $\log_{10}$ asks what power of ten gives its argument. Multiply that logarithm by 20 for an amplitude ratio.
  Zero has no finite logarithm. Silence corresponds to negative infinity, not 0 dBFS.
- $g$ is gain in dB. The slash divides it by 20 and the raised expression is the exponent of ten.
  The resulting factor has no units. $\times$ multiplies the signed sample by it.
  At 0 dB the factor is 1. Negative gain reduces the magnitude without reversing polarity.

### True peak

The reconstructed waveform can crest between stored samples.
For example, **Peak** at −0.5 dBFS and **True Peak** at +0.2 dBTP are consistent:
no stored sample reaches full scale, but the reconstructed signal may exceed it.

The meter compares the sample peak with peaks estimated by interpolation.
Below 96 kHz it uses four times the source rate, from 96 to below 192 kHz twice the rate,
and at 192 kHz or above the samples alone.
At 48 kHz that means a 192 kHz grid. A finite grid and filter cannot predict the exact output of every converter.

![The samples miss the top of this wave by 3 dB.](diagrams/true-peak.svg)

A true peak above 0 dBTP can distort in a converter or when the file is compressed to MP3 or AAC.

### Loudness

Two songs can both read −16 LUFS integrated while their loudest passages measure −14 and −10 LUFS.
The second song may still stand out in the chorus. Equal LUFS does not guarantee equal perceived loudness.

The graph tracks a moving three-second window, normally updated every 100 milliseconds (ms).
Missing history at the start counts as silence. **LUFS-S** reports the maximum, not the last point.
**LUFS-I** uses complete 400 ms blocks starting every 100 ms and excludes sufficiently quiet blocks.
A 200 ms hit can have a short-term reading but no integrated value.

#### From samples to loudness

The ITU-R BS.1770 measurement used for EBU R 128 first applies a frequency filter called K-weighting.
It reduces deep bass and emphasizes higher frequencies.
Squaring the filtered samples prevents opposite signs cancelling.
For one window:

$$E = \sum_i G_i \, z_i, \qquad L = -0.691 + 10 \log_{10}(E)$$

- The subscript $i$ identifies a channel. $z_i$ is the average of its squared filtered samples,
  relative to full scale squared.
  $G_i$ is a unitless channel weight. Adjacent factors multiply, and $\sum_i$ adds the products over channels.
  $E$ is the resulting weighted mean-square value, a ratio with no units.
- Front left, right and centre each have weight 1. Surround left and right each have weight 1.41.
  The low-frequency effects channel has weight 0 in the standard six-channel layout.
  Mono has weight 2, like sending the same signal to both stereo channels.
  That gives about 3.01 loudness units (LU) more than counting the mono signal just once.
- $L$ is loudness in LUFS. Parentheses group the input to the base-ten logarithm $\log_{10}$.
  Multiply by 10 rather than 20 because the samples are already squared.
  The plus sign adds the signed calibration offset of −0.691. Zero energy has no finite loudness.

#### Which blocks count?

1. Keep blocks measuring at least −70 LUFS. Average their energies, then convert that average to loudness as above.
   Call this preliminary reading $L_1$ in LUFS. Do not average the LUFS readings themselves.
2. Set the relative gate 10 LU below that reading. LU measures a difference, not an absolute level.
   Keep blocks meeting both gates. For a preliminary reading of −20 LUFS, the stricter gate is −30 LUFS.
   A block at −31 LUFS drops out, but one at −29 LUFS counts.
3. Average the remaining energies and convert once more. With no qualifying blocks there is no integrated reading.

$$H = \max(-70, L_1 - 10), \qquad L_I = -0.691 + 10 \log_{10}\left(\frac{\sum_{L_j \geq H} E_j}{N}\right)$$

$H$ is the gate in LUFS. The minus between numbers subtracts 10 LU from $L_1$ and $\max$ takes the higher threshold.
The index $j$ identifies a block, $L_j$ its loudness in LUFS and $E_j$ its unitless weighted energy.
The condition $L_j \geq H$ means at or above the gate. The sum adds only those energies.
The fraction bar divides by $N$, the number of retained blocks.
$L_I$ is integrated loudness in LUFS, using the same base-ten conversion and calibration as a single block.

### Statistics

#### Peak and average levels

A file with a true peak of −1 dBTP, integrated loudness of −15 LUFS
and maximum short-term loudness of −10 LUFS has a peak-to-loudness ratio
(PLR) of 14 dB and a peak-to-short-term ratio (PSR) of 9 dB.
The peak and loudest passage need not coincide. Neither number tells you whether a limiter was used.

$$\mathrm{PLR} = P_T - L_I, \qquad \mathrm{PSR} = P_T - L_S$$

From the whole-file true peak $P_T$ in dBTP,
subtract the integrated loudness $L_I$ or maximum short-term loudness $L_S$ in LUFS.
The subscripts distinguish true peak, integrated and short-term readings. Both differences are reported in dB.
A missing loudness value leaves the corresponding ratio undefined.

$$\mathrm{Crest} = 20 \log_{10} \frac{|a|_{\max}}{\mathrm{RMS}}$$

**Crest** is the crest factor in dB. $|a|_{\max}$ is the largest absolute sample value.
For the root mean square ($\mathrm{RMS}$), square every unweighted sample across all channels,
average those squares and take the positive square root. Silence and DC are included.
The fraction divides two amplitudes in the same units. Multiply the base-ten logarithm of this ratio by 20.
For a peak of 0.8 and an RMS of 0.2 relative to full scale, the ratio is 4 and the crest factor is about 12.04 dB.
For digital silence both values are zero, so the ratio is undefined.

#### Offset, overloads and stereo correlation

**DC** uses the signed average of each channel before taking the largest magnitude.
Channel means of −0.01 and +0.004 relative to full scale give a table reading of 1%, not their average.
**Clips** counts individual samples, not events. A single stereo frame at full scale on both sides adds two.

**Corr** compares simultaneous changes in the left and right channels after removing their means:

$$
\rho = \frac{\sum_n (L_n - \bar{L})(R_n - \bar{R})}
{\sqrt{\sum_n (L_n - \bar{L})^2 \, \sum_n (R_n - \bar{R})^2}}
$$

- $\rho$ (rho) is the unitless correlation coefficient. Here $L_n$ and $R_n$ are left and right samples at frame $n$,
  not loudness readings. Both are fractions of full scale.
  The bars in $\bar{L}$ and $\bar{R}$ indicate channel averages.
- Subtract each average from its sample. Parentheses group these differences.
  Adjacent factors multiply and $\sum_n$ adds over all frames. The numerator is the sum of paired products.
- Below the division bar, the raised 2 squares each difference.
  Multiply the two sums of squares and take the nonnegative square root, indicated by the radical sign.
  This divides out the channel levels.

Identical varying channels give +1. Reversing one channel's polarity gives −1 and, at equal levels, silence when summed.
Near zero means little linear association at zero delay, not necessarily independent signals.
A constant channel makes the denominator zero.
AudioBatch omits stereo correlation in that case and for more than two channels.
It reports +1 for mono by convention.

### The gain of normalizing

The mode selects one gain in dB, applied to every sample before the output is rounded to its available bit depth.

$$g_{\mathrm{peak}} = T_P - P_S, \qquad g_{\mathrm{loudness}} = \min(T_L - L_I, C - P_T)$$

- For Peak gain $g_{\mathrm{peak}}$, subtract the measured sample peak $P_S$ from the peak target $T_P$, both in dBFS.
  No true-peak ceiling enters this calculation.
- For Loudness gain $g_{\mathrm{loudness}}$, subtract the integrated reading $L_I$ from the target $T_L$, both in LUFS.
  A difference of 1 LU calls for 1 dB of gain if the same blocks pass the gates.
- $C$ is the −0.3 dBTP ceiling. Subtract the measured true peak $P_T$ in dBTP, using at least the sample peak magnitude.
  $\min$ selects the smaller of the two gain changes, even when negative.

For instance, a file already at the requested loudness but peaking at +0.7 dBTP gets −1 dB, not 0 dB.
Its loudness should fall about 1 LU. The absolute loudness gate can change which blocks count after gain,
and output rounding can alter peaks slightly. Check the measured result for a strict delivery limit.

### Estimates with gain

Peak estimates simply add the gain in dB to the source readings. Loudness estimates use a different model.
AudioBatch applies the gain to a separate copy of the decoded samples
and clamps values below −1 or above +1 to the nearer limit.
This is hard clipping.
It measures loudness again, including the gates, and uses the resulting maximum for short-term loudness.
This calculation neither edits the file nor inserts a limiter in the chain.

For integrated loudness only, the model uses a correction fitted to one limiter preset for gains from 0 through +6 dB:

$$d = \max(0, L_I + g - L_C), \qquad L_{\mathrm{limiter}} \approx L_C - 0.3 - 1.348 \, d^{0.704}$$

- $L_I$ is the original integrated loudness and $L_C$ the hard-clipped integrated loudness, both in LUFS.
  Add the custom gain $g$ in dB to the source reading, treating each dB as a nominal 1 LU change.
  Subtract the clipped reading. $\max$ takes the larger of zero and that difference,
  giving a nonnegative loss $d$ in LU.
- $L_{\mathrm{limiter}}$ estimates integrated output in LUFS. $\approx$ means approximately equal.
  Raise the numerical loss in LU to the power 0.704, then multiply by 1.348 to obtain a correction in LU.
  Subtract both the 0.3 LU preset offset and this correction from the clipped reading.
  The fitted coefficients are rounded here.

For example, starting at −12 LUFS with +3 dB gain gives a nominal −9 LUFS.
If hard clipping measures −10 LUFS, the loss is 1 LU and the estimate is about −11.65 LUFS.
The fit used 24 measurements of four music tracks from −13.33 to −8.68 LUFS.
Other material or limiter settings can behave differently.
Outside the gain range the integrated estimate uses hard clipping alone.

### Spectrogram

For mono and stereo, each analysis window spans 4096 samples per channel and advances by 1024 samples.
At 44.1 kHz that is about 93 ms of sound every 23 ms, not 23 ms of independent detail.
The Hann window tapers the edges before the frequency analysis.
Stereo powers are averaged, so opposite polarities do not cancel.
Long files combine windows into at most 4096 columns, retaining maxima.
A bright spot need not last the width of its column.

The 512 frequency rows cover zero to half the sample rate, spaced equally on the mel scale.
This gives low frequencies more space per hertz than high ones.

$$m = 2595 \log_{10} \left( 1 + \frac{f}{700 \, \mathrm{Hz}} \right)$$

$f$ is frequency in hertz (Hz, cycles per second) and $m$ is the corresponding position in mels.
Divide by the reference frequency of 700 Hz to cancel the units, add 1 inside the parentheses,
take the base-ten logarithm and multiply by the scale factor of 2595 mels.
For example, 1000 Hz maps to about 1000 mels, but 2000 Hz maps to about 1521 mels.

### Filter phase in a chain

Many equalizers, crossovers, and imaging plugins offer linear and minimum phase.
Delay compensation aligns the render with the source but cannot undo changes to the shape of a hit.

| Situation                                  | Phase        | Why                                                                |
| ------------------------------------------ | ------------ | ------------------------------------------------------------------ |
| Finished stereo files                      | Linear       | Preserves relative timing across frequencies after delay compensation                                |
| Large boosts or cuts in the bass           | Minimum      | The ringing before a hit is longest there with linear phase        |
| Drums and other sharp hits                 | Compare both | Listen for ringing before the hit with linear phase and after it with minimum phase |
| Files that will be mixed with the original | Linear       | Check the sum for cancellations caused by timing or phase differences              |

![A short low hit through a crossover in both modes.](diagrams/ringing.svg)
