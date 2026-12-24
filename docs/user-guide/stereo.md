## Stereo, Mid/Side, and phase

### Mid and Side

A stereo sound has a left channel $L$ and a right channel $R$.
The same sound can be written as what the channels share, the Mid $M$, and what differs between them, the Side $S$:

$$M = \frac{L + R}{2}, \qquad S = \frac{L - R}{2}$$

Adding and subtracting them gives the channels back without any loss:

$$L = M + S, \qquad R = M - S$$

A centred vocal, kick, or bass is mostly Mid.
Reverb, wide guitars, and stereo effects are mostly Side.
Less Side makes the sound narrower, and no Side makes it mono.
More Side makes it wider.

![The stereo image that the displays show. Mid points up and Side points to the sides, so the shape tells how wide the sound is.](diagrams/stereo-image.svg)

### Correlation

The correlation $\rho$ tells how alike the two channels are, from −1 to +1:

$$\rho = \frac{\sum_n L_n R_n}{\sqrt{\sum_n L_n^2 \, \sum_n R_n^2}}$$

| Correlation | What it means | What to do |
| --- | --- | --- |
| +1 | Both channels are the same, as in mono | Nothing, unless the sound should be wide |
| 0 to +1 | Ordinary stereo | Nothing |
| Around 0 | The channels are unrelated, or only one plays | Check that it is meant to be this wide |
| Below 0 for long | The channels work against each other | Listen in mono, and narrow the sound or fix its polarity |
| −1 | The channels are opposite and cancel in mono | Invert one channel, or remove the Side |

![Four sounds with their correlation. Short dips below 0 are normal in wide music.](diagrams/correlation.svg)

### Width as a number

The width is the level of Side relative to the level of Mid, with $\sigma$ as the RMS level of each:

$$\mathrm{width} = \frac{\sigma_S}{\sigma_M}$$

It is 0 in mono, and 1 when Side is as loud as Mid, as with two unrelated channels of the same level.
Above 1 the Side is louder than the Mid, which usually means that the sound loses much of itself in mono.

### Why mono still matters

Phone speakers, club systems, smart speakers, and many Bluetooth speakers play one channel, which is the Mid alone.
Everything in the Side disappears there.
A sound that is out of phase can be loud in headphones and silent on a phone.
Press Mono, or listen to Mid alone, before you call a wide mix finished.

### Phase

Phase tells where in its cycle a wave is, in degrees, with 360° for one full cycle.
Two copies of a wave add up when they are in phase, and cancel when they are 180° apart.
A filter can shift the phase of a sound by a different amount at each frequency.
That shift is inaudible in most music on its own.
It is audible when the filtered sound is mixed with an unfiltered copy of itself,
because some frequencies then add up and others cancel.
This is called comb filtering.
