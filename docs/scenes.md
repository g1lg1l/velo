# Velo: Scenes

What plays: scenes, their macros and variations, and how one replaces another on the output.

## 1. The idea

A scene is a look you can launch, as in Synesthesia, with launch quantization as in Ableton Live. Macros and variations come from Ravune, Velo's sibling DAW: eight knobs per scene, and snapshots of them. There is no clip grid and no separate "layer" concept: each scene is its own graph ([graph.md](graph.md)).

## 2. Model

```rust
pub struct Scene {
    pub id: String,                 // "s_7Kq2": what bindings and OSC point at
    pub name: String,
    pub icon: String,               // an emoji before its name
    pub nodes: Vec<Node>,           // the look (graph.md)
    pub edges: Vec<Edge>,
    pub ties: Vec<Tie>,
    pub launch: Launch,             // how it goes out (§3)
    pub macros: [Macro; 8],
    pub variations: Vec<Variation>, // at most 8, A to H
}
pub struct Macro { pub name: String, pub value: f32, pub targets: Vec<MacroTarget> }
pub struct MacroTarget { pub node: String, pub param: String, pub min: f32, pub max: f32 }
pub struct Variation { pub name: String, pub macros: [f32; 8] }
```

- **Macros are the controller surface that stays put.** Map a controller to Macro 1 to 8 once; each scene decides what its macros move. A target's `min` and `max` are in the parameter's units (`min` above `max` turns it down as the macro goes up).
- **One macro per parameter.** Assigning a driven parameter to another macro moves it. While driven, the parameter's own value is ignored: its slider shows where the macro has it, with an `M3` chip and the range as a band, and dragging the slider turns the macro through that range.
- **A variation is a snapshot of the eight macros.** "Build" and "Drop" can be two variations of one scene. Recall at once, or **morph** over some beats of the clock. Anything a variation should change goes under a macro, so controllers, variations and morphs always agree.
- **On the render thread** a driven parameter's base is its range at the macro's value, clamped to the shader's range; mappings add on top ([graph.md](graph.md) §5).
- **Morphing.** `variation.recall` with `morph_beats` puts the document at the variation at once (one undo step) and the engine glides the eight values there linearly on its clock. A macro turned mid-morph leaves the morph (the others go on); a rebuild mid-morph lands at once. The knobs show the destination.

Operators, all undoable: `macro.set`, `macro.rename`, `macro.assign`, `macro.unassign`, `macro.target`, `macro.randomize` (only macros that drive something; a `seed` repeats a throw), `variation.store`, `variation.recall`, `variation.remove`. Deleting a node drops its macro targets and its controller bindings. An untouched scene writes neither macros nor variations to the file.

**The deck** (Cmd+J) opens on Scene with variations and eight macros. Click a variation to recall it, Shift+click to morph over one bar, or use + to store the current values. Modulations shows the scene's connections and live sources. Drag a source onto a slider, or use Connect to choose a node, parameter and signal. Each connection has an amount slider and opens the same envelope and removal controls as its inspector badge. Shared signals keeps the source meters available while editing the shared graph.

**Templates.** The scenes rail's + offers an empty scene or a template (Velo, Tunnel, Kaleido Bloom, Pulse Rings, Liquid): small patches the music already moves, with named macros, built with the operators in one undo step. A new profile opens the demo: the Velo template, live.

**Shared signals.** The first entry of the scenes rail, in the signals' green, is no scene: it opens the project's shared signal graph on the canvas ([graph.md](graph.md) §3), the signal nodes every scene can map (a composite kick, a pulse, a drop detector), run once a frame whatever goes out. It has no number and no launch, layer, autopilot, macros or variations, and can't be moved, renamed or deleted; while it's edited the deck shows the sources alone and the preview shows the program. A scene that maps a shared signal reads it whether it's live, fading out, a layer or edited, so a crossfade between two scenes on one shared kick pulses as one.

**Order.** Drag a card in the scenes rail to another place (a line shows where it lands), or use its menu's Move (to the top, up, down, to the bottom): `scene.move`, one undo step. Number keys, OSC scene numbers and controllers launch scenes by place, so they follow the new order; the live and the selected scene stay what they were.

## 3. Launching and transitions

```rust
pub struct Launch { pub transition: Transition, pub duration: f32, pub quantize: Quantize }
// default: Crossfade, 4 beats, Bar
```

