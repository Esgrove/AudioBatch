### What the two modes do

A crossover splits the sound into bands.
Both modes put the bands back together without a change in the level of any frequency, but they pay for it differently.

**Linear** delays every frequency by the same time, so nothing shifts in phase.
The price is latency, about 90 ms at 48 kHz, and a faint echo before a hit where neighbouring bands differ.
This echo is called pre-ringing.

**Minimum** has no latency and no pre-ringing.
The price is a phase shift around each crossover, and ringing after a hit where neighbouring bands differ.
`Slope` chooses how steep these crossovers are.
48 dB/oct separates the bands more and shifts the phase twice as much as 24 dB/oct.

![A short low hit through a 200 Hz crossover with its low band lowered by 12 dB. Linear spreads the ringing to both sides of the hit, and Minimum keeps all of it after the hit.](diagrams/ringing.svg)

![The phase shift of the joined bands around one 500 Hz crossover. Every further crossover adds its own shift.](diagrams/crossover-phase.svg)

![The low band of a 500 Hz crossover. Linear crossovers always change within one octave.](diagrams/crossover-slopes.svg)

### Recommendations

| Situation | Phase | Why |
| --- | --- | --- |
| Mastering, or the stereo bus | Linear | It keeps the phase of the whole mix, and the host compensates the latency |
| Recording, live use, or playing an instrument | Minimum | It adds no latency |
| A parallel track mixed with its dry copy | Linear | The phase shift of Minimum causes comb filtering with the dry copy. The host must compensate the latency |
| Drums and other sharp hits | Compare both | Linear adds a soft echo before the hit, and Minimum rings after it |
| Crossovers below about 100 Hz | Compare both | The pre-ringing of Linear lasts longest in the bass, and the phase shift of Minimum moves the bass most |

The difference is small while neighbouring bands have similar settings, and it grows with the difference between them.
When you cannot hear a difference, use Linear for mixing and mastering, and Minimum for everything live.

> The latency of Linear is reported to the host, which delays the other tracks to match.
> If tracks sound out of time, check that delay compensation is on in the host.
