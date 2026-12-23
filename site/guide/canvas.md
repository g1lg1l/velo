# The canvas

The canvas is where you work: the selected scene's graph on an endless plane. It works the way TouchDesigner does, with Figma's feel for moving around. Every node is a card that shows what it makes, and wires carry pictures from outputs to inputs.

<figure>
  <img src="/shots/macros.jpg" alt="A patch on the canvas: Noise, Gradient and Shapes through Kaleido, Color, Transform and Displace, blended and fed back into the Output" />
  <figcaption>A scene's graph: generators on the left, the Output last.</figcaption>
</figure>

## Moving around

| To | Do |
|---|---|
| Pan | Hold <kbd>Space</kbd> and drag, or drag with the middle button, or scroll |
| Zoom | <kbd>Ctrl</kbd> and scroll (<kbd>Cmd</kbd> on a Mac), or pinch |
| See every node | <kbd>H</kbd> or <kbd>Shift</kbd> <kbd>1</kbd> |
| Zoom to the selection | <kbd>Shift</kbd> <kbd>2</kbd> |
| Zoom to 100 % | <kbd>Shift</kbd> <kbd>0</kbd> |
| Zoom in or out | <kbd>Ctrl</kbd> <kbd>=</kbd> and <kbd>Ctrl</kbd> <kbd>-</kbd> |

The zoom eases about the pointer, up to 8 times, and never further out than the view that shows every node. The zoom menu sits in the canvas's bottom right corner.

Drag the floating preview to move it. Drag its lower left corner to resize it, or double-click that corner to return to automatic sizing. The small light beside **LIVE** follows the beat. Press <kbd>P</kbd> to hide or show the preview.

## Studio and Live

