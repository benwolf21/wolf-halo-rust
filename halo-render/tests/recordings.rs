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
