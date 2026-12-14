use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn only_writes_to_a_new_destination() {
    let dir = std::env::temp_dir().join(format!("halo-render-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let scratch = Scratch(dir);
    let input = scratch.0.join("take.wav");
    let existing = scratch.0.join("master.wav");
    let link = scratch.0.join("alternate.wav");
    let output = scratch.0.join("new.wav");
    let mut wav = hound::WavWriter::create(
        &input,
        hound::WavSpec {
            channels: 1,
            sample_rate: 48000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .unwrap();
    for i in 0..1024 {
        wav.write_sample(i as i16).unwrap();
    }
    wav.finalize().unwrap();
    let original = fs::read(&input).unwrap();
    fs::write(&existing, b"previous master").unwrap();
    fs::hard_link(&input, &link).unwrap();
    let render = |dest: &Path| {
        Command::new(env!("CARGO_BIN_EXE_halo-render"))
            .arg(&input)
            .arg(dest)
            .output()
            .unwrap()
    };
    let refused = |path: &Path| {
        let result = render(path);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains("already exists"));
    };
    for path in [&input, &existing, &link] {
        refused(path);
    }
    #[cfg(unix)]
    {
        let alias = scratch.0.join("symlink.wav");
        std::os::unix::fs::symlink(&input, &alias).unwrap();
        refused(&alias);
    }
    assert_eq!(fs::read(&input).unwrap(), original);
    assert_eq!(fs::read(&existing).unwrap(), b"previous master");
    assert!(render(&output).status.success());
    assert_eq!(hound::WavReader::open(&output).unwrap().duration(), 1024);
    refused(&output);
}

fn float_render(
    case: &str,
    samples: &[f32],
    raw: bool,
) -> (std::process::Output, Option<Vec<f32>>) {
    let dir = std::env::temp_dir().join(format!("halo-{case}-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let scratch = Scratch(dir);
    let input = scratch.0.join("source.wav");
    let output = scratch.0.join("result.wav");
    let mut wav = hound::WavWriter::create(
        &input,
        hound::WavSpec {
            channels: 2,
            sample_rate: 48000,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        },
    )
    .unwrap();
    for &s in samples {
        wav.write_sample(s).unwrap();
    }
    wav.finalize().unwrap();
    let before = fs::read(&input).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_halo-render"));
    command.arg(&input).arg(&output);
    if raw {
        command.arg("raw");
    }
    let result = command.output().unwrap();
    assert_eq!(fs::read(&input).unwrap(), before);
    let rendered = output.exists().then(|| {
        hound::WavReader::open(&output)
            .unwrap()
            .samples::<f32>()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    });
    (result, rendered)
}

#[test]
fn locates_nonfinite_audio_across_a_block_boundary() {
    for (bad, raw) in [
        (f32::NAN, false),
        (f32::INFINITY, true),
        (f32::NEG_INFINITY, false),
    ] {
        let mut samples = vec![0.25; 2048];
        samples[1025] = bad;
        let (result, output) = float_render("nonfinite", &samples, raw);
        assert_eq!(result.status.code(), Some(1));
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(
            message.contains("non-finite input at frame 513, channel 2"),
            "{message}"
        );
        assert!(output.is_none());
    }
}

#[test]
fn empty_input_is_an_error_without_an_output() {
    let (result, output) = float_render("empty", &[], false);
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("no audio frames"));
    assert!(output.is_none());
}

#[test]
fn silence_and_finite_overs_are_valid_float_audio() {
    let (result, silence) = float_render("silent", &[0.0; 1024], false);
    assert!(result.status.success());
    assert_eq!(silence.unwrap(), vec![0.0; 1024]);
    let mut samples = vec![0.0; 2048];
    samples[1000] = 2.0;
    samples[1001] = -2.0;
    let (result, hot) = float_render("hot", &samples, false);
    assert!(result.status.success());
    let rendered = hot.unwrap();
    assert_eq!(rendered.len(), samples.len());
    assert!(rendered.iter().all(|s| s.is_finite()));
    assert!(rendered.iter().any(|s| s.abs() > 0.1));
}

// Use the written WAV as the source of truth. The plug-in meter runs over
// consecutive blocks, keeping filter history even as old samples leave the window.
fn check_render_meter(case: &str, samples: &[f32], raw: bool) {
    let (result, audio) = float_render(case, samples, raw);
    assert!(result.status.success());
    let audio = audio.unwrap();
    let mut meter = halo_dsp::ShortTermLoudness::default();
    meter.prepare(48000.0, 3.0);
    for chunk in audio.chunks(2 * 257) {
        let left: Vec<_> = chunk.iter().step_by(2).copied().collect();
        let right: Vec<_> = chunk.iter().skip(1).step_by(2).copied().collect();
        meter.process(&[&left, &right]);
    }
    let line = String::from_utf8(result.stdout).unwrap();
    let expected = format!("{:.1} LUFS", meter.lufs());
    assert!(
        line.trim_end().ends_with(&expected),
        "{case}: expected {expected}, got {line}"
    );
}

#[test]
fn short_clip_loudness_excludes_compensated_latency() {
    let samples: Vec<_> = (0..128)
        .flat_map(|i| {
            let x = (i as f32 * 0.17).sin() * 0.04;
            [x, -x * 0.5]
        })
        .collect();
    check_render_meter("short-meter", &samples, false);
    check_render_meter("raw-meter", &samples, true);
}

#[test]
fn rolling_loudness_keeps_filter_history_before_the_final_three_seconds() {
    // A steady DC offset should not generate a new filter transient at one second.
    let samples = vec![0.04; 4 * 48000 * 2];
    check_render_meter("rolling-meter", &samples, false);
}
