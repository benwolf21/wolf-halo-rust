use atomic_float::AtomicF32;
use halo_dsp::{Limiter, Params as EngineParams, ShortTermLoudness, Style};
use nih_plug::prelude::*;
use nih_plug_egui::EguiState;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

mod editor;

#[derive(Enum, Debug, PartialEq, Eq, Clone, Copy)]
pub enum StyleParam {
    Transparent,
    Punchy,
    Warm,
    Aggressive,
    Smooth,
    Tight,
}

impl From<StyleParam> for Style {
    fn from(s: StyleParam) -> Self {
        Style::ALL[s as usize]
    }
}

#[derive(Params)]
pub struct HaloParams {
    #[persist = "editor-state"]
    pub editor_state: Arc<EguiState>,
    #[id = "threshold"]
    pub threshold: FloatParam,
    #[id = "ceiling"]
    pub ceiling: FloatParam,
    #[id = "release"]
    pub release: FloatParam,
    #[id = "style"]
    pub style: EnumParam<StyleParam>,
    #[id = "truepeak"]
    pub true_peak: BoolParam,
    #[id = "lookahead"]
    pub lookahead: FloatParam,
    #[id = "link"]
    pub link: FloatParam,
    #[id = "clip"]
    pub clip: FloatParam,
    #[id = "dethp"]
    pub detector_hp: FloatParam,
    #[id = "gain"]
    pub gain: FloatParam,
    #[id = "bypass"]
    pub bypass: BoolParam,
}

fn db(v: f32) -> String {
    format!("{v:.1} dB")
}

impl Default for HaloParams {
    fn default() -> Self {
        let d = EngineParams::default();
        Self {
            editor_state: editor::default_state(),
            threshold: FloatParam::new(
                "Threshold",
                d.threshold_db,
                FloatRange::Linear {
                    min: -24.0,
                    max: 0.0,
                },
            )
            .with_step_size(0.01)
            .with_value_to_string(Arc::new(db)),
            ceiling: FloatParam::new(
                "Ceiling",
                d.ceiling_db,
                FloatRange::Linear {
                    min: -12.0,
                    max: 0.0,
                },
            )
            .with_step_size(0.01)
            .with_value_to_string(Arc::new(db)),
            release: FloatParam::new(
                "Release",
                d.release_ms,
                FloatRange::Skewed {
                    min: 1.0,
                    max: 1000.0,
                    factor: 0.35,
                },
            )
            .with_value_to_string(Arc::new(|v| format!("{v:.0} ms"))),
            style: EnumParam::new("Style", StyleParam::Punchy),
            true_peak: BoolParam::new("True Peak", true),
            lookahead: FloatParam::new(
                "Look-ahead",
                d.lookahead_ms,
                FloatRange::Skewed {
                    min: 0.5,
                    max: 10.0,
                    factor: 0.5,
                },
            )
            .with_step_size(0.01)
            .with_value_to_string(Arc::new(|v| format!("{v:.1} ms"))),
            link: FloatParam::new(
                "Stereo Link",
                d.link_percent,
                FloatRange::Linear {
                    min: 0.0,
                    max: 100.0,
                },
            )
            .with_step_size(0.1)
            .with_value_to_string(Arc::new(|v| format!("{v:.0} %"))),
            clip: FloatParam::new(
                "Clip",
                0.0,
                FloatRange::Linear {
                    min: 0.0,
                    max: 12.0,
                },
            )
            .with_step_size(0.01)
            .with_value_to_string(Arc::new(db)),
            detector_hp: FloatParam::new(
                "Detector HPF",
                0.0,
                FloatRange::Skewed {
                    min: 0.0,
                    max: 400.0,
                    factor: 0.6,
                },
            )
            .with_step_size(1.0)
            .with_value_to_string(Arc::new(|v| {
                if v <= 20.0 {
                    "OFF".into()
                } else {
                    format!("{v:.0} Hz")
                }
            })),
            gain: FloatParam::new(
                "In Trim",
                0.0,
                FloatRange::Linear {
                    min: 0.0,
                    max: 24.0,
                },
            )
            .with_step_size(0.01)
            .with_value_to_string(Arc::new(db)),
            bypass: BoolParam::new("Bypass", false).make_bypass(),
        }
    }
}

