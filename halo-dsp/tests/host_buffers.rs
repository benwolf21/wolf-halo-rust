//! Exercise the DSP calls a host makes without requiring a DAW or audio device.
use halo_dsp::{Limiter, Params, Style};

fn process(engine: &mut Limiter, input: &[Vec<f32>], blocks: &[usize]) -> Vec<Vec<f32>> {
    let mut audio = input.to_vec();
    let mut start = 0;
    for &size in blocks.iter().cycle() {
        let end = (start + size).min(audio[0].len());
        let mut slices: Vec<_> = audio.iter_mut().map(|ch| &mut ch[start..end]).collect();
        engine.process(&mut slices);
        start = end;
        if start == audio[0].len() {
            break;
        }
    }
    audio
}

fn exercise(rate: f64, channels: usize, style: Style, true_peak: bool) {
    let mut engine = Limiter::new(rate, channels);
    engine.set_params(Params {
        style,
        true_peak,
        detector_hp_hz: 85.0,
        link_percent: 65.0,
        lookahead_ms: 2.5,
        ceiling_db: -1.0,
        ..Params::default()
    });
    let latency = engine.latency_samples();
    let frames = 4099 + latency;
    let mut source = vec![vec![0.0; frames]; channels];
    // Offset the two channels. Transients straddle common buffer boundaries.
    for (side, samples) in source.iter_mut().enumerate() {
        for i in 0..4099 {
            samples[i] = (i as f32 * (0.09 + 0.04 * side as f32)).sin() * 0.36;
        }
        for i in [63, 128, 511, 1024, 2047, 4097] {
            samples[i + side] = if side == 0 { 3.0 } else { -2.5 };
        }
    }
    let case = format!("{rate} Hz {channels}ch {style:?} true_peak={true_peak}");
    let reference = process(&mut engine, &source, &[frames]);
    let blocks = [0, 1, 31, 32, 63, 128, 257, 512, 1024];
    engine.reset();
    assert_eq!(engine.latency_samples(), latency, "{case}");
    let split = process(&mut engine, &source, &blocks);
    for (side, (expected, actual)) in reference.iter().zip(&split).enumerate() {
        assert!(
            expected.iter().any(|x| x.abs() > 0.01),
            "silent reference {case}"
        );
        for (i, (&a, &b)) in expected.iter().zip(actual).enumerate() {
            assert!(
                a.is_finite() && a.to_bits() == b.to_bits(),
                "{case} channel {side} frame {i}: {a} vs {b}"
            );
        }
    }

    // Leave a transient in the lookahead queue immediately before transport reset.
    process(&mut engine, &vec![vec![2.0; 17]; channels], &[17]);
    engine.reset();
    let silence = process(&mut engine, &vec![vec![0.0; frames]; channels], &blocks);
    assert!(
        silence.iter().flatten().all(|&x| x == 0.0),
        "stale audio {case}"
    );
}

#[test]
fn host_buffer_boundaries_and_transport_reset() {
    for rate in [44100.0, 48000.0, 96000.0] {
        for channels in [1, 2] {
            for style in Style::ALL {
                for true_peak in [false, true] {
                    exercise(rate, channels, style, true_peak);
                }
            }
        }
    }
}
