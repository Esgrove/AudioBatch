### Choosing a phase mode

Change **Phase** between takes. The plugin fades out and back in when it switches paths.
Compare the same passage at the same level, with the host's delay compensation on.

| Situation                 | Start with   | What to listen for                                                                              |
| ------------------------- | ------------ | ----------------------------------------------------------------------------------------------- |
| Recording or playing live | **Minimum**  | No added processing latency                                                                     |
| Mixing or mastering       | **Linear**   | Check sharp attacks for a faint sound before the hit                                            |
| Mixing with a dry copy    | **Linear**   | Check alignment. Minimum can cause cancellations even with neutral band gains                   |
| Drums or a low crossover  | Compare both | Listen for ringing around the attack, especially with very different settings in adjacent bands |

**Linear** delays all frequencies equally.
The host can align playback but cannot remove the delay you hear while playing.
The delay is about 91 ms at 48 kHz, even in plugin bypass.
**Minimum** needs no lookahead. It can ring after a hit, but not before it.
Start with **Slope: 24 dB/oct**. Try **48 dB/oct** for less overlap, at the cost of more phase rotation.
Slope does not change Linear.

![A low hit with the band below 200 Hz cut by 12 dB. Linear can ring before and after the hit, Minimum only after it.](diagrams/ringing.svg)

### How the bands recombine

With no band edits, the ordinary crossover paths sum to unit magnitude, apart from rounding.
That does not mean they preserve the waveform in both modes.
Changing the gain or polarity of just one band also changes how its overlap with its neighbours adds up.

![Phase of the sum at a 500 Hz crossover, with the common delay removed.](diagrams/crossover-phase.svg)

![Low-pass responses at 500 Hz. Linear targets a one-octave transition.](diagrams/crossover-slopes.svg)

### Linear-phase crossovers

For frequency $f$ and crossover $f_c$, both positive and in Hz, let $u$ be the distance in octaves from the crossover.
The target low-pass amplitude $A$ falls from one to zero across the octave centred on the crossover.
Within that transition, from $u=-0.5$ to $u=0.5$,

$$u=\log_2(f/f_c), \qquad A(u)=\frac{1-\sin(\pi u)}{2}$$

The base-two logarithm $\log_2$ counts doublings of frequency. One octave below the crossover gives −1.
The sine function $\sin$ takes an angle in radians, with $\pi$ (about 3.1416) radians in a half cycle.
At the crossover the ratio is 1, so the logarithm and sine are zero and the target is half amplitude.
Below the transition, including DC, the target is one. Above it the target is zero.
The finite, windowed filter only approximates this shape, particularly at low frequencies.
For four bands, let $F_1,F_2,F_3$ be the low-pass outputs in ascending crossover order,
$x_d$ the input delayed to match them, and $B_1$ through $B_4$ the band signals from low to high:

$$B_1=F_1, \quad B_2=F_2-F_1, \quad B_3=F_3-F_2, \quad B_4=x_d-F_3$$

The intermediate terms cancel when added.
With fewer bands, subtract the last active low-pass output from the delayed input for the top band.

For a filter of $N$ taps, partition size $P$ in samples and sample rate $f_s$ in Hz,
the latency $T$ in seconds is the filter's group delay plus one partition, divided by the sample rate:

$$T = \frac{(N-1)/2+P}{f_s}$$

At 48 kHz, 8193 taps and a 256-sample partition give 4352 samples, or about 90.7 ms.
The filter half-length increases in steps at higher sample rates.

### Minimum-phase crossovers

Each Linkwitz–Riley split cascades two identical Butterworth low-pass filters in one branch
and two matching high-pass filters in the other.
For frequency $f$ and cutoff $f_c$ between zero and half the sample rate $f_s$ (all in Hz),
$s$ is the normalized digital frequency variable and $j$ the imaginary unit:

$$s = j\,\frac{\tan(\pi f/f_s)}{\tan(\pi f_c/f_s)}$$

The tangent function $\tan$ maps each frequency to the filter's design scale.
The imaginary unit satisfies $j^2=-1$. Complex responses describe both amplitude and phase.
At 24 dB/oct, the complex low-pass and high-pass responses $H_L$ and $H_H$ use the common denominator $D$:

$$D=s^2+\sqrt{2}\,s+1, \qquad H_L=1/D^2, \qquad H_H=s^4/D^2$$

At 48 dB/oct each Butterworth filter is fourth order rather than second order.
In either case the two branches have matching phase and each has half amplitude (−6.02 dB) at the cutoff.
The sum has unit magnitude but rotates by 180° at the cutoff for 24 dB/oct,
or 360° for 48 dB/oct, counting continuously from DC.
Each further crossover splits the upper branch
and applies its matching allpass response to the lower bands to keep them aligned.

## Glossary

| Term              | Meaning                                                                                                               |
| ----------------- | --------------------------------------------------------------------------------------------------------------------- |
| Band              | A range of frequencies. Adjacent bands share part of their range near a crossover.                                    |
| Bin               | One frequency slot in a spectrum. A fast Fourier transform (FFT) computes many such slots together.                   |
| Complex conjugate | A spectrum value with the same magnitude and opposite phase. Multiplying by it compares phases by subtraction.        |
| dB                | Decibels express a ratio. A gain of 0 dB leaves the level unchanged.                                                  |
| dBFS              | Decibels relative to digital full scale, not the sound pressure at your ears.                                         |
| dB/oct            | Change in decibels per doubling of frequency. A filter's stated slope describes its roll-off away from the crossover. |
| DC                | The constant component of a signal, measured by its average over time.                                                |
| Headroom          | The level increase available before reaching a specified limit.                                                       |
| Hz                | Hertz, cycles per second. One kHz is 1000 Hz.                                                                         |
| Latency           | Processing delay, often reported to the host in samples. One millisecond (ms) is a thousandth of a second.            |
| Quadrature        | A quarter-cycle phase difference between corresponding frequency components.                                          |
| RMS               | Root mean square, a measure of typical signal amplitude rather than its highest peak.                                 |
| Unity             | An amplitude multiplier of 1, equivalent to 0 dB gain.                                                                |
