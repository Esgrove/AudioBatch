A good way to choose **Phase** is to loop a kick drum with a little silence before each hit.
Open **Settings** and try **Minimum** and **Linear**. Switch between takes, as the sound fades out and back in.
Listen for when the kick arrives and how cleanly it starts.

| What you're doing                            | Try first        | Why                                                                                                                                  |
| -------------------------------------------- | ---------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| Recording or playing live                    | **Minimum**      | You hear each note as you play it, without an extra delay from the plugin.                                                           |
| Mixing or mastering                          | **Linear**       | It delays the bass and treble by the same amount, so their timing stays intact.                                                      |
| Mixing the processed track with the original | **Linear**       | With delay compensation on, the two copies line up. If the bass sounds thinner together than apart, check that setting in your host. |
| Shaping drums or bass                        | **Compare both** | Turn one band down and listen just before the hit. If you hear a faint swell there, try Minimum.                                     |

**Linear** needs about 91 ms of audio at 48 kHz, even when you press the plugin's Bypass button.
Your recording software can line up the other tracks during playback. It can't play a note you haven't played yet.
That's why a mix can sound in time on playback but feel late while you're recording.

**Minimum** doesn't need to look ahead. It can shift the timing of some frequencies more than others,
especially near the point where two bands meet. You may not notice this until you mix in an unprocessed copy.
Both modes can leave a faint sound after a hit. Only Linear can also produce one before it, called **pre-ringing**.

![The same hit with the bass below 200 Hz turned down by 12 dB. Look just to the left of the main peak to see pre-ringing.](diagrams/ringing.svg)

### How much should neighbouring bands overlap?

A crossover doesn't cut the sound in two at a single frequency.
If you set it to 100 Hz and solo the low band, you'll still hear some notes above 100 Hz.
**Slope** controls how quickly those higher notes fade out of the low band.

Start with **24 dB/oct** in Minimum mode. If narrowing the bass also narrows too much of the guitar, try **48 dB/oct**.
Solo the bass to hear which parts of the guitar still come through, then clear Solo and listen to the whole mix.
A steeper slope separates the bands more sharply but also shifts phase more near the crossover.
**Slope** doesn't change Linear mode.

One octave up means twice the frequency.
Well above a 100 Hz crossover,
the low band passes a 400 Hz tone about 24 dB more quietly than an equally loud 200 Hz tone at **24 dB/oct**.
At **48 dB/oct** the difference is about 48 dB. The high band works the other way as you go down in pitch.
Those numbers describe each band on its own. They don't mean the whole mix gets quieter.

See [Crossover design](#crossover-design) for the curves and calculations.
