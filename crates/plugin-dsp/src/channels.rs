//! Per-band channel exchange and polarity in the Mid/Side basis.

/// Signals presented to the gains and recovery after the channel switches.
#[derive(Clone, Copy, Debug)]
pub struct BandSignal {
    /// Half sum of the transformed channels.
    pub mid: f32,
    /// Half difference of the transformed channels.
    pub side: f32,
    /// The same half difference of their quadrature signals.
    pub quadrature: f32,
}

impl BandSignal {
    /// Applies the three switch weights, each gliding from zero to one.
    /// Swap scales only Side. Unequal polarities then mix Mid into Side and vice versa,
    /// so recovery needs quadrature Mid even though it consumes only quadrature Side.
    #[inline]
    #[must_use]
    pub fn transform(self, quadrature_mid: f32, [swap, invert_left, invert_right]: [f32; 3]) -> Self {
        if swap == 0.0 && invert_left == 0.0 && invert_right == 0.0 {
            return self;
        }
        let exchange = swap.mul_add(-2.0, 1.0);
        let common = 1.0 - (invert_left + invert_right);
        let difference = invert_right - invert_left;
        let side = self.side * exchange;
        Self {
            mid: common.mul_add(self.mid, difference * side),
            side: difference.mul_add(self.mid, common * side),
            quadrature: difference.mul_add(quadrature_mid, common * (self.quadrature * exchange)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::BandSignal;

    /// Compare every settled combination and overlapping glides with a direct channel-domain calculation.
    #[test]
    fn switch_weights_match_channel_exchange_then_polarity() {
        let signal = BandSignal {
            mid: 0.25,
            side: 0.5,
            quadrature: -0.25,
        };
        for swap in [0.0, 0.25, 1.0] {
            for left in [0.0, 0.5, 1.0] {
                for right in [0.0, 0.75, 1.0] {
                    let transformed = signal.transform(0.125, [swap, left, right]);
                    let channels = |first: f32, second: f32| {
                        let exchanged_left = (second - first).mul_add(swap, first);
                        let exchanged_right = (first - second).mul_add(swap, second);
                        [
                            exchanged_left * left.mul_add(-2.0, 1.0),
                            exchanged_right * right.mul_add(-2.0, 1.0),
                        ]
                    };
                    let [ordinary_left, ordinary_right] = channels(0.75, -0.25);
                    let [shifted_left, shifted_right] = channels(-0.125, 0.375);
                    assert_eq!(transformed.mid, ordinary_left.midpoint(ordinary_right));
                    assert_eq!(transformed.side, ordinary_left.midpoint(-ordinary_right));
                    assert_eq!(transformed.quadrature, shifted_left.midpoint(-shifted_right));
                }
            }
        }
    }
}
