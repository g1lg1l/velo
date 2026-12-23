# Velo: Roadmap

## Today

Velo is in beta on Windows and macOS. It hears the computer's sound or any input (bands, drum hits from a small live model, melody, tempo), runs a graph of 67 node kinds per scene on the GPU with 73 shader and 68 effect presets and your own WGSL or ISF shaders, reads the music once for the whole show through shared signals, puts photos, movies and the camera on 3D models, launches scenes on the beat with transitions, and is played with macros, variations, MIDI (its pads held or lit back on the controller), the computer's keys, OSC in and out, Ableton Link and MIDI clock, ahead of a slow projector by its lag. It goes out fullscreen on as many displays as you like, each showing its own crop of the picture, turned if need be, corner-pinned, bent on a grid, masked and edge-blended onto a screen that isn't square to the projector or laid by a Mapping node onto surfaces of four corners, as on a box's faces, over Spout, Syphon and NDI, graded by its Output, and records the show to a movie with its sound (ffmpeg is downloaded the first time, if you agree). Scenes play in order on timelines, over your own track, whose parts Velo finds; layers stack over and under them; DMX lights follow the picture over Art-Net; a check says what would go wrong before the show, and a phone's browser plays it. An AI panel (Claude Code, Codex, a local or API model) builds scenes from Velo's own nodes, and `velo-mcp` lets any MCP client drive it.

The milestones that got it here, named in some code comments: M1 First Light (a shader on a projector), M2 Hear It (audio becomes motion), M3 Play It (scenes and control), M4 Keep It (your own shaders, bundles, the demo), M5 Talk to It (the AI). M6 Ship It is the release itself.

## Next

- **Lessons** for the first five minutes, in English and Italian.
- **Lights:** sACN, a desk's DMX in, moving heads.
- **Controllers:** profiles for common controllers.
- **Inputs:** several audio inputs at once, screen capture; HEIC stills and turned phone movies upright on Windows (macOS has them).
- **Shaders:** shaders shared as packages, as scenes are.
- **Linux:** one app's sound, and video through the system's decoders.

## Later, maybe

Shadows, animation and a file's own materials for meshes, glTF · Fine warp meshes and domes · Pro DJ Link · an installation mode (autostart, watchdog, scheduled scenes) · HDR outputs.

Ideas and requests are welcome in the [issues](https://github.com/g1lg1l/velo/issues).