impl HaloParams {
    fn engine(&self) -> EngineParams {
        EngineParams {
            input_gain_db: self.gain.value(),
            threshold_db: self.threshold.value(),
            ceiling_db: self.ceiling.value(),
            release_ms: self.release.value(),
            lookahead_ms: self.lookahead.value(),
            link_percent: self.link.value(),
            clip_db: self.clip.value(),
            detector_hp_hz: self.detector_hp.value(),
            style: self.style.value().into(),
            true_peak: self.true_peak.value(),
        }
    }
}

/// What the screen reads; written by the audio thread only while the screen is open.
pub struct Meters {
    pub in_peak_db: AtomicF32,
    pub out_peak_db: AtomicF32,
    pub gr_db: AtomicF32,
    pub lufs: AtomicF32,
    pub open: AtomicBool,
}

impl Default for Meters {
    fn default() -> Self {
        Self {
            in_peak_db: AtomicF32::new(-120.0),
            out_peak_db: AtomicF32::new(-120.0),
            gr_db: AtomicF32::new(0.0),
            lufs: AtomicF32::new(-100.0),
            open: AtomicBool::new(false),
        }
    }
}

pub struct WolfHalo {
    params: Arc<HaloParams>,
    meters: Arc<Meters>,
    engine: Limiter,
    loudness: ShortTermLoudness,
    last: Option<EngineParams>,
    dry: [Vec<f32>; 2],
    dry_pos: usize,
    scratch: [Vec<f32>; 2],
}

impl Default for WolfHalo {
    fn default() -> Self {
        Self {
            params: Arc::new(HaloParams::default()),
            meters: Arc::new(Meters::default()),
            engine: Limiter::new(48000.0, 2),
            loudness: ShortTermLoudness::default(),
            last: None,
            dry: [Vec::new(), Vec::new()],
            dry_pos: 0,
            scratch: [Vec::new(), Vec::new()],
        }
    }
}

fn to_db(x: f32) -> f32 {
    20.0 * x.max(1.0e-6).log10()
}

