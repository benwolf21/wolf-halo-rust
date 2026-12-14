<p align="center">
  <img src="docs/hero.png" alt="Wolf Halo: the limiter's screen beside a drum loop before and after" width="100%">
</p>

# Wolf Halo

[![Tests](https://github.com/benwolf21/wolf-halo-rust/actions/workflows/tests.yml/badge.svg)](https://github.com/benwolf21/wolf-halo-rust/actions/workflows/tests.yml)

A true-peak brickwall limiter, as a VST3, Audio Unit and CLAP plug-in and a standalone app. It is the limiter core of Wolf Halo from my own JUCE plug-in collection, rewritten in Rust and checked against the original C++ engine: the same audio goes through both in six setups, one per style, and every output sample must agree.

## What the limiter does

- **Drive into a ceiling.** Threshold sets how hard the signal is pushed; Ceiling is the level nothing may pass.
- **True peak.** Peaks between samples are found with a 4x polyphase interpolator (49-tap Blackman-Harris windowed sinc), so the output stays under the ceiling after a converter or an MP3 encoder too.
- **Look-ahead.** The gain comes down before a peak arrives, not after it, so there is no overshoot and no click.
- **Two-stage release.** A fast release lets go of single hits; a slow one holds through dense passages. A short moving average on top smooths the gain without letting it rise above what a peak needs.
- **Six styles.** Transparent, Punchy, Warm, Aggressive, Smooth and Tight, each its own balance of look-ahead, release speeds, soft knee and clip drive.
- **Clipper.** Some styles shave the highest peaks with a hard clipper before the limiter. It is anti-aliased with first-order antiderivative anti-aliasing (ADAA), so the clipping does not fold harsh tones back into the audible range.
- **Stereo link, detector high-pass, input trim**, and a loudness readout: short-term LUFS (ITU-R BS.1770 K-weighting over 3 seconds).

## What's in the repo

| Folder | What it is | Licence |
| --- | --- | --- |
| `halo-dsp` | The limiter, the true-peak detector, the clipper and the loudness meter. No dependencies, no allocation while processing. | MIT |
| `halo-render` | A command-line tool: `halo-render in.wav out.wav style=punchy threshold=-8.5` | MIT |
| `halo-plugin` | The VST3 and CLAP plug-in and a standalone app, built with [nih-plug](https://github.com/robbert-vdh/nih-plug) and egui | GPL-3.0 (nih-plug's VST3 bindings are GPL) |
| `au` | The Audio Unit: [clap-wrapper](https://github.com/free-audio/clap-wrapper) (MIT) builds `Wolf Halo.component` around the CLAP. It passes Apple's `auval` validation. | GPL-3.0 |

## Matches the original

`cargo test` runs the check. The input is a hot drum-and-bass loop peaking at +12.6 dBFS with a sudden spike; the C++ outputs were rendered by the original engine and are kept in `halo-dsp/tests/fixtures`.

| Style | Threshold | Ceiling | Release | Look-ahead | Link | Extra | Largest difference from the C++ |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Punchy | −8.5 dB | −0.2 dB | 212 ms | 0.5 ms | 100 % | | 0.0000027 (−111 dBFS) |
| Transparent | −8.5 dB | −0.2 dB | 212 ms | 0.5 ms | 100 % | | 0.0000011 (−119 dBFS) |
| Warm | −10 dB | −1 dB | 150 ms | 1.5 ms | 85 % | | 0.0000076 (−102 dBFS) |
| Aggressive | −12 dB | −0.3 dB | 80 ms | 0.5 ms | 100 % | +2 dB clip | 0.0000086 (−101 dBFS) |
| Smooth | −6 dB | −1 dB | 400 ms | 3 ms | 60 % | 120 Hz detector high-pass | 0.0000123 (−98 dBFS) |
| Tight | −9 dB | −0.1 dB | 50 ms | 0.5 ms | 0 % | +3 dB trim, true peak off | 0.0000174 (−95 dBFS) |

The differences are 32-bit floating-point rounding: the two engines add the same numbers in a slightly different order. No output sample passes the ceiling in any setup.

Two things the comparison turned up:

- **A quirk kept on purpose.** In the C++ engine, the window that smooths the gain is sized once at start-up and can only shrink afterwards, so longer look-ahead settings keep the start-up size. The new version does the same, so the two stay identical; it is marked in `limiter.rs`.
- **A bug fixed.** The C++ loudness meter built its K-weighting filter from the general high-shelf recipe, which reads 0.26 dB low against the BS.1770 standard. The new meter uses the standard's own filter design, and a test checks its coefficients against the published ones at 48 kHz and that a full-scale 997 Hz tone reads 0.0 LUFS.

## Does changing the buffer size change the sound?

A limiter holds audio briefly so it can react to the next peak. If that memory resets at each processing call, a drum hit can sound different in a live session and an offline bounce. If it survives a transport reset, an old hit can leak into the next take.

The [buffer test](halo-dsp/tests/host_buffers.rs) puts peaks around common buffer boundaries and checks **72 configurations** across six styles, three sample rates (44.1, 48 and 96 kHz), mono and stereo, with true peak on and off.

- Render once in a single block. Reset, then render the same input in uneven blocks from 0 to 1,024 frames. Every output sample must be finite and match bit for bit within the same build.
- Feed a loud burst, reset with audio still in the delay line and process silence. Both the first block and the remaining output must stay silent.

Run `cargo test --locked -p halo-dsp --test host_buffers`. This exercises the DSP directly. A separate DAW test is needed to check how a host schedules callbacks and compensates for latency.

## Does the loudness reading match the exported WAV?

The renderer reports a rolling three-second reading. For shorter files it uses the available output frames. Two [regression tests](halo-render/tests/recordings.rs) compare the terminal result with a fresh meter fed the written WAV in 257-frame blocks.

| Synthetic input at 48 kHz | Previous reading | Corrected reading | Cause |
| --- | ---: | ---: | --- |
| 128-frame stereo burst | −22.9 LUFS | −21.0 LUFS | The meter included leading delay samples already removed from the WAV. |
| Four seconds of constant DC offset | −51.7 LUFS | −100.0 LUFS | Starting the filter at the final three seconds created a new transient. |

The second case isolates filter history. −100 is the meter’s floor for negligible energy. The change affects the printed reading only. Run `cargo test --locked -p halo-render --test recordings` to reproduce the checks, including raw mode where the delay remains in the file.

## Build it

You need `rustup` (stable), and CMake with Xcode for the Audio Unit.

```bash
cargo test                                  # unit tests and the C++ comparison
cargo run -p halo-render --release -- in.wav out.wav style=punchy
cargo xtask bundle halo-plugin --release    # Wolf Halo.vst3 and Wolf Halo.clap in target/bundled
cargo run -p halo-plugin --release --bin wolf-halo   # the standalone app
cmake -S au -B au/build -DCMAKE_BUILD_TYPE=Release && cmake --build au/build   # Wolf Halo.component
```

Use a mono or stereo WAV with at least one frame. Silent audio and floating-point peaks above 0 dBFS are valid. If a sample is NaN or infinite, the renderer stops before creating a destination and reports the frame and channel, both counted from one. Check that position in the source export before trying again. The same checks apply in raw mode.

Choose an unused output path for each render. The CLI refuses to overwrite existing files, including the source recording and links to it.

The renderer checks settings before opening either file. Use finite values in the plug-in ranges. Threshold runs from −24 to 0 dB, ceiling from −12 to 0 dB, release from 1 to 1000 ms and lookahead from 0.5 to 10 ms. Link accepts 0–100%, clip 0–12 dB, dethp 0–400 Hz and gain 0–24 dB. Set `truepeak=on` or `truepeak=off`. Invalid settings return an error with the option name.

Copy the plug-ins to `~/Library/Audio/Plug-Ins/` (`VST3`, `CLAP` or `Components`) to use them in a DAW.

## How I built it

I write my plug-ins in C++ with JUCE; this rewrite was built with Claude Code, an AI coding agent, under my direction. My part:

- **Choosing what to rewrite.** The limiter core is the part of Halo that matters most and can be proven: the same numbers in must give the same numbers out.
- **The proof.** I had the original C++ engine compiled into a small program that renders the same test loop in six setups, and made matching it the test the new code has to pass, rather than "sounds the same".
- **The look.** The screen follows Halo's: the navy panel, blue arc knobs, wide lettering and gain-reduction meter. The lettering is Michroma (SIL Open Font License, in `halo-plugin/assets`).
- **Checking it.** I ran the standalone app, the render tool and Apple's Audio Unit validator, and read the differences the tests reported, including the loudness bug above.
