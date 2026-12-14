//! Wolf Halo's limiter core: drive, ADAA clipper, true-peak detector, two-stage
//! look-ahead release, styles, stereo link and a hard ceiling.

use crate::clipper::ClipExcess;
use crate::true_peak::{self, TruePeak};
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Transparent = 0,
    Punchy,
    Warm,
    Aggressive,
    Smooth,
    Tight,
}

impl Style {
    pub const ALL: [Style; 6] = [
        Style::Transparent,
        Style::Punchy,
        Style::Warm,
        Style::Aggressive,
        Style::Smooth,
        Style::Tight,
    ];

    pub fn name(self) -> &'static str {
        [
            "Transparent",
            "Punchy",
            "Warm",
            "Aggressive",
            "Smooth",
            "Tight",
        ][self as usize]
    }

    fn def(self) -> StyleDef {
        STYLES[self as usize]
    }
}

/// Each style is its own balance of look-ahead, fast and slow release, clip drive and knee.
#[derive(Clone, Copy, Debug)]
struct StyleDef {
    look_scale: f32,
    rel_fast: f32,
    rel_slow: f32,
    clip_db: f32,
    knee: f32,
}

const STYLES: [StyleDef; 6] = [
    StyleDef {
        look_scale: 1.00,
        rel_fast: 0.60,
        rel_slow: 3.00,
        clip_db: 0.0,
        knee: 0.00,
    },
    StyleDef {
        look_scale: 0.45,
        rel_fast: 0.18,
        rel_slow: 1.40,
        clip_db: 1.5,
        knee: 0.00,
    },
    StyleDef {
        look_scale: 0.85,
        rel_fast: 0.50,
        rel_slow: 2.20,
        clip_db: 2.5,
        knee: 1.50,
    },
    StyleDef {
        look_scale: 0.30,
        rel_fast: 0.10,
        rel_slow: 0.90,
        clip_db: 4.0,
        knee: 0.00,
    },
    StyleDef {
        look_scale: 1.30,
        rel_fast: 1.00,
        rel_slow: 5.00,
        clip_db: 0.0,
        knee: 2.50,
    },
    StyleDef {
        look_scale: 0.25,
        rel_fast: 0.12,
        rel_slow: 0.70,
        clip_db: 0.5,
        knee: 0.00,
    },
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    pub input_gain_db: f32,
    pub threshold_db: f32,
    pub ceiling_db: f32,
    pub release_ms: f32,
    pub lookahead_ms: f32,
    pub link_percent: f32,
    pub clip_db: f32,
    pub detector_hp_hz: f32,
    pub style: Style,
    pub true_peak: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            input_gain_db: 0.0,
            threshold_db: -8.5,
            ceiling_db: -0.2,
            release_ms: 212.08,
            lookahead_ms: 0.5,
            link_percent: 100.0,
            clip_db: 0.0,
            detector_hp_hz: 0.0,
            style: Style::Punchy,
            true_peak: true,
        }
    }
}

#[inline]
fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

/// Capacity of the averaging ring that smooths the applied gain.
const GAIN_RING: usize = 2048;

pub struct Limiter {
    sr: f64,
    ch: usize,
    par: Params,

    max_look: usize,
    look_a: usize,
    look_b: usize,
    look_init: bool,
    d_pos: usize,
    a_pos: usize,
    b_pos: usize,
    // The multiband stage Halo ships switched off still delays the signal; kept as that delay.
    band_look: usize,
    band_delay: [Vec<f32>; 2],
    band_pos: usize,

    delay: [Vec<f32>; 2],
    req_a: [Vec<f32>; 2],
    req_b: [Vec<f32>; 2],

    ceiling_lin: f32,
    drive_lin: f32,
    detect_ceil: f32,
    coef_a: f32,
    coef_b: f32,
    gain_a: [f32; 2],
    gain_b: [f32; 2],
    gain_applied: [f32; 2],
    gr_db: f32,
    clip_ceil: f32,
    knee: f32,
    clip_on: bool,
    clipper: [ClipExcess; 2],