impl Plugin for WolfHalo {
    const NAME: &'static str = "Wolf Halo";
    const VENDOR: &'static str = "Benjamin Abrahami";
    const URL: &'static str = "https://github.com/benwolf21/wolf-halo-rust";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(2),
            main_output_channels: NonZeroU32::new(2),
            ..AudioIOLayout::const_default()
        },
        AudioIOLayout {
            main_input_channels: NonZeroU32::new(1),
            main_output_channels: NonZeroU32::new(1),
            ..AudioIOLayout::const_default()
        },
    ];
    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn editor(&mut self, _executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        editor::create(self.params.clone(), self.meters.clone())
    }

    fn initialize(
        &mut self,
        layout: &AudioIOLayout,
        config: &BufferConfig,
        context: &mut impl InitContext<Self>,
    ) -> bool {
        let ch = layout
            .main_output_channels
            .map(|c| c.get() as usize)
            .unwrap_or(2);
        let sr = config.sample_rate as f64;
        self.engine = Limiter::new(sr, ch);
        let p = self.params.engine();
        self.engine.set_params(p);
        self.last = Some(p);
        self.loudness.prepare(sr, 3.0);
        let ring = (0.05 * sr) as usize + 4096;
        self.dry = [vec![0.0; ring], vec![0.0; ring]];
        self.dry_pos = 0;
        let block = config.max_buffer_size as usize;
        self.scratch = [vec![0.0; block], vec![0.0; block]];
        context.set_latency_samples(self.engine.latency_samples() as u32);
        true
    }

    fn reset(&mut self) {
        self.engine.reset();
        self.loudness.reset();
        for d in &mut self.dry {
            d.fill(0.0);
        }
    }

    fn process(
        &mut self,
        buffer: &mut Buffer,
        _aux: &mut AuxiliaryBuffers,
        context: &mut impl ProcessContext<Self>,
    ) -> ProcessStatus {
        let p = self.params.engine();
        if self.last != Some(p) {
            let before = self.engine.latency_samples();
            self.engine.set_params(p);
            self.last = Some(p);
            if self.engine.latency_samples() != before {
                context.set_latency_samples(self.engine.latency_samples() as u32);
            }
        }

        let bypass = self.params.bypass.value();
        let looking = self.meters.open.load(Ordering::Relaxed);
        let chans = buffer.as_slice();
        let nch = chans.len().min(2);
        let n = chans.first().map_or(0, |c| c.len());

        let mut in_peak = 0.0f32;
        if looking {
            for c in chans.iter().take(nch) {
                in_peak = c.iter().fold(in_peak, |m, &x| m.max(x.abs()));
            }
        }

        if bypass {
            // Keep the engine warm on a copy and pass the dry signal, delayed by the reported latency.
            for c in 0..nch {
                self.scratch[c][..n].copy_from_slice(&chans[c][..n]);
            }
            let (a, b) = self.scratch.split_at_mut(1);
            if nch == 2 {
                self.engine.process(&mut [&mut a[0][..n], &mut b[0][..n]]);
            } else {
                self.engine.process(&mut [&mut a[0][..n]]);
            }
            let lat = self.engine.latency_samples().min(self.dry[0].len() - 1);
            let len = self.dry[0].len();
            for i in 0..n {
                for c in 0..nch {
                    self.dry[c][self.dry_pos] = chans[c][i];
                    chans[c][i] = self.dry[c][(self.dry_pos + len - lat) % len];
                }
                self.dry_pos = (self.dry_pos + 1) % len;
            }
        } else {
            let len = self.dry[0].len();
            for i in 0..n {
                for c in 0..nch {
                    self.dry[c][(self.dry_pos + i) % len] = chans[c][i];
                }
            }
            self.dry_pos = (self.dry_pos + n) % len;
            let (l, rest) = chans.split_at_mut(1);
            if nch == 2 {
                self.engine
                    .process(&mut [&mut l[0][..n], &mut rest[0][..n]]);
            } else {
                self.engine.process(&mut [&mut l[0][..n]]);
            }
        }

        if looking {
            let mut out_peak = 0.0f32;
            for c in chans.iter().take(nch) {
                out_peak = c.iter().fold(out_peak, |m, &x| m.max(x.abs()));
            }
            if nch == 2 {
                self.loudness.process(&[&chans[0][..n], &chans[1][..n]]);
            } else {
                self.loudness.process(&[&chans[0][..n]]);
            }
            self.meters
                .in_peak_db
                .store(to_db(in_peak), Ordering::Relaxed);
            self.meters
                .out_peak_db
                .store(to_db(out_peak), Ordering::Relaxed);
            self.meters.gr_db.store(
                if bypass {
                    0.0
                } else {
                    self.engine.gain_reduction_db()
                },
                Ordering::Relaxed,
            );
            self.meters
                .lufs
                .store(self.loudness.lufs() as f32, Ordering::Relaxed);
        }
        ProcessStatus::Normal
    }
}

impl ClapPlugin for WolfHalo {
    const CLAP_ID: &'static str = "com.benwolf21.wolf-halo";
    const CLAP_DESCRIPTION: Option<&'static str> = Some("True-peak brickwall limiter");
    const CLAP_MANUAL_URL: Option<&'static str> = Some(Self::URL);
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[
        ClapFeature::AudioEffect,
        ClapFeature::Stereo,
        ClapFeature::Mono,
        ClapFeature::Limiter,
        ClapFeature::Mastering,
    ];
}

impl Vst3Plugin for WolfHalo {
    const VST3_CLASS_ID: [u8; 16] = *b"WolfHaloRustLim1";
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[
        Vst3SubCategory::Fx,
        Vst3SubCategory::Dynamics,
        Vst3SubCategory::Mastering,
    ];
}

nih_export_clap!(WolfHalo);
nih_export_vst3!(WolfHalo);
