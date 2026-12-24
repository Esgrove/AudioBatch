## Width and Recover

### What doubling Side means

Try a passage with a centred voice and a wide room sound. Leave Recover off, the gains at 0 dB and Pan centred.
Lower Width to 0.50. The difference between the channels halves, but the average stays the same.
The voice may seem closer as the room recedes. At 2.00 each Side sample doubles in amplitude.
That does **not** mean twice the perceived width or twice the track loudness.
If the channels are identical after the polarity switches, there is no difference to amplify.

| Width | Side amplitude relative to input | Equivalent Side gain |
| ----- | -------------------------------- | -------------------- |
| 0.00  | 0%                               | Off                  |
| 0.25  | 25%                              | −12.04 dB            |
| 0.50  | 50%                              | −6.02 dB             |
| 1.00  | 100%                             | 0 dB                 |
| 1.25  | 125%                             | +1.94 dB             |
| 1.50  | 150%                             | +3.52 dB             |
| 2.00  | 200%                             | +6.02 dB             |

For a positive amplitude multiplier $w$, the change in decibels is $20\log_{10}(w)$.
The logarithm asks what power of ten gives $w$.
Doubling amplitude quadruples mean square, a power ratio of four, not a loudness prediction.
Zero has no finite logarithm. The control silences Side at zero.

For example, take a left sample of 0.8 and a right sample of 0.4, relative to full scale.
Their average is 0.6 and their half-difference is 0.2.
Add the scaled half-difference to the average for left, and subtract it for right:

| Width | Mid | Side after Width | Left output | Right output |
| ----- | --- | ---------------- | ----------- | ------------ |
| 0.00  | 0.6 | 0.0              | 0.6         | 0.6          |
| 0.50  | 0.6 | 0.1              | 0.7         | 0.5          |
| 1.00  | 0.6 | 0.2              | 0.8         | 0.4          |
| 1.50  | 0.6 | 0.3              | 0.9         | 0.3          |
| 2.00  | 0.6 | 0.4              | 1.0         | 0.2          |

The last row reaches full scale on the left even though Mid has not changed.
Check output peaks after widening. Reduce Output Gain if necessary.
Width zero makes the two channels equal at this stage, but a later pan can separate their levels again.

### Bringing detail into mono

To hear Recover clearly, solo a band with spacious reverb, set Width to zero and slowly raise Recover.
The output at this stage stays mono. Some room sound may return **in the centre**.
Recover adds a phase-rotated version of the removed difference signal to Mid.
It cannot recreate the original stereo placement or recover a signal already lost before the plugin.

| Effective Width | Recover | Side remaining           | Rotated Side added to Mid |
| --------------- | ------- | ------------------------ | ------------------------- |
| 1.00 or higher  | Any     | Width times the original | 0%                        |
| 0.75            | 100%    | 75%                      | 25%                       |
| 0.50            | 50%     | 50%                      | 25%                       |
| 0.50            | 100%    | 50%                      | 50%                       |
| 0.00            | 100%    | 0%                       | 100%                      |
| 0.00            | 200%    | 0%                       | 200%                      |

These percentages multiply the gain-adjusted Side amplitude, not the track's energy.
Turning Side off removes both contributions. Reducing the Side gain alone does not trigger recovery.

![Horizontal axis: effective Width. Vertical axis: amplitude multiplier of the gain-adjusted Side. The rising line is ordinary Side and the falling lines feed Mid.](diagrams/recover.svg)

### Why rotate by a quarter cycle?

At unity gains, adding all of Side directly to Mid gives $M+S=L$, just the left channel.
Subtracting it gives $M-S=R$, just the right. A quarter-cycle rotation avoids choosing either channel this way.
The rotated signal is called the **quadrature** signal. A cosine becomes a sine relative to the reference.
At 100 Hz a quarter cycle lasts 2.5 ms. At 1 kHz it lasts only 0.25 ms.
One fixed delay cannot give both tones the required rotation.

![One cycle of a steady tone. The rotated peak follows the reference peak by a quarter cycle. Inversion moves the peak by half a cycle instead.](diagrams/quadrature.svg)

Rotation does not guarantee a constant level. The rotated Side can reinforce or cancel existing Mid content.
Swapping left and right reverses Side, so the recovered sound can change even in mono.
Compare at similar playback levels and listen for both missing notes and excessive peaks.

### The recovery calculation

For one band at settled settings, $M,S$ are the routed Mid and Side on the reference path.
$Q(S)$ is the matching quadrature signal, formed in parallel from the same source.
$G_M,G_S$ are linear Mid and Side amplitude gains, $w$ is effective Width,
and $a$ is Recover divided by 100 when displayed as a percentage, from 0 to 2.
A prime marks the output of this stage, before Pan:

$$M' = G_M M + a\,\max(0,1-w)\,G_S\,Q(S)$$

$$S' = w\,G_S\,S$$

Adjacent factors multiply. The maximum selects the larger of zero and the removed fraction $1-w$.
For Width 0.50 and Recover 50%, the added coefficient is $0.5\times0.5=0.25$ before Side gain.
If a single polarity switch has turned original Mid into Side,
the rotated contribution must also come from original Mid, with the corresponding sign.

### How the rotation is made

**Linear phase** uses finite impulse response (FIR) filters with an odd number of coefficients.
The ordinary low-pass coefficients mirror each other about the centre.
The quadrature partners mirror with opposite signs and have a zero centre coefficient.
They share the crossover delay and do not add another stage of latency.
The rotation approaches −90° relative to the delayed reference in the useful passband.
The quadrature response vanishes at DC (a constant offset) and at the Nyquist frequency (half the sample rate).
The full-band filter's tested amplitude error is at most 0.00055 relative to unity
on the sampled 20 Hz to 20 kHz grid at standard rates from 44.1 to 192 kHz.
This is not a bound on every frequency or on an individual crossover band.

**Minimum phase** uses two chains of allpass filters. Each passes steady tones at unity amplitude
but shifts their phases by different amounts. The ordinary Mid and Side follow the reference chain.
The other chain, including a one-sample delay, targets a 90° lag relative to that reference.
The design checks for at most 1° deviation from 20 Hz to the lower of 20 kHz and 45% of the sample rate.
Each section has response

$$A(z)=\frac{c-z^{-2}}{1-c\,z^{-2}}$$

Here $A$ is the section's transfer function, $c$ its real dimensionless coefficient,
and $z$ the complex variable used to describe discrete-time filters.
The factor $z^{-2}$ represents a delay of two samples. The denominator describes feedback.
The paths add no reported latency, but zero latency does not mean zero phase shift.
Enabling Recover can engage the reference filters even when no rotated Side is added.
If you mix this path with a dry copy, check for cancellations or use Linear phase.
