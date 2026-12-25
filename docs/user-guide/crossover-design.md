A crossover has two jobs. It separates frequencies so you can process each band independently,
then lets the bands add back together without a dip or a boost at the split.
The tricky part is the overlap. Both bands carry some of the same sound there,
so the result depends on how their waves line up as well as how loud each one is.

### How the bands fit back together

Consider a two-way split at 500 Hz in **Minimum** mode.
Each band carries half the amplitude of a 500 Hz tone, about 6 dB below the original.
The two halves rise and fall together, so their peaks add up to the original level.
Reversing the polarity of one band turns its peaks into dips. The same two halves now cancel at 500 Hz.

With all bands at their original levels and polarity, the filters together keep each frequency at its original level,
apart from rounding. That doesn't mean the waveform stays the same.
The first graph shows how far the combined signal shifts within each cycle once you account for the common delay.
The second shows how much of each frequency you hear in the low band alone.

![At a 500 Hz split, Minimum changes the timing of some frequencies more than others. Linear keeps their relative timing.](diagrams/crossover-phase.svg)

![Follow the lines to the right of 500 Hz. The steeper the line, the less treble you hear in the low band.](diagrams/crossover-slopes.svg)

### Linear-phase crossovers

**Linear** delays every frequency by the same amount. That makes it possible to build a pair of bands by subtraction:
filter out the highs to get the low band, then subtract that band from a delayed copy of the input to get the highs.
Whatever the low band leaves out goes into the high band, so the two always add back to the delayed input
before any band processing.

The design sets the width of the transition in octaves rather than using the **Slope** setting.
The low band fades out across roughly one octave. At a 500 Hz crossover, the intended fade starts near 354 Hz,
reaches half amplitude at 500 Hz and ends near 707 Hz. Real filters have a limited number of samples to work with,
so the curve is an approximation, especially in the lowest bass.

Here's how to find a point on that curve. Compare the tone's frequency $f$ with the crossover frequency $f_c$,
both in Hz. The base-two logarithm $\log_2$ turns their ratio into a distance $u$ in octaves.
Doubling the frequency adds one octave. Halving it subtracts one.
Between half an octave below the split and half an octave above it, the target fraction of amplitude $A$ is

$$u=\log_2(f/f_c), \qquad A(u)=\frac{1-\sin(\pi u)}{2}$$

The sine function $\sin$ rounds off the ends of the fade.
Its angle is in radians, with $\pi$ (about 3.1416) in half a turn.
At the split, $u=0$ and the sine is zero, leaving half the amplitude.
Below the fade ($u\leq-0.5$), the low band keeps the whole signal, including a constant offset at 0 Hz.
Above it ($u\geq0.5$), the target is silence. Use the logarithm only for positive frequencies.

**Building four bands.** Each low-pass filter keeps the sound below its own crossover.
Number the three filtered signals $F_1$, $F_2$ and $F_3$ from the lowest crossover to the highest.
The second already contains the bass from the first. Subtract the first to leave just the low mids.
The same idea gives all four bands $B_1$ to $B_4$, using a copy of the input $x_d$ delayed to match the filters:

$$B_1=F_1, \quad B_2=F_2-F_1, \quad B_3=F_3-F_2, \quad B_4=x_d-F_3$$

Add the bands back together and every filtered signal appears once with a plus sign and once with a minus sign.
Only the delayed input remains.
With fewer bands, the top band is the delayed input minus the last low-pass signal in use.

The graph shows four bands split at 100 Hz, 500 Hz and 5 kHz, from $B_1$ (Low) to $B_4$ (High).
At each split, the two neighbours pass half the amplitude each.

![As one band fades out, the next fades in. Their amplitudes add up to one at every frequency.](diagrams/linear-bands.svg)

**Where the delay comes from.** The filter gives equal weight to samples equally far before and after its centre.
That symmetry keeps the delay the same at every frequency.
To calculate the output for the centre sample, the plugin has to wait for the second half of the samples to arrive.
For $N$ weights, also called taps, the middle sits $(N-1)/2$ samples from the start.
Processing in blocks adds another $P$ samples.
Divide the total by the sample rate $f_s$ in Hz for the delay $T$ in seconds:

$$T=\frac{(N-1)/2+P}{f_s}$$

At 48 kHz, 8193 taps put the middle at 4096 samples. Add a 256-sample processing block and you get 4352 samples,
or about 90.7 ms. The filter grows in steps at higher sample rates.

### Minimum-phase crossovers

**Minimum** uses only the current sample and earlier ones, so it can produce output without waiting for future audio.
The trade-off is that different frequencies shift by different amounts within their cycles.
The key to a smooth crossover is keeping the two bands in step with each other,
even where both have shifted relative to the input.

A **Linkwitz–Riley** crossover sends the same sound down two paths.
One keeps the lows, the other the highs. Each path runs through its own Butterworth filter twice.
At each frequency, the two paths have the same phase. A steeper **Slope** narrows the overlap
and changes how far both paths shift in phase, but each still carries half the amplitude at the split.

To calculate how each path treats a tone, use its frequency $f$,
the crossover $f_c$ and the sample rate $f_s$, all in Hz.
Both frequencies must be above zero and below half the sample rate.
The tangent function $\tan$ converts them to the scale the digital filter uses.
The ratio equals one at the split. Multiplying it by the imaginary unit $j$, where $j^2=-1$, gives $s$:

$$s=j\,\frac{\tan(\pi f/f_s)}{\tan(\pi f_c/f_s)}$$

For **24 dB/oct**, the low-pass response $H_L$ and high-pass response $H_H$ share the same term $D$.
Each response is a complex number. Its magnitude tells you how much of the tone gets through,
and its angle tells you how far the wave shifts in its cycle.

$$D=s^2+\sqrt{2}\,s+1, \qquad H_L=1/D^2, \qquad H_H=s^4/D^2$$

At the split, both paths pass half the amplitude (−6.02 dB). Together they keep the level but shift phase by 180°.
At **48 dB/oct** each Butterworth filter is fourth order instead of second order.
The levels at the split are the same, but the phase shift reaches 360° there when counted continuously from 0 Hz.
That's a full turn at this frequency, not a full turn at every frequency.

Each further crossover splits the upper band again. The lower bands pass through a matching **allpass** filter.
It changes their phase without changing their levels, so they still line up when the bands rejoin.
