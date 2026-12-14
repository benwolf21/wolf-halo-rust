//! The fixtures were rendered by the original C++ engine from the same input (see tests/fixtures/README.md).

use halo_dsp::{Limiter, Params, Style};
use std::path::PathBuf;

fn fixture(name: &str) -> Vec<f32> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::fs::read(&p)
        .unwrap_or_else(|e| panic!("{}: {e}", p.display()))
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect()
}

struct Case {
    name: String,
    params: Params,
}

fn cases() -> Vec<Case> {
    let text = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cases.txt"),
    )
    .unwrap();
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let n = |i: usize| f[i].parse::<f32>().unwrap();
            Case {
                name: f[0].to_string(),
                params: Params {
                    style: Style::ALL[f[1].parse::<usize>().unwrap()],
                    threshold_db: n(2),
                    ceiling_db: n(3),
                    release_ms: n(4),
                    lookahead_ms: n(5),
                    link_percent: n(6),
                    clip_db: n(7),
                    detector_hp_hz: n(8),
                    input_gain_db: n(9),
                    true_peak: f[10] != "0",
                },
            }
        })
        .collect()
}

fn render(params: Params, input: &[f32]) -> Vec<f32> {
    let frames = input.len() / 2;
    let mut l: Vec<f32> = (0..frames).map(|i| input[2 * i]).collect();
    let mut r: Vec<f32> = (0..frames).map(|i| input[2 * i + 1]).collect();
    let mut lim = Limiter::new(48000.0, 2);
    lim.set_params(params);
    for s in (0..frames).step_by(512) {
        let e = (s + 512).min(frames);
        lim.process(&mut [&mut l[s..e], &mut r[s..e]]);
    }
    (0..frames).flat_map(|i| [l[i], r[i]]).collect()
}

#[test]
fn every_style_matches_the_cpp_output() {
    let input = fixture("input.f32");
    let cases = cases();
    assert_eq!(cases.len(), 6);
    for case in cases {
        let want = fixture(&format!("cpp-{}.f32", case.name));
        let got = render(case.params, &input);
        assert_eq!(got.len(), want.len());
        let worst = got
            .iter()
            .zip(&want)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        let worst_db = 20.0 * worst.max(1e-12).log10();
        println!(
            "{:<12} worst sample difference {:.2e} ({:.0} dBFS)",
            case.name, worst, worst_db
        );
        assert!(worst < 1.0e-4, "{} differs by {worst}", case.name);
    }
}

#[test]
fn output_never_passes_the_ceiling() {
    let input = fixture("input.f32");
    for case in cases() {
        let ceiling = 10f32.powf(case.params.ceiling_db / 20.0);
        let got = render(case.params, &input);
        let peak = got.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(
            peak <= ceiling + 1e-6,
            "{}: peak {peak} over ceiling {ceiling}",
            case.name
        );
    }
}
