# Velo: Audio

How Velo hears the music: where the sound comes from, what the analysis measures, and how the tempo is found. The code is `crates/velo-audio` (no GPU, no UI) and the audio thread in `crates/velo/src/live.rs`.

## 1. Inputs

The audio chip in the top bar picks one input. The choice is remembered per machine, not per project.

| Input | What it is |
|---|---|
| **Computer audio** (the default) | Whatever the computer plays: Spotify, a browser, a DJ app. No cables, no virtual device. |
| **Default input** | The system's default input device. |
| **A device** | Any input by name: a mic, an audio interface, a mixer with USB audio, or a virtual device (BlackHole, VB-Cable). |
| **One app** (macOS 14.2+, Windows 11) | Only that app's sound, so notifications and calls stay out. |
| **An audio file** | An MP3, played in a loop on the default output: music to work with when nothing else plays. **Demo beat** is Velo's own, for the pictures to move before there's any music or permission; the next start doesn't keep it. |

Computer audio per platform (through cpal):

| Platform | How |
|---|---|
| Windows | WASAPI loopback of the default output. While nothing plays it sends nothing, and the chip says Silence. |
| macOS 14.6+ | A Core Audio process tap. It needs the system's permission (Screen & System Audio Recording); an unallowed tap delivers silence, not an error. |
| Linux | The PipeWire sink's monitor. |

**One app** (`apps.rs`): the audio menu lists the apps using audio, playing ones first; the app keeps playing out loud. While the app is closed Velo waits for it, and when its processes change the tap is made again.

- **macOS 14.2+:** a process belongs to the outermost `.app` in an Applications folder, so a browser's helpers count as the browser and daemons stay out. Picking one makes a private tap on its processes in a private aggregate device, opened like any input. The choice is saved by the app's bundle path.
- **Windows 11** (Windows 10 from build 20348; earlier the menu lists none): the apps are the processes with an audio session (`IAudioSessionManager2`, on every output), folded by executable, those in `C:\Windows` left out. Picking one opens a WASAPI process loopback (`ActivateAudioInterfaceAsync`, `PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE`) on the app's outermost process of that executable, so a browser's helpers are heard with it; Windows hands it over as 48 kHz stereo, and a thread of its own pushes it into the same ring a device's callback does. The choice is saved by the executable's path. An app run as two separate process trees is heard from the first.

