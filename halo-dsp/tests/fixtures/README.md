# Test fixtures

- `input.f32`: 0.75 s of a hot stereo drum and bass loop (48 kHz, interleaved little-endian float32), peaking about +12 dBFS, with a sudden spike in the middle.
- `cpp-<style>.f32`: the same input through the original C++ engine (Wolf Halo, JUCE), one file per line of `cases.txt`.
- `cases.txt`: `name style threshold ceiling release lookahead link clip detector-hpf trim truepeak`.

`cargo test -p halo-dsp` runs the Rust port on `input.f32` and checks every sample against the C++ file.
