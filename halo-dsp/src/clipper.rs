//! Hard clipper in "excess" form with first-order antiderivative anti-aliasing (ADAA).

/// What a hard clip at ±1 removes: zero inside, the overshoot outside.
#[inline]
fn excess(x: f64) -> f64 {
    if x > 1.0 {
        x - 1.0
    } else if x < -1.0 {
        x + 1.0
    } else {
        0.0
    }
}

/// Antiderivative of [`excess`].
#[inline]
fn excess_antiderivative(x: f64) -> f64 {
    let a = x.abs();
    if a <= 1.0 {
        0.0
    } else {
        0.5 * (a - 1.0) * (a - 1.0)
    }
}

/// Returns the alias-free excess of each sample; subtract it from the input to clip.
#[derive(Clone, Debug)]
pub struct ClipExcess {
    x1: f64,
    f1x1: f64,
}

impl Default for ClipExcess {
    fn default() -> Self {
        Self {
            x1: 0.0,
            f1x1: excess_antiderivative(0.0),
        }
    }
}

impl ClipExcess {
    const EPS: f64 = 1.0e-5;

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    #[inline]
    pub fn process(&mut self, xn: f32) -> f32 {
        let x = xn as f64;
        let diff = x - self.x1;
        let f1x = excess_antiderivative(x);
        let y = if diff.abs() < Self::EPS {
            excess(0.5 * (x + self.x1))
        } else {
            (f1x - self.f1x1) / diff
        };
        self.f1x1 = f1x;
        self.x1 = x;
        y as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_signal_has_no_excess() {
        let mut c = ClipExcess::default();
        for i in 0..1000 {
            let x = 0.9 * (i as f32 * 0.05).sin();
            assert_eq!(c.process(x), 0.0);
        }
    }

    #[test]
    fn steady_overshoot_is_removed_exactly() {
        let mut c = ClipExcess::default();
        let mut last = 0.0;
        for _ in 0..10 {
            last = c.process(1.5);
        }
        assert!((last - 0.5).abs() < 1e-6);
    }
}