    g_ring: [Vec<f32>; 2],
    g_sum: [f32; 2],
    g_len: usize,
    // The original resizes its ring to each new length, so the length can only shrink after startup.
    g_cap: usize,
    g_pos: usize,

    hp_on: bool,
    hp: [f32; 5],
    hp_z1: [f32; 2],
    hp_z2: [f32; 2],

    tp: TruePeak,
}

impl Limiter {
    pub fn new(sample_rate: f64, channels: usize) -> Self {
        let mut l = Self {
            sr: 48000.0,
            ch: 2,
            par: Params::default(),
            max_look: 1024,
            look_a: 32,
            look_b: 64,
            look_init: false,
            d_pos: 0,
            a_pos: 0,
            b_pos: 0,
            band_look: 0,
            band_delay: [Vec::new(), Vec::new()],
            band_pos: 0,
            delay: [Vec::new(), Vec::new()],
            req_a: [Vec::new(), Vec::new()],
            req_b: [Vec::new(), Vec::new()],
            ceiling_lin: 1.0,
            drive_lin: 1.0,
            detect_ceil: 1.0,
            coef_a: 0.01,
            coef_b: 0.001,
            gain_a: [1.0; 2],
            gain_b: [1.0; 2],
            gain_applied: [1.0; 2],
            gr_db: 0.0,
            clip_ceil: 1.0,
            knee: 0.0,
            clip_on: false,
            clipper: [ClipExcess::default(), ClipExcess::default()],
            g_ring: [vec![1.0; GAIN_RING], vec![1.0; GAIN_RING]],
            g_sum: [GAIN_RING as f32; 2],
            g_len: GAIN_RING,
            g_cap: GAIN_RING,
            g_pos: 0,
            hp_on: false,
            hp: [1.0, 0.0, 0.0, 0.0, 0.0],
            hp_z1: [0.0; 2],
            hp_z2: [0.0; 2],
            tp: TruePeak::new(2),
        };
        l.prepare(sample_rate, channels);
        l
    }

    pub fn prepare(&mut self, sample_rate: f64, channels: usize) {
        self.sr = if sample_rate > 0.0 {
            sample_rate
        } else {
            48000.0
        };
        self.ch = channels.clamp(1, 2);
        self.max_look = (0.020 * self.sr).ceil() as usize + 8;
        for c in 0..2 {
            self.delay[c] = vec![0.0; self.max_look];
            self.band_delay[c] = vec![0.0; self.max_look];
            self.req_a[c] = vec![1.0; self.max_look + 1];
            self.req_b[c] = vec![1.0; self.max_look + 1];
        }
        self.tp = TruePeak::new(self.ch);
        self.look_init = false;
        self.set_lookahead(0.5);
        self.reset();
        let p = self.par;
        self.set_params(p);
    }

    pub fn reset(&mut self) {
        for c in 0..2 {
            self.delay[c].fill(0.0);
            self.band_delay[c].fill(0.0);
            self.req_a[c].fill(1.0);
            self.req_b[c].fill(1.0);
            self.g_ring[c].fill(1.0);
            self.clipper[c].reset();
        }
        self.tp.reset();
        self.d_pos = 0;
        self.a_pos = 0;
        self.b_pos = 0;
        self.band_pos = 0;
        self.gain_a = [1.0; 2];
        self.gain_b = [1.0; 2];
        self.gain_applied = [1.0; 2];
        self.gr_db = 0.0;
        self.hp_z1 = [0.0; 2];
        self.hp_z2 = [0.0; 2];
        self.g_sum = [self.g_len as f32; 2];
        self.g_pos = 0;
    }

    /// Samples of delay the host must compensate.
    pub fn latency_samples(&self) -> usize {
        self.band_look + self.look_a + self.look_b + true_peak::DELAY
    }

    /// Current gain reduction in dB (0 or negative).
    pub fn gain_reduction_db(&self) -> f32 {
        self.gr_db
    }

    pub fn params(&self) -> Params {
        self.par
    }