Not yet: Linux (PipeWire), Safari (it plays through WebKit's own process).

**An audio file** (`track.rs`): the audio menu's **Play an MP3…** picks it. It's decoded whole, played on the default output over and over (each channel its own, the file's rate stepped into the device's), and analysed from the frame the output is on, so the picture is in time with what you hear. With no output device it plays silently on a clock; so does a capture run. `VELO_AUDIO=song.mp3` starts on a file, `VELO_AUDIO_FROM=seconds` from there in it.

**Permissions.** On macOS opening an input can block until the permission prompt is answered, so inputs are opened on the audio thread and the chip says "Waiting for permission". An input that delivers only exact zeros for 2 s is flagged, with the Settings pane to open. The app bundle carries `NSAudioCaptureUsageDescription` and `NSMicrophoneUsageDescription`.

**Hot-plug.** A device that goes away is asked for again every second and reconnects by itself; the visuals keep running on silence meanwhile. When the system's default output or input changes, the input that follows it switches too.

The capture is a pair of channels mixed down to mono: 1–2 to start. On a device with more than two, the audio menu's **Channels** picks another pair (3–4, 5–6…, an odd last one alone), saved with the device; a pair the device hasn't is heard as 1–2. The other channels are left out rather than mixed in, so an 8-channel card's silent inputs don't turn the music down 12 dB. Not yet: several inputs at once.

## 2. Threads and data flow

```
cpal callback               velo audio thread                         readers
+--------------------+ rtrb +---------------------------------+  atomics  +----------------------+
| downmix to mono    | ---> | hops of 256 samples (5.3 ms)    | --------> | render thread:       |
| push into the ring |      | levels, hits, melody, tempo     |           | features, audio tex. |
| no alloc, no lock  |      | features, audio texture, graphs |           | UI: graphs, tempo    |
+--------------------+      +---------------------------------+           +----------------------+
```

- **The callback** only downmixes and pushes into an `rtrb` ring of one second. It never allocates, locks or waits; if the ring is full, samples are dropped.
- **The audio thread** drains the ring into the analyzer, a hop at a time (about 190 hops a second at 48 kHz), so a hit is never lost between frames.
- **Publishing** never blocks a reader: the twelve features the shaders and mappings read are atomics the render thread loads each frame (`SharedFeatures`), the audio texture is another set (`SharedWave`), the Audio In's graphs are atomic maxima the UI samples, and the detection settings come in the other way through atomics.
- When no samples arrive (nothing plays into a loopback, a device stalled) silence is fed in instead, so levels and hits fall back and nothing a mapping moves stays stuck.

The analyzer runs on plain sample slices: tests and the `listen` example run exactly the code the app runs.

## 3. Features

What mappings and shaders read. Every value is 0..1 except the clocks.

| Feature | How |
|---|---|
| **Level, Bass, Mid, High** | Biquad bands: bass under 150 Hz, mid 400 Hz to 5 kHz, high over 6 kHz. Each is its level against a running peak that falls 2 dB a second (auto-gain); a band's reference never sits more than 24 dB under the whole mix's, so a band that goes quiet reads as quiet. Smoothed 5 ms up, 150 ms down. |
| **Kick, Snare, Hat** | An envelope that jumps to 1 on a hit and falls to 1/e in 150 ms. A clap counts as a snare. How hits are found is below. |
| **Melody** | How much of the sound is tune, smoothed 30 ms up, 400 ms down. |
| **Audio time** | `level_time`, `bass_time`, `mid_time`, `high_time` (shader globals): clocks that run at a quarter speed in silence and up to 1.75 times when their band is full. Drive a shader's time with one and its motion pulses with the music without jitter. |
| **Audio texture** | For shaders that read `wave`: 512 columns of the last hops' levels (about 2.7 s), the last samples (a scope) and a spectrum from 30 Hz to 16 kHz in bands spaced by octave. |
| **Silence** | Under -60 dBFS everything falls to 0 instead of auto-gain lifting the hiss. Under the Audio In's gate for some seconds, the autopilot can hold a silence scene (scenes.md §3). |
| **Any band** | A Band node reads the spectrum row between two frequencies (graph.md §3): the acid line, the vocals, the sub apart from a kick's body. Under 500 Hz the row comes from a 4096-point spectrum (about 12 Hz a bin at 48 kHz, over 85 ms, every other hop), over it from the 512-point one (about 94 Hz a bin, over 11 ms): fine bins where notes sit close, quick ones where hats and snares live. The long spectrum costs about 0.4 % of a core. |

Smoothing and thresholds that shape how a parameter moves belong to each mapping (attack, release, amount, invert), not to the feature: one Kick can punch the zoom and nudge the hue softly (graph.md).

### How the hits are found

The Audio In node has two modes.

**Model** (the default): a small recurrent network (`drums.rs`: a layer over the last six hops of 64 mel bands, then two GRUs that remember the bar so far; 1,086,724 weights) trained on generated electronic drums and real electronic music. It answers three hops (about 16 ms) after a hit starts, having heard its attack whole, for about 3 % of a core, and gives the melody too. A hit fires when its probability rises past its threshold (30, 50 and 40 % for kick, snare and hat to start). How it was trained and its scores: [the drum model](../crates/velo-audio/models/README.md).

**Simple**: a detector per hit, each with its own band, threshold and shortest gap, and a level gate for all three. A hit is its band rising by the threshold (dB) over its last windows; a band under 400 Hz is measured over four hops (about 21 ms), the others over one. It decides in the hop the hit starts, 5 to 10 ms after it, with no lookahead. Defaults: kick 140 to 300 Hz, 1.8 dB, 60 ms; snare 1 to 8 kHz, 8 dB, 80 ms; hat over 8 kHz, 4 dB, 50 ms; gate -60 dB. A kick's click is broadband, so three rules keep it out of the other two: a snare or a hat must still be there at the end of its hop, a hat within 40 ms of a snare is the snare's noise, and a hat in a hop where a drum's body (130 to 400 Hz) rises 6 dB is a kick's click. A hit must also come near its band's recent loudest, which keeps a rolling bass from passing for a kick. In Simple mode the melody is the energy of the spectrum's peaks between 200 Hz and 4 kHz (`spectrum.rs`, its own radix-2 FFT).

**Tuning.** The calibration is the Audio In's own parameters, in the inspector or dropped down under its card: the mode, the gate, and for each hit a graph of the last 3 s (what its detector watched, its threshold as a line you drag, its hits as dots) with its threshold, band and gap, or in Model mode how sure the model must be. They are saved with the project. The Audio In that sets them is the selected one, else the edited scene's first, else the live scene's (one input, one analyzer). What the model decides carries a small AI badge.

## 4. Tempo

The beat clock's tempo comes from one of: the music (auto-BPM), a tap, a typed value, a MIDI clock or Ableton Link (control.md §4).

**Auto-BPM** (`tempo.rs`). Every half second the last 10 s of onset strength are autocorrelated over 70 to 180 BPM. A belief over tempo keeps those scores, forgetting slowly and blurred a little (tempo drifts), so a steady track gets surer by the second and one odd window can't move it. The onset strength is the bands' rises in Simple mode and the model's kick and snare probabilities in Model mode. Tempos land on the nearest half BPM. The beat is the comb of that period that lines up the most strength, followed halfway each time unless it disagrees twice running (a real change).

In the app, **Follow the music** in the tempo chip's menu shows what it hears and how sure. While on, an estimate at least 30 % sure that agrees with the one before sets the tempo and the beat. It is on by default for computer audio and one app. **Beat 1 on drops** (off to start with) goes with it: a drop after 8 bars or more without bass, as the Section node hears it (graph.md §3), makes the beat nearest where it was heard (0.1 s and the projector lag back) a bar's first. It moves the count by whole beats, -2 to 2, never the phase, so quantized launches, Sequencers and LFOs land on the music's bars; a wrong drop moves them by as much, hence the switch. It acts under the same terms as auto-BPM: no MIDI clock, no Link peers. Setting the tempo by hand (typed, nudged, tapped, resynced) turns it off: that is the lock. A MIDI clock or Link peers lead over it.

**A track's own grid** (`Track::grid`). The timeline's music (scenes.md §4) is a file, so its tempo is measured rather than followed: the first two minutes go through the same analysis at once, and a straight line through every beat heard gives the tempo to a hundredth and the second of the first beat. One within 0.06 BPM of a whole or half tempo is taken as that. While the timeline plays it the beat clock follows the player's own position, ahead of auto-BPM, MIDI clock and Link. The beats come from the light analysis (Simple mode: the drum model took 17 of the 19 seconds a three-minute track needed, and the tempo doesn't use it); then the model listens to the 16 seconds with the most bass, and where its kicks fall clearly on another quarter of the beat, the grid moves there.

