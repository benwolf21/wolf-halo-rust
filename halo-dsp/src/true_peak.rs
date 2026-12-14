//! 4x polyphase inter-sample peak detector (Blackman-Harris windowed sinc, 49 taps).

use std::f64::consts::PI;

pub const TAPS: usize = 49;
pub const OVERSAMPLE: usize = 4;
/// Group delay of the interpolator, in samples.
pub const DELAY: usize = (TAPS - 1) / 2;

pub fn kernel() -> Vec<f32> {
    let mut k = vec![0.0f32; TAPS * OVERSAMPLE];
    for p in 0..OVERSAMPLE {
        let frac = p as f64 / OVERSAMPLE as f64;
        let centre = (TAPS - 1) as f64 * 0.5 + frac;
        let mut sum = 0.0f64;
        for t in 0..TAPS {
            let d = t as f64 - centre;
            let s = if d.abs() < 1.0e-9 {
                1.0
            } else {
                (PI * d).sin() / (PI * d)
            };
            let n = (TAPS - 1) as f64;
            let w = 0.35875 - 0.48829 * (2.0 * PI * t as f64 / n).cos()
                + 0.14128 * (4.0 * PI * t as f64 / n).cos()
                - 0.01168 * (6.0 * PI * t as f64 / n).cos();
            let v = s * w;
            k[p * TAPS + t] = v as f32;
            sum += v;
        }
        if sum.abs() > 1.0e-12 {
            for t in 0..TAPS {
                k[p * TAPS + t] /= sum as f32;
            }
        }
    }
    k
}

/// Per-channel history; the write position is shared and advances after the last channel.
#[derive(Clone, Debug)]
pub struct TruePeak {
    kernel: Vec<f32>,
    hist: [[f32; TAPS]; 2],
    pos: usize,
    channels: usize,
}

impl TruePeak {
    pub fn new(channels: usize) -> Self {
        Self {
            kernel: kernel(),
            hist: [[0.0; TAPS]; 2],
            pos: 0,
            channels: channels.clamp(1, 2),
        }
    }

    pub fn reset(&mut self) {
        self.hist = [[0.0; TAPS]; 2];
        self.pos = 0;
    }

    #[inline]
    pub fn peak(&mut self, x: f32, c: usize) -> f32 {
        let h = &mut self.hist[c];
        h[self.pos] = x;
        let wrote = self.pos;
        if c == self.channels - 1 {
            self.pos = (self.pos + 1) % TAPS;
        }
        let mut pk = x.abs();
        let oldest = (wrote + 1) % TAPS;
        for p in 1..OVERSAMPLE {
            let k = &self.kernel[p * TAPS..(p + 1) * TAPS];
            let mut acc = 0.0f32;
            let mut idx = oldest;
            for &kt in k {
                acc += h[idx] * kt;
                idx = (idx + 1) % TAPS;
            }
            pk = pk.max(acc.abs());
        }
        pk
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_phase_has_unity_dc_gain() {
        let k = kernel();
        for p in 0..OVERSAMPLE {
            let s: f32 = k[p * TAPS..(p + 1) * TAPS].iter().sum();
            assert!((s - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn finds_peaks_between_samples() {
        // A sine at fs/4 sampled at 45 degrees never lands on its crest.
        let mut tp = TruePeak::new(1);
        let mut best = 0.0f32;
        let mut sample_best = 0.0f32;
        for n in 0..400 {
            let x = (std::f32::consts::FRAC_PI_2 * n as f32 + std::f32::consts::FRAC_PI_4).sin();
            sample_best = sample_best.max(x.abs());
            best = best.max(tp.peak(x, 0));
        }
        assert!(sample_best < 0.71);
        assert!(best > 0.95);
    }
}