    pub fn set_params(&mut self, p: Params) {
        self.par = p;
        let st = p.style.def();
        let threshold_lin = db_to_gain(p.threshold_db);
        self.ceiling_lin = db_to_gain(p.ceiling_db);
        self.detect_ceil = self.ceiling_lin * db_to_gain(-0.02);
        self.drive_lin = db_to_gain(p.input_gain_db) * self.ceiling_lin / threshold_lin.max(1.0e-6);

        self.set_lookahead(p.lookahead_ms * st.look_scale);
        self.band_look = self.band_look_for(p.lookahead_ms);

        let rel_a = (p.release_ms * st.rel_fast).max(1.0);
        let rel_b = (p.release_ms * st.rel_slow).max(1.0);
        self.coef_a = 1.0 - (-1.0f32 / ((rel_a as f64 * 0.001 * self.sr) as f32).max(1.0)).exp();
        self.coef_b = 1.0 - (-1.0f32 / ((rel_b as f64 * 0.001 * self.sr) as f32).max(1.0)).exp();

        let drive_db = 20.0 * self.drive_lin.max(1.0e-9).log10();
        let clip_amt = (st.clip_db + p.clip_db).clamp(0.0, drive_db.max(0.0));
        self.clip_ceil = self.ceiling_lin * db_to_gain((drive_db - clip_amt).max(0.0));
        self.clip_on = clip_amt > 0.01;
        self.knee = st.knee;

        self.set_detector_hp(p.detector_hp_hz);
    }

    fn band_look_for(&self, ms: f32) -> usize {
        let min_look = ((0.0002 * self.sr).round() as i64).max(4);
        ((ms as f64 * 0.001 * self.sr).round() as i64).clamp(min_look, self.max_look as i64 - 4)
            as usize
    }

    fn total_look_for(&self, ms: f32) -> usize {
        let min_look = ((0.0005 * self.sr).round() as i64).max(8);
        ((ms as f64 * 0.001 * self.sr).round() as i64).clamp(min_look, self.max_look as i64 - 4)
            as usize
    }

    fn set_lookahead(&mut self, ms: f32) {
        let total = self.total_look_for(ms);
        let new_a = (total / 3).max(1);
        let new_b = (total - new_a).max(1);
        let new_g = (total + true_peak::DELAY).clamp(4, self.g_cap);
        if new_a == self.look_a && new_b == self.look_b && new_g == self.g_len && self.look_init {
            return;
        }
        self.look_init = true;
        self.look_a = new_a;
        self.look_b = new_b;
        self.a_pos = 0;
        self.b_pos = 0;
        self.g_len = new_g;
        self.g_cap = new_g;
        for r in &mut self.g_ring {
            r[..new_g].fill(1.0);
        }
        self.g_sum = [new_g as f32; 2];
        self.g_pos = 0;
    }

    fn set_detector_hp(&mut self, hz: f32) {
        self.hp_on = hz > 20.0;
        if !self.hp_on {
            return;
        }
        let w = 2.0 * PI * (hz as f64).min(self.sr * 0.45) / self.sr;
        let (c, s) = (w.cos(), w.sin());
        let alpha = s / 2f64.sqrt();
        let (b0, b1, b2) = ((1.0 + c) * 0.5, -(1.0 + c), (1.0 + c) * 0.5);
        let (a0, a1, a2) = (1.0 + alpha, -2.0 * c, 1.0 - alpha);
        self.hp = [
            (b0 / a0) as f32,
            (b1 / a0) as f32,
            (b2 / a0) as f32,
            (a1 / a0) as f32,
            (a2 / a0) as f32,
        ];
    }

    #[inline]
    fn detector_hp(&mut self, x: f32, c: usize) -> f32 {
        let [b0, b1, b2, a1, a2] = self.hp;
        let y = b0 * x + self.hp_z1[c];
        self.hp_z1[c] = b1 * x - a1 * y + self.hp_z2[c];
        self.hp_z2[c] = b2 * x - a2 * y;
        y
    }