**A track's parts** (`parts.rs`). The power of the bass, the mids and the highs every 20 ms, averaged over each bar of the grid and measured against the track's own loudest bars. A part begins where four bars and the four before them differ by 8 dB or more over the three bands, on a bar that is a multiple of four when two are as good. With the bass there it is a drop (after a part without it) or a groove; without it an intro, an outro, a build (mids and highs climb) or a break. Steady music is one long part: it is one.

Projectors and LED processors add 30 to 100 ms of display latency: the output setup panel's Projector lag draws everything the beat clock drives that much ahead (control.md §4); what the analysis hears can only follow. Not yet: a user tempo range, a regression set of real tracks in CI.

## 5. Latency (48 kHz)

| Stage | Typical |
|---|---|
| Device buffer (256 frames asked for) | 5.3 ms |
| Hit decision | 5 to 10 ms in Simple mode; 20 to 25 ms in Model mode (it waits three hops) |
| Wait for the next frame (60 fps, average) | 8 ms |
| Render and present | 16 ms |
| Display or projector | 10 to 100 ms, out of Velo's hands |

With computer audio Velo hears the sound before the speakers play it; Bluetooth speakers add 100 to 300 ms, and the visuals then run ahead. The audio menu's **Speaker lag** (0 to 500 ms, kept with the preferences) holds back what Velo hears of the computer's sound, an app's or a file's by that much before the analysis, so levels, hits, the spectrum and the heard tempo land with the sound in the room. A microphone or a line input hears the room as it is and isn't held back.

## 6. Testing

- `cargo test -p velo-audio` scores the detectors and the tempo tracker against a synthetic techno loop with known hit times (`synth.rs`), at several sample rates.
- The `listen` example runs the app's analysis on a live input, the test loop or a file, and prints or writes CSV:
  ```sh
  cargo run -p velo-audio --release --example listen                      # computer audio
  cargo run -p velo-audio --release --example listen -- --synth           # the test loop, scored
  cargo run -p velo-audio --release --example listen -- --file take.wav --model
  ```
- `VELO_AUDIO=synth` runs the app on the test loop at 128 BPM, with no device and no permission.

## 7. Crates

`cpal` (device I/O and loopback), `rtrb` (the callback's ring) and `nanomp3` (an audio file's decoder, pure Rust); for one app's tap, the `objc2` Core Audio bindings on macOS and `windows` (WASAPI) on Windows, both already in the tree through cpal. The FFTs, filters, detectors, drum network and tempo tracker are Velo's own code, a few thousand lines with no C dependency.
