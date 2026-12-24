## Stereo, Mid/Side, and phase

### Mid and Side

Try playing a centred vocal through a stereo reverb. Listen to Mid alone, then Side alone.
The dry vocal may largely disappear in Side, but some of the room remains.
This separates **sums and differences**, not instruments. A hard-left guitar contributes to both.

At one instant let $L$ and $R$ be the signed left and right sample amplitudes.
Mid $M$ is their average and Side $S$ is half their difference:

$$M = (L + R)/2, \qquad S = (L - R)/2$$

Add and subtract those components to reconstruct the channels:

$$L = M + S, \qquad R = M - S$$

The factors of one half keep a dual-mono signal at its original amplitude in Mid.
For equal but opposite channels, Mid is zero and Side equals the left channel.
A mono downmix by averaging reproduces Mid. Playing just one speaker does not.

![Mid points up. Equal channels form a vertical trace. Channel differences spread the trace sideways.](diagrams/stereo-image.svg)

### Correlation

Correlation measures how closely the channels follow a straight-line relationship.
For a simple window of samples, subtract each channel's own mean first.
Call the resulting amplitudes $L_n$ and $R_n$, where $n$ is the sample index within the window.
The correlation coefficient $\rho$ (rho) is

$$\rho = \frac{\sum_n L_n R_n}{\sqrt{\sum_n L_n^2 \, \sum_n R_n^2}}$$

Each $\sum_n$ adds over the same samples. Squaring an amplitude gives a nonnegative value.
The square root in the denominator normalizes the sum of products so the result has no units.
The live meters weight recent samples more heavily.
See [Correlation and measured width](#correlation-and-measured-width).

| Reading    | What it means                                         | What to check                                                     |
| ---------- | ----------------------------------------------------- | ----------------------------------------------------------------- |
| +1         | The waveforms are proportional with the same polarity | They need not have the same level or sound centred                |
| Near zero  | Little net linear correlation                         | A quarter-cycle offset between two equal tones can also give zero |
| Below zero | The cross-products are negative on average            | Listen in mono for a loss of important material                   |
| −1         | The waveforms are proportional with opposite polarity | Only equal levels cancel completely in mono                       |

If either channel has no variation, the denominator is zero and correlation is undefined.
A meter fallback in silence is not evidence that the channels are unrelated.

![Examples at equal channel levels. A brief negative reading need not indicate a wiring error.](diagrams/correlation.svg)

### Width as a measurement

Measured width compares the levels of Side and Mid, not the positions of sound sources.
Let $\sigma_S$ and $\sigma_M$ be the root mean square (RMS) amplitudes of Side and Mid after removing their means.
RMS is the square root of the average squared amplitude. For nonzero Mid,

$$\mathrm{width} = \frac{\sigma_S}{\sigma_M}$$

The ratio is zero for identical varying channels. A signal playing only on the left gives 1,
as do two uncorrelated channels of equal RMS level. These can sound very different.
With Side but no Mid the ratio has no finite value. In silence the ratio is undefined.

### Polarity, phase and time

**Polarity inversion** changes the sign of every sample. It does not move a transient in time.
**Phase** describes position within a cycle. One cycle is 360°.
For a single sine wave, inversion sounds the same as delaying it by half a cycle in steady state.
That is not generally true of music.
For example, a 1 ms delay is half a cycle at 500 Hz but a full cycle at 1 kHz.
Mixing that delayed copy with the original cancels the first tone and reinforces the second.
Repeated peaks and dips like these form a comb filter.

### Channel switches in a band

**Swap L/R** exchanges the two channels.
**Invert Left** and **Invert Right** then change the signs of the channels at their new positions.
These operations happen before the band's gains, Width and Recover.
The table shows settled settings. A minus sign means reversed polarity.

| Switches              | Left, right after switching | Mid, Side after switching |
| --------------------- | --------------------------- | ------------------------- |
| None                  | $L,R$                       | $M,S$                     |
| Swap                  | $R,L$                       | $M,-S$                    |
| Invert Left           | $-L,R$                      | $-S,-M$                   |
| Invert Right          | $L,-R$                      | $S,M$                     |
| Invert both           | $-L,-R$                     | $-M,-S$                   |
| Swap and invert left  | $-R,L$                      | $S,-M$                    |
| Swap and invert right | $R,-L$                      | $-S,M$                    |
| Swap and invert both  | $-R,-L$                     | $-M,S$                    |

A single inversion exchanges the roles of Mid and Side. That can bring back a cancelled bass line,
but can also move a centred kick entirely into Side. Listen to both before and after folding to mono.
The switches glide over 20 ms rather than jumping between sample values.
During an inversion the affected channel passes briefly through zero.
Adjacent bands overlap, so inverting both channels of just one band can create a dip near a crossover.
