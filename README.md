<div align="center">

<h1><img src="assets/icons/png/velo-256.png" width="112" alt="A V cut into a silver flash"><br>Velo</h1>

**Sound shapes light.**

Live visuals played by the music, for VJs, DJs and anyone with a projector.

[![Release](https://img.shields.io/github/v/release/g1lg1l/velo?include_prereleases&style=flat-square&color=f5a623)](https://github.com/g1lg1l/velo/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/g1lg1l/velo/total?style=flat-square&color=8a6cff)](https://github.com/g1lg1l/velo/releases)
[![License](https://img.shields.io/badge/license-GPL--3.0%20app%20%C2%B7%20MIT%2FApache%20libs-blue?style=flat-square)](#license)
[![Platforms](https://img.shields.io/badge/Windows%20%7C%20macOS-555?style=flat-square)](#download)
[![Rust](https://img.shields.io/badge/rust-wgpu%20%2B%20egui-orange?style=flat-square&logo=rust)](https://www.rust-lang.org)
[![Ko-fi](https://img.shields.io/badge/support-Ko--fi-ff5e5b?style=flat-square&logo=kofi&logoColor=white)](https://ko-fi.com/g1lg1l)

[**Download**](https://github.com/g1lg1l/velo/releases/latest) · [Features](#features) · [Five minutes](#five-minutes) · [Guide](https://g1lg1l.github.io/velo/) · [FAQ](#faq) · [Build](#build-from-source)

<img src="docs/screenshots/demo.png" width="100%" alt="Velo playing its demo: the Audio In card with its level, tempo and band graphs, wired into the Velo shader and the Output; in the preview, the picture itself, V-shaped beams of light in smoke; the scene's macros along the bottom">

[**▶ Watch Velo used, in eighty seconds**](https://g1lg1l.github.io/velo/velo.mp4)

</div>

## Features

<table>
<tr>
<td width="50%">🎧 <b>Hears the music</b><br>The computer's own sound or any input, split into bands, kick, snare, hat and melody by a small live model; the tempo heard, tapped, or from Link and MIDI clock; Drop, Build, Breakdown and Chill heard as they come</td>
<td width="50%">🎨 <b>Makes pictures</b><br>67 GPU nodes, 73 shader and 68 effect presets, your own WGSL or ISF; particles, 3D models and shapes; HAP (with alpha), H.264 and HEVC movies, NDI and cameras in</td>
</tr>
<tr>
<td>🧩 <b>Patch</b><br>A graph per scene, any sound onto any value; shared signals the whole show reads once; any built-in opened as a shader to change</td>
<td>🎛️ <b>Play live</b><br>Scenes launched on the beat with transitions, eight macros and variations a scene, an autopilot that turns on the music's sections, or a timeline of scenes, built by hand or recorded as you play, over your own track and exported as a movie; MIDI and keys learned, OSC, a remote in your phone's browser, DMX lights in the colours of the picture</td>
</tr>
<tr>
<td>📽️ <b>Output</b><br>Fullscreen on as many displays as you have, each cropped, turned, corner-pinned, bent on a grid, edge-blended and masked; Spout, Syphon and NDI out</td>
<td>🎬 <b>Capture</b><br>The show recorded with its sound, whole or framed 9:16, 1:1 or 4:5; stills at full size; the last minute kept, saved on a key (macOS)</td>
</tr>
<tr>
<td>🤖 <b>AI</b><br>Describe a visual and Claude Code, Codex, a local or an API model builds it from Velo's own nodes; an MCP server for any client</td>
<td>🛟 <b>Holds up for a set</b><br>Scenes too heavy for this computer marked and left out by the autopilot; a driver reset or an unplugged projector recovered; autosave</td>
</tr>
</table>

## Tour

<table>
<tr>
<td colspan="2"><img src="docs/screenshots/timeline.png" alt="The Timeline: scenes as blocks with their pictures on a ruler of bars, a loop over three of them, the macros' lines and the track's wave under them with its intro, build, drop and break; above, the scenes to drag in, the picture on air and the block picked"><br><sub><b>The Timeline.</b> Scenes in order over your own track, on the beat, and out as a movie.</sub></td>
</tr>
<tr>
<td colspan="2"><img src="docs/screenshots/live.png" alt="The Live view: the picture on air with Freeze and Blackout, the next scene with its transition, a fader, Cut and Take; the scenes as large pads, the layers under them, and the macros and the autopilot along the bottom"><br><sub><b>Live.</b> What's on air, what's next, and every scene a pad.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshots/patch.png" alt="Signal cards on the canvas: the Audio In with a graph per band, wired into a Kick, a Pulse envelope, an Energy follower, a sequencer and a counter, each drawing what goes in and out"><br><sub><b>Signals.</b> Every card says what it does and draws what goes in and out.</sub></td>
<td width="50%"><img src="docs/screenshots/node-menu.png" alt="The node menu: a search box, a tab per group and each node with its icon and a line on what it does"><br><sub><b>The node menu.</b> Every node, one key away.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/screenshots/mapping.png" alt="A mapping's popover: Audio In's kick moving Kaleido's zoom, with its amount, an envelope drawing the attack and release, and an invert key"><br><sub><b>A mapping.</b> The kick moves Kaleido's zoom, with its own envelope.</sub></td>
<td width="50%"><img src="docs/screenshots/ai-panel.png" alt="The AI panel beside the canvas: an empty chat with three example prompts, Codex signed in, and a picture attached as a reference"><br><sub><b>The AI panel.</b> Describe a visual, attach a picture, pick who answers.</sub></td>
</tr>
<tr>
<td colspan="2"><img src="docs/screenshots/deck.png" alt="The deck: variations A to H, eight macros, four of them named with their controller's badges, and the Modulations tab beside them"><br><sub><b>The deck.</b> Variations and eight macros, with what the music moves one tab away.</sub></td>
</tr>
<tr>
<td colspan="2"><img src="docs/screenshots/settings.png" alt="Preferences on the Performance page: a search box over the pages, then switches for background, cable and interface effects, reduce motion, half-resolution Blur and adaptive node FPS"><br><sub><b>Preferences.</b> Search every setting; turn effects off for a lighter Velo.</sub></td>
</tr>
</table>

## Download

Get it from the **[latest release](https://github.com/g1lg1l/velo/releases/latest)**. Velo checks for newer releases and updates itself in place.

- **Windows:** run the installer; it needs no admin. It isn't signed: if SmartScreen stops it, click **More info**, then **Run anyway**.
- **macOS** (Apple silicon, macOS 14 or later): open the `.dmg` and drag Velo to Applications. It isn't notarized: the first time, go to **System Settings → Privacy & Security** and click **Open Anyway**.
- **Linux:** build from source.

## Five minutes

1. **Play some music.** Velo hears what the computer plays, no cables.
2. **Press `Tab`** on the canvas and pick a visual: type a few letters, then Enter.
3. **Open Modulations** at the bottom and drag **Kick** onto any slider: now the kick moves it.
4. **Output → a display:** it goes fullscreen there. `B` blacks it out, `F` freezes it.

The full guide is on the **[website](https://g1lg1l.github.io/velo/)**.

## FAQ

<details>
<summary><b>Is it free?</b></summary>

Yes, and it always will be: open source, no account, no watermark. If it's useful to you, [a coffee on Ko-fi](https://ko-fi.com/g1lg1l) buys time for what comes next.
</details>

<details>
<summary><b>What computer do I need?</b></summary>

A GPU with DirectX 12 or Vulkan on Windows, or a Mac with Apple silicon. Every node shows what it costs the GPU. A scene too heavy for this computer says **HEAVY HERE** on its card, **Measure every scene** checks them all at once, and the autopilot leaves heavy ones out.
</details>

<details>
<summary><b>Which files can I play?</b></summary>

Stills (HEIC too on macOS), GIFs, image sequences and HAP movies (Hap, Hap Alpha, Hap Alpha-Only, Hap Q, Hap Q Alpha and Hap R), read straight onto the GPU. H.264 and HEVC, and ProRes on macOS, go through the system's decoder. 3D models as .obj or .ply, or a built-in shape.
</details>

<details>
<summary><b>Does it sync to the DJ?</b></summary>

It listens: the tempo comes from the music, and with **Beat 1 on drops** a drop puts the bar's first beat where it lands. Ableton Link and MIDI clock lead when they're there, and tap tempo always works.
</details>

<details>
<summary><b>Does my MIDI controller work?</b></summary>

Any of them: learn a knob or a pad onto a macro, a scene or any control. Takeover is soft, pads light back on the controller, and the computer's keys learn like pads. OSC goes in and out.
</details>

<details>
<summary><b>Can I send the picture to Resolume, OBS or TouchDesigner?</b></summary>

Yes: over Spout on Windows, Syphon on macOS and NDI on the network. The Live node takes NDI, Spout and cameras in.
</details>

<details>
<summary><b>How do I connect an AI?</b></summary>

In the AI panel, **How to connect an AI…** shows both ways with the paths of your own install, ready to copy.

- **Inside Velo's panel:** install [Claude Code](https://claude.com/claude-code) and sign in from a terminal (`claude auth login`), or Codex (`npm install -g @openai/codex`, then `codex login`), and pick it under the panel's box. A local model (Ollama, LM Studio) or an API key works from the same menu.
- **Velo driven from outside:** turn on **Preferences → AI and agents → Let agents use Velo**, then add the bridge installed next to Velo to your MCP client. For Claude Code on macOS:
  ```bash
  claude mcp add --scope user velo -- /Applications/Velo.app/Contents/MacOS/velo-mcp
  ```
  On Windows the bridge is `%LOCALAPPDATA%\Programs\Velo\velo-mcp.exe`.

Every reply is one undo step, and the AI leaves the live scene alone unless you allow it.
</details>

<details>
<summary><b>What isn't Velo?</b></summary>

A 3D engine, a projection-mapping suite, a video editor or a lighting desk: see [what Velo is not](docs/product.md#3-what-it-is-what-it-is-not). Making the beats too? [Ravune](https://github.com/g1lg1l/ravune), from the same maker, is a modular DAW.
</details>

<details>
<summary><b>It crashed. Where's the log?</b></summary>

`crash.log` in Velo's data folder: `~/Library/Application Support/Velo` on macOS, `%APPDATA%\Velo\data` on Windows, `~/.local/share/velo` on Linux. Attach it to a [bug report](https://github.com/g1lg1l/velo/issues). The project you had open comes back on the next start.
</details>

## Build from source

```bash
cargo dev                 # runs the app; cargo dev -- show.velo opens a project
cargo test --workspace    # the GPU tests draw on a real GPU
```

Rust stable, cmake and a C++ compiler (for Ableton Link; `--no-default-features` builds without it), LLVM on Windows (`winget install LLVM.LLVM`), the ALSA headers on Linux (`libasound2-dev`). See [CONTRIBUTING.md](CONTRIBUTING.md) before sending a change, and [ARCHITECTURE.md](ARCHITECTURE.md) and [docs/](docs/) for how it's built.

## License

The app (`crates/velo`) is [GPL-3.0-or-later](LICENSE-GPL), because it ships with Ableton Link. The libraries (`velo-core`, `velo-engine`, `velo-audio`, `velo-mcp`) are [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.

<details>
<summary>Third-party notices</summary>

On macOS Velo builds in the [Syphon framework](https://github.com/Syphon/Syphon-Framework)'s source (`third_party/syphon`), copyright Tom Butterworth and Anton Marini, under its own BSD licence ([`third_party/syphon/License.txt`](third_party/syphon/License.txt)), which Velo.app carries in its resources.
</details>
