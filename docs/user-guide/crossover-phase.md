To compare the two **Phase** settings, choose a sound with a clear start and a little silence before it.
Try **Minimum** and **Linear** in **Settings**. Let the sound fade out and back in after each switch,
then replay the same section. Listen for when the sound arrives and how cleanly it starts.

| What you're doing                            | Try first        | Why                                                                                                                                  |
| -------------------------------------------- | ---------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| Recording or playing live                    | **Minimum**      | You hear each note as you play it, without an extra delay from the plugin.                                                           |
| Mixing or mastering                          | **Linear**       | It delays the bass and treble by the same amount, so their timing stays intact.                                                      |
| Mixing the processed track with the original | **Linear**       | With delay compensation on, the two copies line up. If the bass sounds thinner together than apart, check that setting in your host. |
| Shaping sharp attacks                        | **Compare both** | Turn one band down and listen just before the hit. If you hear a faint swell there, try Minimum.                                     |

**Minimum** doesn't need to look ahead. It can shift the timing of some frequencies more than others,
especially near the point where two bands meet. You may not notice this until you mix in an unprocessed copy.
Both modes can leave a faint sound after a hit. Only Linear can also produce one before it, called **pre-ringing**.

![The same hit with the bass below 200 Hz turned down by 12 dB. Look just to the left of the main peak to see pre-ringing.](diagrams/ringing.svg)

### Linear phase latency

**Linear** delays the whole signal by the same amount, including when you use the plugin's **Bypass** button.
The table shows the delay the plugin reports to your host. It doesn't include your audio interface or other effects.

| Sample rate (kHz) | Delay (samples) | Delay (ms) |
| ----------------: | --------------: | ---------: |
|              44.1 |            4352 |      98.68 |
|                48 |            4352 |      90.67 |
|              88.2 |            8448 |      95.78 |
|                96 |            8448 |      88.00 |

Your host can line up the tracks during playback, but it can't compensate for the wait while you're monitoring live.
Choose **Minimum** for live input. It adds 0 samples (0 ms) at all four rates.

### How much should neighbouring bands overlap?

A crossover doesn't cut the sound in two at a single frequency.
If you set it to 100 Hz and solo the low band, you'll still hear some notes above 100 Hz.
**Slope** controls how quickly those higher notes fade out of the low band.

Start with **24 dB/oct** in Minimum mode. If narrowing the low band also narrows too much of the range above it,
try **48 dB/oct**. Solo the low band to hear the difference, then clear Solo and listen to the whole mix.
A steeper slope separates the bands more sharply but also shifts phase more near the crossover.
In **Linear** mode, **Slope** has no effect. To keep more of the sound above the split out of the low band,
move the crossover down instead.

One octave up means twice the frequency.
Well above a 100 Hz crossover,
the low band passes a 400 Hz tone about 24 dB more quietly than an equally loud 200 Hz tone at **24 dB/oct**.
At **48 dB/oct** the difference is about 48 dB. The high band works the other way as you go down in pitch.
Those numbers describe each band on its own. They don't mean the whole mix gets quieter.

See [Crossover design](#crossover-design) for the curves and calculations.
