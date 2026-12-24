## Width and Recover

### What doubling Side means

Loop a few words sung in a large room. Leave Recover off, the gains at 0 dB and Pan in the centre.
As you lower Width to 0.50, listen to the space around the singer.
The difference between the channels shrinks by half, but their average stays the same.
The voice may seem closer as the room fades away.

Now try Width 2.00. Each Side sample doubles in amplitude, a gain of about 6 dB.
The room may sound more prominent, but the track won't necessarily sound twice as wide or twice as loud.
If the channels match after the polarity switches, there's no difference to turn up.

| Width | Side level (% of original amplitude) | Change (dB) |
| ----: | -----------------------------------: | ----------: |
|  0.00 |                                   0% |         Off |
|  0.25 |                                  25% |      −12.04 |
|  0.50 |                                  50% |       −6.02 |
|  1.00 |                                 100% |        0.00 |
|  1.25 |                                 125% |       +1.94 |
|  1.50 |                                 150% |       +3.52 |
|  2.00 |                                 200% |       +6.02 |

To compare Width with the Side gain in dB, use $20\log_{10}(w)$, where $w$ is the Width setting.
The base-ten logarithm tells you what power of ten gives that setting.
At zero, Side is silent and there's no finite dB value. At 2.00 the amplitude doubles,
so the average of the squared Side samples, a measure of power, goes up fourfold.

**Why check the peaks after widening?** Take one instant when the left sample is 0.8 and the right is 0.4.
Here 1.0 represents full scale. Mid is the average, 0.6. Side is half the difference, 0.2.
At Width 2.00, Side becomes 0.4. Add that to Mid on the left and subtract it on the right:

| Width | Mid | Side after Width | Left output | Right output |
| ----: | --: | ---------------: | ----------: | -----------: |
|  0.00 | 0.6 |              0.0 |         0.6 |          0.6 |
|  0.50 | 0.6 |              0.1 |         0.7 |          0.5 |
|  1.00 | 0.6 |              0.2 |         0.8 |          0.4 |
|  1.50 | 0.6 |              0.3 |         0.9 |          0.3 |
|  2.00 | 0.6 |              0.4 |         1.0 |          0.2 |

The left channel now reaches full scale even though Mid hasn't changed.
If the peaks get too high, turn down **Output Gain**.
At the other extreme, Width 0.00 makes the two channels equal, but Pan can still move that sound to one side.

### Bringing detail into mono

Solo a band with a long reverb tail. Set Width to zero and slowly raise Recover.
Listen to the gap after the singer stops. Some of the room sound comes back, this time **in the centre**.
Recover takes some of the Side that narrowing would throw away, shifts its phase and mixes it into Mid.
It can't bring back the original stereo placement or anything that was missing from the recording.

Think of Recover as a percentage of **what you removed**.
At Width 0.50 you keep half of Side. Recover at 50% brings back half of the missing half.
That's a quarter of the original Side amplitude, now mixed into Mid.

| Width | Recover | Side kept | Rotated Side mixed into Mid |
| ----: | ------: | --------: | --------------------------: |
|  1.00 |    100% |      100% |                          0% |
|  0.75 |    100% |       75% |                         25% |
|  0.50 |     50% |       50% |                         25% |
|  0.50 |    100% |       50% |                         50% |
|  0.00 |    100% |        0% |                        100% |
|  0.00 |    200% |        0% |                        200% |

The last two columns compare amplitudes with Side **after** the Side gain, not with the loudness of the track.
Turning Side down leaves less for both paths. Turning it off silences both.
At Width 1.00 or above, you haven't removed anything, so even 200% Recover adds nothing.

![Find your Width along the bottom. The rising line shows how much Side you keep. The falling lines show how much goes into Mid at three Recover settings. A height of 1 means the full Side amplitude.](diagrams/recover.svg)

### Why rotate by a quarter cycle?

Why not just add the missing Side straight into Mid? Try the sums with both gains at 0 dB.
Adding all of Side gives $M+S=L$, just the left channel. Subtracting it gives $M-S=R$, just the right.
A quarter turn avoids picking one speaker over the other this way.

Two waves a quarter cycle apart are said to be **in quadrature**.
When one reaches its peak, the other crosses zero. For example, a cosine becomes a sine after a quarter-cycle delay.
At 100 Hz that takes 2.5 ms. At 1 kHz it takes only 0.25 ms.
That's why a single delay setting won't work for a whole chord.

![Follow the peaks of a steady tone. The rotated wave peaks a quarter cycle later. The inverted wave peaks half a cycle later.](diagrams/quadrature.svg)

The rotated sound can still reinforce some notes in Mid and weaken others.
Swapping left and right flips the sign of Side, so it can change what you hear in mono when Recover is on.
Compare at similar playback levels and check for missing notes as well as louder peaks.

### The recovery calculation

Start with the band's Mid $M$ and Side $S$ after the channel switches have settled.
The gains $G_M$ and $G_S$ are amplitude multipliers, so 1 leaves the level alone and 0 silences it.
The band uses Width $w$ to scale Side. The prime in $S'$ marks the result before Pan:

$$S' = w\times G_S\times S$$

For Mid, the plugin adds a rotated copy of Side, written $Q(S)$.
It takes that copy from the same source as ordinary Side, before Width turns it down.
The Recover amount $a$ runs from 0 to 2, so 50% means 0.5 and 200% means 2.
Here's the resulting Mid signal $M'$:

$$M' = G_M M + a\,\max(0,1-w)\,G_S\,Q(S)$$

The part to watch is $\max(0,1-w)$. It measures how much Width removed, but never goes below zero.
At Width 0.50 and Recover 50%, the plugin mixes in $0.5\times0.5=0.25$ of the rotated, gain-adjusted Side.
At Width 1.50 it mixes in none, rather than subtracting anything.
If you invert just one channel, the original Mid becomes Side, possibly upside down.
Recover follows that switch too.

### How the rotation works

**Linear phase.** The plugin can use the time it already needs for the crossovers, so Recover adds no extra delay.
Each finite impulse response (FIR) filter combines an odd number of samples using a set of weights.
For the ordinary low-pass filter, the weights on either side of the centre mirror each other.
For the rotated copy, the matching weights have opposite signs and the middle weight is zero.

The result is close to a 90° lag relative to the delayed original over the frequencies the filter lets through.
The rotated signal drops to zero at DC (a constant offset) and at half the sample rate (the Nyquist frequency).
In tests of the full-band filter,
the amplitude stayed within 0.00055 of 1 at the frequencies checked
from 20 Hz to 20 kHz at standard sample rates from 44.1 to 192 kHz.
That's a check at specific frequencies, not a guarantee for every note in an individual band.

**Minimum phase.** To avoid waiting for future samples, the plugin uses two chains of allpass filters.
Each keeps a steady tone at the same level but shifts its phase.
One chain carries ordinary Mid and Side. The other includes a one-sample delay and aims to stay a quarter cycle behind.
The design checks that the difference stays within 1° of 90° from 20 Hz up to 20 kHz or 45% of the sample rate,
whichever is lower.

Each filter section feeds part of its output back into the calculation.
Its transfer function $A$ describes how it changes the level and phase of a tone:

$$A(z)=\frac{c-z^{-2}}{1-c\,z^{-2}}$$

The number $c$ sets the phase shift for that section. It has no units.
Here $z$ is the complex variable used to describe digital filters. Read $z^{-2}$ as a delay of two samples.
The bottom of the fraction describes the feedback.

Both chains change phase.
Even when Width leaves no Side to recover,
turning Recover on can change how the track sounds alongside an unprocessed copy.
If the two together sound hollow, try Linear phase.