| Setting | Options |
|---|---|
| Transition | Cut, Crossfade, Wipe (a soft edge across), Zoom (the old one rushes past as the new one settles), Glitch (16 x 9 blocks turning over, colors split), Flash (through white), Luma (the new one's light parts first, its darkest last, on a soft edge), Dissolve (each pixel at a moment of its own, picked by a grain keyed to the new picture's pixel, so it holds still) |
| Duration | 1 to 32 whole beats (every transition but Cut) |
| Quantize | Off, Beat, Bar, 4 bars |

`scene.set_launch` sets them; the inspector shows them when no node is selected.

- **Which scene is live is the engine's state**, not the document's: not saved, not undoable. At start (and after opening a project) the selected scene goes live at once; after that nothing launches by itself unless the autopilot is on. Deleting the live scene leaves it on the output until another launch.
- **Boundaries are on an absolute grid** from the clock's beat 0 (a tap series' first tap or a Resync is a downbeat): Bar is the next multiple of 4 beats, 4 bars of 16. A launch exactly on a boundary waits for the next one. A transition's length turns into seconds at the tempo when it starts.
- **One launch waits at a time.** A new launch replaces the waiting one; launching the live scene calls it off. A launch landing mid-transition ends that one at once.
- **Selecting is arming.** The selected scene is always built (the preview shows it), so launching it costs nothing on the render thread. A scene that isn't built is built first, then waits for the next boundary after it's ready: a short delay, never a hitch.
- **Warm cache.** The scenes last used (edited or launched) stay built, least recently used out first, as many as fit in half the video memory the system lets Velo hold (Windows says how much, and it shrinks when other programs need theirs), up to a dozen. Elsewhere Velo keeps up to four scenes at 1080p and one at 4K. On macOS their estimated render targets must also fit within a quarter of physical memory. This estimate counts shared targets once and includes feedback, history, shader buffers, mesh attachments and small card images. It excludes media assets, temporary adaptive copies and driver overhead. The live scene, one fading out, the waiting launch and the edited one are never evicted. The VRAM chip's hover says how many are built and what they take.
- **Opening a project.** Each scene is built once to picture its card (its shaders compiled, its files opened), one after another: that would make a big project stutter for its first minute, so it happens behind the loading screen ("Preparing the scenes · 5 of 20"), which leaves when they're all done, after two minutes at most, or at once on Esc or a click. Each picture is kept in Velo's data folder (`shots/`, a PNG named by a hash of all its scene is and the canvas size, the 400 last used): a project opened again shows its cards at once and builds nothing for them, so its loading screen leaves as soon as the engine and the audio are up, and only a scene changed since is pictured again.
- **Preview and Program.** When the selected scene isn't live, the engine renders it too, for the preview card (`PREVIEW · name`, with Launch and the countdown) and the Output node's viewer, while the outputs keep the live one.
- **Heavy here.** While a scene is edited, what a frame of it costs the GPU (every pass of its graph, timed as each node's cost is, [rendering.md](rendering.md)) is kept in this computer's preferences by the scene's id, not in the project: the same show is light on one machine and heavy on another. A scene whose last cost is over three quarters of a frame at the output's rate (the refresh of the display the first output is on, else the canvas's frame rate) says HEAVY HERE on its card, in the warning color; its hover gives the milliseconds and the frame's. The rest of the frame is the output's, the preview's and the interface's. A scene never edited on this computer has no badge. **Measure every scene** (a scene's menu, `Ctrl/Cmd Shift M`, `app.measure`) walks the editor through every scene of the project in turn, never the output: each stays edited until the engine has timed it, the first quarter second of timings is left out and the next second's are averaged into its cost, then the next. While a scene's files still load, or after it's built again, its timings start over: the graph timed must be the one that plays. The status bar says how far along it is; a scene that isn't built and timed in 10 s (one that doesn't build) is passed over. Esc, the command again or an agent's call (its edits go to the edited scene) stops it; done or stopped, the scene edited before is back in the editor and a toast says how many of those measured are heavy here. It times nothing new, only what the engine already times of the edited scene, so a GPU without timestamps can't measure, and the output can drop frames while a heavy scene is measured, as it can while one is edited.
- **A transition is the output's blit:** one pass that samples both pictures and mixes them straight into each output and the preview. Both scenes render while it runs.

**Autopilot.** The airplane in the scenes rail launches the next scene (in order, or at random but never the one going out) every 4, 8, 16 or 32 bars, or every so many seconds, a beat early so its own boundary lands on the turn; and, if asked, on a drop (the bass back after a breakdown, at most once every 4 bars: the bass of the last 0.4 s well over where it has been, which rises in 1.5 s and falls in 6, by 0.15 of the strongest it has been in the last half minute, so any input gain does; the level can't tell, the pads of a breakdown being as loud as the kick was); and, if asked (**On sections**, off to start with), when a new section of the music comes in, as a Section node hears it on the UI thread (graph.md §3): a drop at once, unless the autopilot turned in the last bar, a build, a breakdown or a chill not within 4 bars of its last turn. It takes turns among the scenes left in it (a scene's menu, "In the autopilot"; `scene.set_autopilot`), never a layer, and passes over those heavy here (above) at the output's rate, unless every scene it could turn to is: then it turns as if none were. There is no switch for this: a scene that is heavy here comes back into the turns once it is measured or edited light, or the output's rate leaves it room. It is off at every start; its settings are kept. A scene left out of it and launched by hand stays: the autopilot rests until another scene is launched or `0` (Auto) asks it back, which switches the autopilot on and every layer on, and launches its next scene if a left-out one is on the output. `D` (Drop) launches its next scene at once through a flash, heard drop or not, whether the autopilot is on or not.

**Silence scene.** One scene of the project may be the one the autopilot holds while the music stops (its popover's **When silent**; `scene.set_silence`; saved as the scene's `silence: true`, which an older Velo skips). While the autopilot is on and everything heard has stayed under the Audio In's gate (-60 dB to start with) for `silence_s` seconds (8 to start with, a preference beside the autopilot's others), it launches that scene its own way and takes no turns; the first hop over the gate launches the scene that was out before, on its boundary (or the next turn, if it's gone or the silence scene was already out). A scene launched by hand meanwhile is left alone. No input, or one that stalled, is silence too. The silence scene takes no turns of its own; the autopilot off, it never goes out by itself.

**Layers.** A scene's menu makes it a layer (`scene.set_layer`): always on top of, or always underneath, whichever scene goes out, a title, a logo, a background. Its blend says how it goes with the rest: Over (through its transparency; the program is solid, so under it only Add, Screen or Multiply show), Add, Screen (lights on black, the default) or Multiply (darks on white). Layers render every frame, are never evicted, and are composed onto the program before it goes anywhere (outputs, Spout and NDI, the preview); the scene card says ON TOP or UNDER. Launching a layer (its number key, a controller) switches it on or off, fading over half a second: that is the engine's state, like the live scene, not saved. The autopilot turning the scenes under a layer of words is a regia in two scenes, each costing only what it shows.

**Effect layers.** A layer on top can process what is under it instead of covering it: a strobe, a glitch, a shake or a warp over everything, on one key. Its graph starts from a Live node whose source is **What plays under this layer** (`program` in the file), goes through any effects into the Output, and its blend is Over: the processed picture shows in place of what is under it, and switching the layer still fades over half a second, from the picture as it is to the processed one.

- **What it reads.** When the layers are put together, the engine keeps what is under each such layer (the program and every layer before it) in a picture of the layer's own, just before the layer goes on; the layer's graph reads it the next frame. So the processed picture is one frame late, and it is never the layer's own picture: nothing feeds back.
- **Several at once** stack, in the scenes' order: each reads what the one before it made.
- **Off but selected**, the layer is given the program as it goes out (every layer that is on included), so its preview and its card show what switching it on would do.
- **Anywhere else** the source is black, because nothing is under it: in a scene launched like the others, in a layer underneath, and in a layer on top that went out as the scene (the selected one does at start).
- **Cost.** One canvas-sized picture of video memory for the layer and a copy into it a frame. A project with no such node pays nothing.

## 4. Controls that touch scenes

| Gesture | Bindings |
|---|---|
| Launch scene n | Keys `1` to `9`; right-click a card, Launch; a MIDI note, CC or Program Change; a key bound to it |
| Launch the selected scene | A tap of `Space` (a hold with a drag pans the canvas); the preview card's Launch; MIDI; a key bound to it |
| Recall a variation | Click it on the deck; MIDI; a key bound to it |
| Morph to a variation | Shift+click it (one bar) |

Controllers drive the scene on the output, not the selected one: macros and variations from MIDI go to the live scene. After a launch a knob that no longer matches its macro is in **pickup** until it crosses the value (or jumps, per binding); see [control.md](control.md) §2.

## 5. Not yet

A setlist or cue list; durations in seconds and 8-bar quantize; transitions of your own (shaders with two inputs and a `progress`); a manual T-bar; launch thumbnails; scene import and export between projects.