    #[inline]
    fn required_gain(peak: f32, ceil: f32, knee_db: f32) -> f32 {
        if peak <= 1.0e-9 {
            return 1.0;
        }
        if knee_db <= 0.001 {
            return if peak > ceil { ceil / peak } else { 1.0 };
        }
        let start = ceil * db_to_gain(-knee_db);
        if peak <= start {
            return 1.0;
        }
        if peak >= ceil {
            return ceil / peak;
        }
        let t = (peak - start) / (ceil - start).max(1.0e-9);
        let eased = t * t * (3.0 - 2.0 * t);
        ((start + eased * (ceil - start)) / peak).min(1.0)
    }

    /// Process audio in place. `channels` holds one or two equal-length slices.
    pub fn process(&mut self, channels: &mut [&mut [f32]]) {
        let nch = channels.len().min(self.ch);
        if nch == 0 {
            return;
        }
        let n = channels[0].len();
        let ra = self.look_a + self.look_b + true_peak::DELAY + 1;
        let rb = ra;
        let total = self.look_a + self.look_b + true_peak::DELAY;

        for i in 0..n {
            let mut input = [0.0f32; 2];
            for c in 0..nch {
                let mut x = channels[c][i] * self.drive_lin;
                if self.clip_on {
                    let s = x / self.clip_ceil;
                    x = (s - self.clipper[c].process(s)) * self.clip_ceil;
                }
                // The switched-off multiband stage: its look-ahead delay only.
                let line = &mut self.band_delay[c];
                let rd = (self.band_pos + self.max_look - self.band_look) % self.max_look;
                let d = line[rd];
                line[self.band_pos] = x;
                input[c] = d;
            }
            self.band_pos = (self.band_pos + 1) % self.max_look;

            let mut peak = [0.0f32; 2];
            for c in 0..nch {
                let mut d = input[c];
                if self.hp_on {
                    d = self.detector_hp(d, c);
                }
                peak[c] = if self.par.true_peak {
                    self.tp.peak(d, c)
                } else {
                    d.abs()
                };
            }
            if nch > 1 {
                let m = peak[0].max(peak[1]);
                let k = self.par.link_percent * 0.01;
                peak[0] += k * (m - peak[0]);
                peak[1] += k * (m - peak[1]);
            }

            for c in 0..nch {
                let need = Self::required_gain(peak[c], self.detect_ceil, self.knee);
                self.req_a[c][self.a_pos] = need;
                let tgt = self.req_a[c][..ra].iter().fold(1.0f32, |m, &v| m.min(v));
                let g = &mut self.gain_a[c];
                *g = if tgt < *g {
                    tgt
                } else {
                    *g + self.coef_a * (tgt - *g)
                };
            }
            self.a_pos = (self.a_pos + 1) % ra;

            for c in 0..nch {
                let need = Self::required_gain(peak[c] * self.gain_a[c], self.detect_ceil, 0.0);
                self.req_b[c][self.b_pos] = need;
                let tgt = self.req_b[c][..rb].iter().fold(1.0f32, |m, &v| m.min(v));
                let g = &mut self.gain_b[c];
                *g = if tgt < *g {
                    tgt
                } else {
                    *g + self.coef_b * (tgt - *g)
                };
            }
            self.b_pos = (self.b_pos + 1) % rb;

            let mut g_min = 1.0f32;
            for c in 0..nch {
                self.g_sum[c] -= self.g_ring[c][self.g_pos];
                let g_raw = self.gain_a[c] * self.gain_b[c];
                self.g_ring[c][self.g_pos] = g_raw;
                self.g_sum[c] += g_raw;
                self.gain_applied[c] = g_raw.min(self.g_sum[c] / self.g_len as f32);
                g_min = g_min.min(self.gain_applied[c]);
            }
            self.g_pos = (self.g_pos + 1) % self.g_len;

            for c in 0..nch {
                let rd = (self.d_pos + self.max_look - total) % self.max_look;
                let delayed = self.delay[c][rd];
                self.delay[c][self.d_pos] = input[c];
                let mut y =
                    (delayed * self.gain_applied[c]).clamp(-self.ceiling_lin, self.ceiling_lin);
                if !y.is_finite() {
                    y = 0.0;
                }
                channels[c][i] = y;
            }
            self.d_pos = (self.d_pos + 1) % self.max_look;
            self.gr_db = 20.0 * g_min.max(1.0e-6).log10();
        }
    }
}
