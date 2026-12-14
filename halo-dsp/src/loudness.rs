//! Short-term loudness (ITU-R BS.1770-4 K-weighting, 3 s sliding window, ungated).

use std::f64::consts::PI;

#[derive(Clone, Debug, Default)]
struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl Biquad {
    fn set(&mut self, b0: f64, b1: f64, b2: f64, a0: f64, a1: f64, a2: f64) {
        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }

    #[inline]
    fn process(&mut self, x: f64) -> f64 {
        let y = self.b0 * x + self.b1 * self.x1 + self.b2 * self.x2
            - self.a1 * self.y1
            - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

/// The BS.1770 pre-filter: a high shelf (+4 dB at 1.68 kHz) then a 38 Hz high-pass.
#[derive(Clone, Debug, Default)]
pub struct KWeighting {
    shelf: Biquad,
    highpass: Biquad,
}

impl KWeighting {
    /// The ITU-R BS.1770-4 pre-filter for any sample rate (bilinear design, as in libebur128).
    pub fn design(&mut self, fs: f64) {
        let (f0, gain_db, q) = (1681.974450955533, 3.999843853973347, 0.7071752369554196);
        let k = (PI * f0 / fs).tan();
        let vh = 10f64.powf(gain_db / 20.0);
        let vb = vh.powf(0.4996667741545416);
        self.shelf.set(
            vh + vb * k / q + k * k,
            2.0 * (k * k - vh),
            vh - vb * k / q + k * k,
            1.0 + k / q + k * k,
            2.0 * (k * k - 1.0),
            1.0 - k / q + k * k,
        );
        let (f0, q) = (38.13547087602444, 0.5003270373238773);
        let k = (PI * f0 / fs).tan();
        let a0 = 1.0 + k / q + k * k;
        // The standard keeps this stage's numerator at 1, -2, 1 rather than dividing it by a0.
        self.highpass.set(
            a0,
            -2.0 * a0,
            a0,
            a0,
            2.0 * (k * k - 1.0),
            1.0 - k / q + k * k,
        );
        self.reset();
    }

    pub fn reset(&mut self) {
        self.shelf.reset();
        self.highpass.reset();
    }

    #[inline]
    pub fn process(&mut self, x: f64) -> f64 {
        self.highpass.process(self.shelf.process(x))
    }
}

/// O(1) per sample: the newest weighted square comes in, the oldest leaves the window.
#[derive(Clone, Debug, Default)]
pub struct ShortTermLoudness {
    filters: [KWeighting; 2],
    ring: Vec<f64>,
    pos: usize,
    filled: usize,
    sum: f64,
}

impl ShortTermLoudness {
    pub fn prepare(&mut self, sample_rate: f64, window_seconds: f64) {
        let sr = if sample_rate > 0.0 {
            sample_rate
        } else {
            48000.0
        };
        for f in &mut self.filters {
            f.design(sr);
        }
        self.ring = vec![0.0; ((window_seconds * sr).round() as usize).max(1)];
        self.reset();
    }

    pub fn reset(&mut self) {
        for f in &mut self.filters {
            f.reset();
        }
        self.ring.fill(0.0);
        self.pos = 0;
        self.filled = 0;
        self.sum = 0.0;
    }

    pub fn process(&mut self, channels: &[&[f32]]) {
        if self.ring.is_empty() || channels.is_empty() {
            return;
        }
        let stereo = channels.len() > 1;
        for i in 0..channels[0].len() {
            let l = self.filters[0].process(channels[0][i] as f64);
            let r = if stereo {
                self.filters[1].process(channels[1][i] as f64)
            } else {
                l
            };
            let sq = l * l + if stereo { r * r } else { 0.0 };
            self.sum -= self.ring[self.pos];
            self.ring[self.pos] = sq;
            self.sum += sq;
            self.pos = (self.pos + 1) % self.ring.len();
            if self.filled < self.ring.len() {
                self.filled += 1;
            }
        }
        if self.sum < 0.0 {
            self.sum = 0.0;
        }
    }

    /// LUFS, or -100 when there is nothing to report.
    pub fn lufs(&self) -> f64 {
        if self.filled == 0 {
            return -100.0;
        }
        let ms = self.sum / self.filled as f64;
        if ms < 1.0e-12 {
            -100.0
        } else {
            -0.691 + 10.0 * ms.log10()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_scale_997hz_sine_in_both_channels_reads_0_lufs() {
        // BS.1770: one channel reads -3.01 LUFS, so the same sine in both reads 0.
        let sr = 48000.0;
        let mut m = ShortTermLoudness::default();
        m.prepare(sr, 3.0);
        let n = (sr * 3.0) as usize;
        let x: Vec<f32> = (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * 997.0 * i as f32 / sr as f32).sin())
            .collect();
        m.process(&[&x, &x]);
        assert!(m.lufs().abs() < 0.02, "got {}", m.lufs());
    }

    #[test]
    fn coefficients_match_the_standard_at_48k() {
        let mut k = KWeighting::default();
        k.design(48000.0);
        let s = &k.shelf;
        for (got, want) in [
            (s.b0, 1.53512485958697),
            (s.b1, -2.69169618940638),
            (s.b2, 1.19839281085285),
            (s.a1, -1.69065929318241),
            (s.a2, 0.73248077421585),
        ] {
            assert!((got - want).abs() < 1e-9, "{got} vs {want}");
        }
        let h = &k.highpass;
        for (got, want) in [
            (h.b0, 1.0),
            (h.b1, -2.0),
            (h.b2, 1.0),
            (h.a1, -1.99004745483398),
            (h.a2, 0.99007225036621),
        ] {
            assert!((got - want).abs() < 1e-8, "{got} vs {want}");
        }
    }
}