Choose a workspace in the top bar. **Studio** keeps your canvas, editor selection and panels. **Live** is for playing: what's on air, what's next, and the scenes as large pads. **Timeline** lays the show out in time (see [Scenes](/guide/scenes#the-timeline)). Switching workspaces keeps the current scene on air.

<figure>
  <img src="/shots/live.jpg" alt="The Live view: the picture on air with Freeze and Blackout, the next scene with its transition, a fader, Cut and Take; the scenes as large pads, the layers under them, and the macros and the autopilot along the bottom" />
  <figcaption>Live: Velo is on air, Tunnel is next, and two layers are on.</figcaption>
</figure>

In Live, the large monitor shows the output including layers. Under it, **Next** previews the next scene on its own. By default, the preview follows project order, skipping layers and the silence scene. Click the eye on a scene to prepare it without changing the output. Clicking the scene itself launches it with its own transition and timing.

Use the controls beside and below the preview to bring it on air.

- **Cut** switches immediately.
- **Take** runs the selected transition. Set its duration in beats and choose when it starts. A countdown marks a queued launch.
- Drag the fader to control the transition by hand. Release it to hold the mix. Drag back to the left or click **Cancel** to return to the original scene. Drag all the way right or click **Finish** to put the new scene on air. Autopilot pauses during a manual mix.

Click a layer to toggle it independently. Use the airplane button to configure Autopilot and its switch to start or stop it. The knobs and variation buttons along the bottom control the scene on air.

## Nodes

In Studio, **Full node previews** is on by default. Change it in **Preferences → Appearance**, the zoom menu or the context menu of a picture node. It applies to all picture nodes on this computer and leaves the video output unchanged.

With full previews off, each card shows the node's name, ON/OFF button, full-width picture, GPU time and measured fps. When GPU timing is available, a dot beside the fps compares this node's time to one output frame. Green means under half a frame, amber means at least half or an adaptively limited node, and red means a whole frame or more. At 60 fps one frame is 16.7 ms. The ½ mark means the node is updating every other frame.

With full previews on, a center crop of the picture fills the card. The edges soften behind the title and fps. The ON/OFF button stays in the same position. Select a node to see its GPU time. Signal nodes keep their meters in both views. The chevron opens parameters right on the canvas.

Round ports sit in curved openings along the card's edge. A pulse travels toward the picture input, and signal cables flash on a rising signal. Nearby grid dots light up around nodes and cables and move as you drag. If all nodes leave the view, click the arrow preview to fit the graph. Click or drag in the minimap above the zoom control to navigate. Zoom out for a simpler view. **BYPASS** passes an effect's first input through, **OFF** turns a node off without a picture to pass through and **NO SIGNAL** marks a missing picture input.

The groups in the node menu:

| Group | Nodes |
|---|---|
| **Generators** | Noise, Gradient, Shapes, Waveform, Shader (with 73 presets), Image, Video, Live (NDI, Spout and cameras in), Media List, AI Image, Text, Text List, Particles, Mesh |
| **Effects** | Transform, Kaleido, Color, Blur, Feedback, Displace, Opacity, Levels, Threshold, Edges, Channels, Crop, Polar, UV Map, Lookup, Freeze, Time Machine, Key, Luma Blur, Shader FX (with 68 presets, from Glitch and VHS to LED Wall, God Rays, Motion, Pixel Sort, Datamosh, Shatter, Tracker, Neon and Thermal) |
| **Composite** | Blend, Mask, Merge |
| **Control** | Switch, Grid, Mapping, Layer Stack |
| **Output** | Output |
| **Signals** | Audio In, Beat, Beat Kick, Band, Section, LFO, Time, Random, Probe |
| **Logic** | Remap, Math, Gain, Envelope, Counter, Sequencer, Sample & Hold, Toggle, Compare, Timer, Smooth, Quantize, Speed, Delay, Spring, Slope |

Each node's line in the menu says what it does, and the inspector shows its values once it's selected. Generators, effects and composites make pictures; signals and logic make numbers, which move values (see [Signals and jacks](./signals)).

**Text** shows its words as typed, except three that change by themselves: `{time}` is the time (21:05), `{bpm}` the tempo (128), and `{to 23:00}` counts down to 23:00 (4:59, or 1:04:59 over an hour). The countdown stays at 0:00 for six hours after, then counts to the next day's. Anything else in braces stays as you typed it. The time is local on macOS, UTC elsewhere for now.

**Time Machine** shows its input as it was a moment ago: up to 119 frames back, two seconds at 60 fps. Wire a Gradient into its map for a slit-scan: each row or column comes from its own moment, the dark parts now, the bright ones further back. Any picture works as the map, a shape or a noise too. It keeps those frames at a quarter size, about 124 MB of video memory at 1080p, so what it shows from the past is a little softer than the input.

**Image** and **Video** play a clip at its own speed, or, with **Length** set to a number of bars, make each pass through it last that many bars of the tempo, starting on a bar: it stays on the beat when the tempo changes. **At the end** loops it, holds its last frame, or stops it (nothing shows); a **Cue** plays it again.

### Adding one

- <kbd>Tab</kbd> opens the node menu. Type to search, <kbd>↑</kbd> <kbd>↓</kbd> to choose, <kbd>Ctrl</kbd> <kbd>Tab</kbd> to move between groups, <kbd>Enter</kbd> to add, <kbd>Esc</kbd> to close. A search dims the groups it leaves empty.
- With a node selected, the new one is added after it and wired from it. Its footer in the menu says which node it will follow.
- Double-click the empty canvas to add a node where you clicked.
- Drag a wire out of an output and let it go on empty canvas: the menu opens, and the node you pick is wired from it.
- Drop a picture, a GIF or a folder of frames on the window to add it as an Image node; several files at once come in together. An ISF shader (`.fs`, `.frag` or `.glsl`) dropped the same way becomes a Shader node.
- A show keeps its pictures, movies and fonts where they are on disk. If some aren't there when it opens (another computer, a drive renamed), Velo says how many, and their nodes show black. **Find them…** on that message, or **File → Find missing files…**, searches a folder you pick and its folders for files of the same names, and points the nodes at them, in one undo step. Hidden folders are skipped, and the search stops after 50,000 entries: pick the folder nearest the files.

### Changing one

- Click a node to select it; <kbd>Shift</kbd> and click to add to the selection; <kbd>Esc</kbd> to deselect.
- Double-click a node, or click its name in the inspector, to rename it.
- <kbd>E</kbd> turns the selection off or on, as does a card's power button. A picture node that's off passes its first input through (black if nothing is wired in); a signal that's off moves nothing. The Output stays on.
- <kbd>Ctrl</kbd> <kbd>D</kbd> duplicates the selection, <kbd>Delete</kbd> deletes it.
- <kbd>Ctrl</kbd> <kbd>C</kbd> copies the selection and <kbd>Ctrl</kbd> <kbd>X</kbd> cuts it. <kbd>Ctrl</kbd> <kbd>V</kbd> pastes it at the pointer, in this scene or another: values, files and the wires among the nodes come along. A wire to a node that stayed behind is left out; a signal's line from one stays if that node is in the scene it lands in. Undo takes the paste back in one step. While you type in a field, these keys copy and paste its text.
- Right-click a node for its menu: **Parameters** (its values dropped down on the canvas), **Rename…**, **Duplicate**, **Turn off**, **Replace with…**, **Edit as shader**, **Disconnect** and **Delete**.
- **Replace with…** turns a node into another kind where it stands. Its values and links stay where they fit.
- **Edit as shader** turns a built-in node (Noise, Gradient, Shapes, Waveform, Mask or an effect other than Feedback) into a Shader or Shader FX running the built-in's own code, so you can change it from there. Its name, values, links, macros and bindings stay. Undo brings the built-in back.
- Every node shows what it costs the GPU, in milliseconds, in its footer.

## Wires

Drag from an output (on a card's right edge) to an input (on the left edge), or back from a free input to an output. Near a port the wire may go into, a bubble grows round it and the wire's end melts in; the nodes it can't go into fade. Let go there and it snaps in.

While you drag it, the wire hangs loose between its port and the pointer and swings as you move. Hold <kbd>Shift</kbd> and it goes rigid, in the shape it will have once it's plugged in (a curve, or with **Traces** on, a trace).

An input takes one wire: wiring another into it replaces the first. To unplug a wire, drag its end out of the input and let it go on empty canvas: it springs back into its output.

Click a wire to open its popover: where it comes from and which input it goes into, both changeable, **Insert a node** to put one in between, and **Remove**.

## The toolbar

The bar at the bottom of the canvas, from the left:

| Button | What it does |
|---|---|
| The scene's name | Which scene's graph this is |
| **+** | Add a node (<kbd>Tab</kbd>) |
| Split | The picture beside the nodes, under them, or off (<kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>P</kbd>) |
| Zoom to fit | Every node in view (<kbd>H</kbd>); a scene opens this way, and stays fitted as the window changes until you pan or zoom |
| **Arrange** | Lays the graph out for you |
| **Tie** | Turns a plain drag into a line that ties cables ([Cable ties](./cable-ties)) |
| **Traces** | Cables as a circuit's traces, straight runs and 45° turns, to lay out by their bends; off, soft curves |
| **Eye** | Hides the nodes: the picture alone behind them |

### Arrange

Arrange lays the graph out left to right: signals first, the Output last, each node level with what it's linked to, so linked nodes stay close. A node nothing feeds goes just before the first one it feeds. A group stays together: its nodes are laid out inside its frame, and nothing else lands in it. The nodes slide into their places, and the whole move is one undo step.

Arrange lays the cables out too. A cable that would run under a column of cards gets a lane between them instead, held there by a tie where it comes in and one where it goes out; a cable into a card narrower than its column gets a bend, so it climbs in the gap between the columns and comes in level. The ties and bends that were there are made again: after the nodes moved they held nothing in place. With curved cables, it also ties the cables that leave one output or meet at one node.

## Keeping a big graph in order

- **Groups.** Select a few nodes and press <kbd>Ctrl</kbd> <kbd>G</kbd> (or right-click one, **Group**): a frame goes round them, with a name. The frame follows its nodes. Drag its title to move them all, click it to select them, double-click it to rename, right-click it to ungroup. A group changes nothing in the picture.
- **Notes.** Right-click the empty canvas, **Write a note here**: words straight on the canvas, a title over a part of the graph or a note to self. Drag a note to move it, double-click it to edit, right-click it for its size (Large, Heading, Label) or to delete it. Click a note to choose it: it gets an outline, and the Inspector shows its words, size, font (Inter or Mono), **Bold** and **Italic**. Delete takes it off.
- **Bends.** Double-click a cable (or right-click it, **Add a bend here**): it gets a point there, to drag it round whatever is in its way. Double-click the point to take it off. A bend is a [cable tie](./cable-ties) holding one cable, shown as a small dot of the cable's colour where it holds it, turned or straight. With the toolbar's **Traces** on, a cable turns at its bends and runs level, upright or at 45° between them: put two bends level or one above the other for a straight run, anywhere else for a 45° slope. A bend you drag lines up with the ports its cable joins and with its other bends when it comes near; hold <kbd>Alt</kbd> to put it anywhere.

### Hide the nodes

The eye hides every card and wire, so the canvas shows the scene's picture alone, full size behind where the nodes were. Click it again to bring them back.

## Split and panels

Split shares the window between the nodes and the picture: beside them, under them, or off, with the edge dragged to share it. Split, the inspector docks at the nodes' edge.

The panels around the canvas each hide with a key: <kbd>Ctrl</kbd> <kbd>B</kbd> the scenes, <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>B</kbd> the inspector, <kbd>Ctrl</kbd> <kbd>J</kbd> the macros and sources, and <kbd>&#92;</kbd> all of them at once. <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>B</kbd> puts the inspector in a window of its own.
