use halo_dsp::{Limiter, Params, ShortTermLoudness, Style};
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

fn run(args: &[String]) -> Result<(), String> {
    let mut p = Params::default();
    let mut raw = false;
    for a in &args[2..] {
        if a == "raw" {
            raw = true;
            continue;
        }
        let (k, v) = a
            .split_once('=')
            .ok_or(format!("expected key=value, got {a}"))?;
        let num = || v.parse::<f32>().map_err(|_| format!("{k} needs a number"));
        match k {
            "threshold" => p.threshold_db = num()?,
            "ceiling" => p.ceiling_db = num()?,
            "release" => p.release_ms = num()?,
            "lookahead" => p.lookahead_ms = num()?,
            "link" => p.link_percent = num()?,
            "clip" => p.clip_db = num()?,
            "dethp" => p.detector_hp_hz = num()?,
            "gain" => p.input_gain_db = num()?,
            "truepeak" => p.true_peak = v != "off",
            "style" => {
                p.style = *Style::ALL
                    .iter()
                    .find(|s| s.name().eq_ignore_ascii_case(v))
                    .ok_or(format!("unknown style {v}"))?
            }
            _ => return Err(format!("unknown setting {k}")),
        }
    }

    let mut reader = hound::WavReader::open(&args[0]).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    let ch = spec.channels as usize;
    if !(1..=2).contains(&ch) {
        return Err("mono or stereo files only".into());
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

    let out_spec = hound::WavSpec {
        channels: ch as u16,
        sample_rate: spec.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&args[1], out_spec).map_err(|e| e.to_string())?;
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
    let views: Vec<&[f32]> = planes
        .iter()
        .map(|p| &p[p.len().saturating_sub(3 * spec.sample_rate as usize)..])
        .collect();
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
