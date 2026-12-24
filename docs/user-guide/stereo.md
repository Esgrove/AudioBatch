## Stereo, Mid/Side, and phase

### Mid and Side

Picture a singer in the centre of a room. Both microphones pick up the voice, but the echoes reach them differently.
If you subtract one channel from the other, much of the direct voice disappears and you hear more of the room.
That's the idea behind **Side**. **Mid** is what you hear when you average the two channels, as the Mono button does.
Neither control isolates an instrument. A guitar playing only on the left contributes to both Mid and Side.

At any instant, $L$ and $R$ are the left and right sample values. Mid $M$ is their average.
Side $S$ is half the difference, with the right channel subtracted from the left:

$$M = (L + R)/2, \qquad S = (L - R)/2$$

Why divide by two? If both microphones give you the same sample, averaging keeps its original level in Mid.
If the samples are equal and opposite, they cancel in Mid and the whole left sample comes through in Side.
Add Side back to Mid for the left speaker and subtract it for the right:

$$L = M + S, \qquad R = M - S$$

That's why listening to the left speaker alone isn't a mono check. You still hear Side there.

![Mid points up. When the channels match, the trace is vertical. Differences spread it sideways.](diagrams/stereo-image.svg)

### Correlation

Do the left and right waveforms tend to rise and fall together? That's what the correlation meter tells you.
If it spends much of a chorus below zero, press **Mono**. Listen for a backing vocal that fades away
or a bass line that loses some notes. A brief dip on a wide cymbal hit may sound just fine.

| Reading | What's happening                                          | What to listen for                                                                                       |
| ------- | --------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| +1      | Both channels follow the same shape.                      | One can still be louder, so the sound may sit off centre.                                                |
| Near 0  | There's no consistent tendency to move together or apart. | Two different performances can give this reading, but so can two copies of a tone a quarter cycle apart. |
| Below 0 | The channels tend to move in opposite directions.         | Compare stereo with mono. Which sounds get weaker?                                                       |
| −1      | One waveform is an upside-down copy of the other.         | They cancel completely in mono only if their levels match.                                               |

![Four examples with equally loud channels. The wider the trace spreads sideways, the more sound you stand to lose in mono.](diagrams/correlation.svg)

For a simple calculation, take a short stretch of audio and subtract each channel's average from its samples.
Call the resulting values $L_n$ and $R_n$, where $n$ tells you which pair of samples you're looking at.
Their product is positive when both move to the same side of their averages and negative when they move apart.
The correlation score $\rho$ (rho) compares the total of those products with the levels of the two channels:

$$\rho = \frac{\sum_n L_n R_n}{\sqrt{\sum_n L_n^2 \, \sum_n R_n^2}}$$

Each $\sum_n$ adds up the values for the same stretch of audio.
On the bottom, square each channel's samples, add the squares separately for each channel,
then take the square root of the product of those two totals.
This keeps the score between −1 and +1 even if you turn one channel up.
If one channel is silent or constant, the bottom is zero and there's no meaningful score.

### Width as a measurement

**Width** on a control tells you how much to change Side.
The **Width meter** tells you how much Side you have compared with Mid.
For instance, if Side has half the amplitude of Mid, the meter reads 0.50 even with the control at 1.00.

The meter compares root mean square (RMS) levels. To find an RMS level, square the samples,
average those squares and take the square root. This counts both the peaks and the dips instead of letting them cancel.
Here $\sigma_S$ and $\sigma_M$ are the RMS levels of Side and Mid after subtracting their averages:

$$\mathrm{width} = \frac{\sigma_S}{\sigma_M}$$

Identical channels give zero width while sound is playing. A guitar only on the left gives 1,
but so do two equally loud, unrelated signals. You can't tell where the guitar sits from that number alone.
With Side but no Mid there's no finite ratio. With silence on both channels there's nothing to compare.

### Correlation and measured width

The live meters give recent audio more influence than older audio.
The weighting fades smoothly, with a time constant of 150 ms.
That means a sample from 150 ms ago carries about 37% as much weight as a new one.

The plugin can calculate both readings directly from left and right.
The variances $v_L$ and $v_R$ tell you how much each channel varies around its average.
Each is the average of the squared samples minus the square of their average.
The covariance $c$ tells you how they vary together.
It's the average of the left-right products minus the product of the channel averages.
The meters use these to find correlation $\rho$ and width $q$:

$$\rho=\frac{c}{\sqrt{v_L v_R}}, \qquad q=\sqrt{\frac{v_L+v_R-2c}{v_L+v_R+2c}}$$

Below very low levels, tiny changes would send the readings jumping around.
Both channels need to exceed −100 dBFS RMS for a correlation reading.
If Mid is at or below that threshold, width reads as infinite when Side is above it and is unavailable otherwise.

### Polarity, phase and time

**Inverting polarity** flips the waveform upside down. A peak becomes a dip at exactly the same instant.
**Phase** tells you where a repeating wave is in its cycle. A full cycle is 360°.
For a steady sine wave, delaying it by half a cycle gives the same result as flipping it upside down.
For music, the difference matters.

Take a sound with tones at 500 Hz and 1 kHz. Mix it with an equally loud copy delayed by 1 ms.
That's half a cycle at 500 Hz, so that tone disappears. At 1 kHz it's a whole cycle, so the tone gets stronger.
Across many frequencies you get a row of peaks and dips called **comb filtering**.
If two tracks sound fine alone but hollow together, check their timing as well as their polarity.

### Channel switches in a band

**Swap L/R** exchanges the channels first.
**Invert Left** and **Invert Right** then flip the waveform on the side you chose.
Try Swap with Invert Left: the left speaker now gets the original right channel upside down.

Read across a row to see what goes into the band's Mid, Side, Width and Recover controls.
The letters stand for the original left ($L$), right ($R$), Mid ($M$) and Side ($S$) samples.
A minus sign means the same sample with its polarity reversed.

| Switches              | Left | Right | Mid  | Side |
| --------------------- | :--: | :---: | :--: | :--: |
| None                  | $L$  |  $R$  | $M$  | $S$  |
| Swap                  | $R$  |  $L$  | $M$  | $-S$ |
| Invert Left           | $-L$ |  $R$  | $-S$ | $-M$ |
| Invert Right          | $L$  | $-R$  | $S$  | $M$  |
| Invert both           | $-L$ | $-R$  | $-M$ | $-S$ |
| Swap and invert left  | $-R$ |  $L$  | $S$  | $-M$ |
| Swap and invert right | $R$  | $-L$  | $-S$ | $M$  |
| Swap and invert both  | $-R$ | $-L$  | $-M$ | $S$  |

Flipping one channel trades Mid and Side. That can bring back a bass line that vanished in mono,
but it can also make a centred kick disappear. Check both with **Mono**, then listen to the full mix again.
Flipping both channels of just one band can weaken notes near a crossover where the bands overlap.

The table shows the result after the switch settles. To avoid an abrupt jump, the change takes 20 ms.
During an inversion the affected channel briefly passes through zero.
