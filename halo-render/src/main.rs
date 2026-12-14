use halo_dsp::{Limiter, Params, ShortTermLoudness, Style};
use std::fs::OpenOptions;
use std::io::{BufWriter, ErrorKind};
use std::process::ExitCode;

const HELP: &str =
    "halo-render IN.wav OUT.wav [threshold=-8.5] [ceiling=-0.2] [release=212.08] [style=punchy]
                   [lookahead=0.5] [link=100] [clip=0] [dethp=0] [gain=0] [truepeak=on] [raw]
Limits IN.wav with Wolf Halo's engine and writes a 32-bit float WAV, latency removed.
`raw` keeps the latency in the file (for sample-exact comparisons).";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 || args.iter().any(|a| a == "-h" || a == "--help") {
        eprintln!("{HELP}");
        return ExitCode::from(2);
    }
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("halo-render: {e}");
            ExitCode::FAILURE
        }
    }
}

fn settings(args: &[String]) -> Result<(Params, bool), String> {
    let mut p = Params::default();
    let mut raw = false;
    for a in args {
        if a == "raw" {
            raw = true;
            continue;
        }
        let (k, v) = a
            .split_once('=')
            .ok_or(format!("expected key=value, got {a}"))?;
        // Keep CLI values in the same domain as HaloParams in halo-plugin.
        let num = |min: f32, max: f32| {
            v.parse::<f32>()
                .ok()
                .filter(|n| (min..=max).contains(n))
                .ok_or_else(|| format!("{k} must be between {min} and {max}, got {v}"))
        };
        match k {
            "threshold" => p.threshold_db = num(-24.0, 0.0)?,
            "ceiling" => p.ceiling_db = num(-12.0, 0.0)?,
            "release" => p.release_ms = num(1.0, 1000.0)?,
            "lookahead" => p.lookahead_ms = num(0.5, 10.0)?,
            "link" => p.link_percent = num(0.0, 100.0)?,
            "clip" => p.clip_db = num(0.0, 12.0)?,
            "dethp" => p.detector_hp_hz = num(0.0, 400.0)?,
            "gain" => p.input_gain_db = num(0.0, 24.0)?,
            "truepeak" => {
                p.true_peak = match v {
                    "on" => true,
                    "off" => false,
                    _ => return Err(format!("truepeak must be on or off, got {v}")),
                }
            }
            "style" => {
                p.style = *Style::ALL
                    .iter()
                    .find(|s| s.name().eq_ignore_ascii_case(v))
                    .ok_or(format!("unknown style {v}"))?
            }
            _ => return Err(format!("unknown setting {k}")),
        }
    }

    Ok((p, raw))
}

fn run(args: &[String]) -> Result<(), String> {
    let (p, raw) = settings(&args[2..])?;
    let mut reader = hound::WavReader::open(&args[0]).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    let ch = spec.channels as usize;
    if !(1..=2).contains(&ch) {
        return Err("mono or stereo files only".into());
    }
    if spec.sample_rate == 0 {
        return Err("input sample rate must be positive".into());
    }
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?,
        hound::SampleFormat::Int => {
            let scale = 1.0 / (1u64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<Result<_, _>>()
                .map_err(|e| e.to_string())?
        }
    };
    if samples.is_empty() {
        return Err("input WAV has no audio frames".into());
    }
    if let Some(index) = samples.iter().position(|s| !s.is_finite()) {
        return Err(format!(
            "non-finite input at frame {}, channel {}",
            index / ch + 1,
            index % ch + 1
        ));
    }
    let frames = samples.len() / ch;
    let mut planes: Vec<Vec<f32>> = (0..ch)
        .map(|c| (0..frames).map(|i| samples[i * ch + c]).collect())
        .collect();

    let mut lim = Limiter::new(spec.sample_rate as f64, ch);
    lim.set_params(p);
    let latency = if raw { 0 } else { lim.latency_samples() };
    for plane in &mut planes {
        plane.extend(std::iter::repeat(0.0).take(latency));
    }
    let mut worst_gr = 0.0f32;
    for start in (0..frames + latency).step_by(512) {
        let end = (start + 512).min(frames + latency);
        let mut block: Vec<&mut [f32]> = planes.iter_mut().map(|pl| &mut pl[start..end]).collect();
        lim.process(&mut block);
        worst_gr = worst_gr.min(lim.gain_reduction_db());
    }

    // Check the deliverable before reserving a destination, including after
    // gain and filtering, which can overflow even with finite input.
    for (channel, plane) in planes.iter().enumerate() {
        if let Some(index) = plane[latency..].iter().position(|s| !s.is_finite()) {
            return Err(format!(
                "non-finite output at frame {}, channel {}",
                index + 1,
                channel + 1
            ));
        }
    }
    let out_spec = hound::WavSpec {
        channels: ch as u16,
        sample_rate: spec.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    // Reserve the name atomically. A path comparison would miss links and races.
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&args[1])
        .map_err(|err| match err.kind() {
            ErrorKind::AlreadyExists => {
                format!("{} already exists. Choose a new output path.", args[1])
            }
            _ => format!("cannot create {}: {err}", args[1]),
        })?;
    let mut w = hound::WavWriter::new(BufWriter::new(file), out_spec).map_err(|e| e.to_string())?;
    let mut peak = 0.0f32;
    for i in latency..frames + latency {
        for plane in &planes {
            peak = peak.max(plane[i].abs());
            w.write_sample(plane[i]).map_err(|e| e.to_string())?;
        }
    }
    w.finalize().map_err(|e| e.to_string())?;

    let mut meter = ShortTermLoudness::default();
    meter.prepare(spec.sample_rate as f64, 3.0);
    // Feed exactly the samples written above. The meter owns the rolling
    // three-second window and needs the preceding K-weighting filter history.
    let views: Vec<&[f32]> = planes.iter().map(|plane| &plane[latency..]).collect();
    meter.process(&views);
    println!(
        "{} -> {}  style {}  sample peak {:.2} dBFS  deepest gain reduction {:.2} dB  last 3 s {:.1} LUFS",
        args[0],
        args[1],
        p.style.name(),
        20.0 * peak.max(1e-9).log10(),
        worst_gr,
        meter.lufs()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_settings_before_attempting_io() {
        for option in [
            "threshold=NaN",
            "threshold=-25",
            "ceiling=inf",
            "ceiling=1",
            "release=0",
            "lookahead=0.4",
            "lookahead=11",
            "link=101",
            "clip=-1",
            "dethp=401",
            "gain=25",
            "gain=1e999",
            "truepeak=typo",
            "truepeak=",
        ] {
            let error = run(&["missing.wav".into(), "out.wav".into(), option.into()]).unwrap_err();
            assert!(
                error.starts_with(option.split_once('=').unwrap().0),
                "{option} returned {error}"
            );
        }
    }

    #[test]
    fn accepts_boundaries_raw_and_explicit_switches() {
        let args = "raw threshold=-24 ceiling=0 release=1000 lookahead=0.5 link=0 clip=12 dethp=400 gain=24 truepeak=off style=Warm";
        let (p, raw) = settings(
            &args
                .split_whitespace()
                .map(String::from)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(raw && !p.true_peak);
        assert_eq!(p.threshold_db, -24.0);
        assert_eq!(p.input_gain_db, 24.0);
        assert!(settings(&["truepeak=on".into()]).unwrap().0.true_peak);
    }
}
