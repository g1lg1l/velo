# Outputs

The picture of the live scene goes out through the **Output** chip in the top bar: fullscreen on one display or several, in a window, or to other apps through Spout and NDI.

## A display

Click **Output** and pick a display. Each one is listed with its name, its size and its refresh rate, for example `Display 2  1920×1080 · 60 Hz`.

The picture fills that display in a borderless stage window, above other windows, with no interface and no cursor on it. Its shape is kept: if the display's shape differs from the picture's, you get bars on two sides, never a stretched picture.

Each display in the menu is a switch: pick another and the picture goes there too, as many as you have plugged in. An open one has a tick and a cross: the cross closes it, **Close output** (**Close every output** with several) closes them all. Clicking an open one never closes it, so a misclick on stage can't put a projector out. <kbd>Esc</kbd> on an output closes only that one, and only when it has the keyboard.

The outputs you leave open come back the next time Velo starts, on the same displays. One whose display isn't plugged in is skipped and tried again at the next start; one you close yourself is forgotten. Quitting while an output shows asks first, so a stray quit can't put the projectors out. With unsaved work too, it is one question.

On a display with 8 bits a color (most of them), the picture gets a faint noise of one step either way, new every frame, so slow fades in the dark don't show bands. Black stays black.

The menu holds where the picture goes and nothing else. Setting a projector up has its panel (below), recording its button in the top bar.

Two projectors of the same model have the same name: the menu tells them apart from left to right, as `EPSON PJ` and `EPSON PJ (2)`.

**Window** in the same menu puts an output in an ordinary window too, handy for checking it on one screen.

## Setting the outputs up

**Set up the outputs…** in the Output menu (<kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>K</kbd>, <kbd>Cmd</kbd> on a Mac) opens a panel over the canvas that stays open while you look at the wall; drag it by its bar wherever it's out of the way. With two or more outputs open, its row of names at the top picks the one you set up, the last opened to begin with. Its cross, the same keys or <kbd>Esc</kbd> on the output close it.

- **Crop** shows only a part of the picture on this output, in percent: X from the left, Y from the top, W its width and H its height. For two projectors side by side, set the canvas twice as wide (3840×1080), then pick **Left half** for one output and **Right half** for the other: each shows its half, at its full resolution. **Whole** puts all of it back.
- **Rotation** turns the picture a quarter at a time: 90° or 270° for a screen hung on its side, 180° for a projector hung upside down from the ceiling.

The cropped, turned picture keeps its shape on the output, with bars if the display's shape differs. The test pattern isn't cropped or turned: it shows the projector itself. Every output shows the same live scene; the crop picks the part.

Spout, NDI and the recording always take the whole picture, unturned.

## Fitting the picture to the screen

A projector hung off to the side, or a cloth that isn't square, makes the picture land as a slanted shape that spills past the screen. While the setup panel is open, the output it sets up has a handle on each corner of the picture:

- **Drag each corner** to where that corner of the screen is. The picture follows in perspective, black around it.
- For the last pixel, click a corner and nudge it with the **arrow keys**, one pixel at a time (ten with <kbd>Shift</kbd>). <kbd>Tab</kbd> picks the next handle.
- Turn on the **Test pattern** in the panel while you do it: it is pinned too, and its circle and square cells show when the corners are right.
- **A curved screen**: between the corners are five more handles, the middle of each edge and the middle of the picture, on a grid drawn over it. Drag them to bend the picture onto the curve; it bends smoothly through them, and they move with the corners. **Flatten the grid** in the panel straightens it again.
- **Draw a mask** (in the panel) blacks out a shape over the picture, so no light falls on the DJ or past the cloth: click its points on the output, then <kbd>Enter</kbd> or click its first point again. Masks can be any shape. Drag their points to change them; click inside one and press <kbd>Delete</kbd>, or use its bin in the panel, to remove it. **Soft edge** fades the black in from the mask's edge.
- **Edge blend**, for two projectors whose pictures overlap so they read as one: crop each to its part with the overlap in both, line them up, then set how far in from each edge the picture fades (**Left**, **Right**, **Top**, **Bottom**, in percent of the output). Where one fades out the other fades in, and the overlap is as bright as the rest. **Gamma** is the projectors' own, 2.2 for most: raise it if the overlap still looks darker than the rest, lower it if brighter. For example, two projectors side by side whose pictures overlap by a tenth of the canvas: crop the left one to X 0, W 55 and the right one to X 45, W 55. The overlap is 18% of each (10 of 55), so set Right to 18 on the left one and Left to 18 on the right one.
- <kbd>Esc</kbd> on the output ends it, and closes the panel. **Reset the projection** puts the whole picture back square and flat, unturned, with no masks or edge blend.

While you adjust, the preview shows the output as it lands, handles and all. The crop, rotation, corners, grid, masks and edge blend stay with this computer, one set for each display, not with the show: plug into the same projector next week and they are as you left them. Spout and NDI still send the picture square; the app on the other end maps it.

If a projector is unplugged, its output closes and the picture keeps running; Velo tells you. Plug it back in, at the same place among the displays and at the same resolution, and its output opens again by itself, with its corners, masks and crop. Closing outputs by hand in the meantime stops it waiting. A GPU driver reset is recovered from too.

## Mapping onto a box, panels, a window

Fitting the picture to the screen moves the whole picture. To put a different picture on each face of a thing, use a **Mapping** node (Control group) before the Output. It has up to sixteen **surfaces**, each a quad of four corners or a triangle of three, and input 1 fills surface 1, input 2 surface 2, and so on.

- Wire a picture into an input and its surface is there. Or click **Open the editor** in the node's inspector and add surfaces with **New quad** and **New triangle**: one with nothing wired shows white, so you can place it first and wire it later. The bin on a surface's row removes it.
- **In the editor**, drag a surface's corners over the pictures. Let a corner go beside another surface's corner and the two join, so a box's faces meet with no gap. The arrows move the picked corner a pixel (ten with <kbd>Shift</kbd>) while the pointer is on the map, and **X** and **Y** take its place in pixels. **Quad** and **Triangle** change the picked surface's shape.
- **On the outputs**: while the editor's **Corners on the outputs** is on, every output shows the surfaces' edges and corners, the picked corner larger. Drag a corner there with the mouse, looking at the thing itself. The arrows nudge the picked corner a pixel of that output (ten with <kbd>Shift</kbd>), <kbd>Tab</kbd> picks the next, <kbd>Esc</kbd> ends. It works through that output's crop, rotation and corners; where its grid bends the picture, the corner lands a little off, so flatten the grid while you map. Every move undoes with <kbd>Ctrl</kbd> <kbd>Z</kbd>.
- **Outlines** in the inspector keeps the edges and corners on the picture without the editor.

The surfaces can move with the music, from the node's parameters, all off at first:

- **Chase** lights the surfaces one at a time and darkens the rest by its amount. **Chase order** is forward, back, bounce or random; **Chase beats** is how many beats each one stays lit.
- **Flash** turns every surface white on the kick.
- **Trace** runs a light round each surface's edge, once every **Trace beats**.

A surface with nothing wired is plain white light, so a chase or a flash over a few of them needs no picture at all. Like any value, the amounts take a signal: drag Kick onto Flash's slider, or an LFO onto Chase.

## The picture's size

With no node selected, the inspector shows the **Canvas**: the size and frame rate every output renders at, Full HD at 60 frames a second unless you change it. Pick a preset or type the width, height and FPS.

## Syphon, Spout and NDI

Under **SHARE** in the Output menu:

- **Syphon** (Mac) sends the picture to other apps on this Mac: Resolume, MadMapper, VDMX, OBS, TouchDesigner, Millumin. It shows up there as a Syphon server called Velo, nothing to install.
- **Spout** (Windows) sends the picture to other apps on this computer: Resolume, TouchDesigner, OBS, MadMapper. It shows up there as a Spout source called Velo, about a frame late.
- **NDI** sends it to any computer on the network with an NDI receiver: OBS, vMix, NDI Studio Monitor. It needs the free NDI runtime installed on this computer.

The share sends the program at full size, whatever the display does.

## Recording

The dot in the top bar, beside Freeze (<kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>R</kbd>, <kbd>Cmd</kbd> on a Mac), records what the outputs show to an MP4 in your Movies folder (Videos on Windows and Linux), under `Velo`, at the canvas's size and frame rate. It turns red and counts how long it's been; again, or the same keys, stop it. On a narrow window it moves into the Output menu with Freeze and Blackout. Blackout, Freeze and the test pattern are recorded as the outputs show them.

The sound Velo hears goes in too: the computer's, an app's, a microphone's or the audio file's, put as late as **Speaker lag** says, so it lines up with the pictures as it did in the room. For a silent movie, right-click the dot and untick **With the sound Velo hears**.

Recording needs [ffmpeg](https://ffmpeg.org). Velo uses the one on the computer if there is one (`brew install ffmpeg` on a Mac, `winget install ffmpeg` on Windows, your package manager on Linux). If there isn't, the first recording asks before downloading one: about 28 MB on a Mac, 119 MB on Windows, 33 MB on Linux (x86-64), a pinned build checked against its published checksum, kept in Velo's own folder and used from then on. Nothing is downloaded unless you say so. On a Mac it encodes on the GPU. Quitting Velo while it records finishes the movie first.

### Framing for phones

Right-click the dot and pick a **Framing**: **Whole picture** (as it starts), **9:16** for stories and reels, **1:1** or **4:5** for a feed. The movie keeps that part from the middle of the picture, at the canvas's resolution: a 1920×1080 canvas gives 606×1080 in 9:16. Stills keep the same part. It's set before a recording starts and stays the same until it ends.

### Stills

The picture button beside the dot (<kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>S</kbd>) saves the output's next frame as a PNG at full size, in the same folder as the recordings. Its name is the project's and the time (local time on a Mac, UTC elsewhere). A message says where it went. It works while a recording runs, and it needs no ffmpeg.

### Replay

Turn on **Keep the last minute (replay)** in the dot's right-click menu, and Velo keeps the output's last minute, with its sound, ready to save. Something good just happened: **Save the replay** (the clock button beside the dot, or <kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>R</kbd>) writes it as an MP4 beside the recordings, named by the time. It holds up to the last couple of seconds before you pressed, and saving it doesn't stop it.

- The replay runs where a recording would: while it's on, the dot doesn't record, and while a recording runs, the replay can't start. Turn one off for the other.
- It writes short pieces of the movie to a folder in the system's temporary files, overwriting the oldest, and keeps the sound in memory (about 24 MB). Turning it off or quitting Velo deletes them.
- It's only on a Mac, where the GPU encodes it: on Windows and Linux it would take several CPU cores all show long, and the menu says so.
- The sound and the framing are the ones set when it's turned on.

## On stage

| Key | What it does |
|---|---|
| <kbd>B</kbd> | **Blackout**: the outputs go black, again to come back. The chip turns red while it's on |
| <kbd>F</kbd> | **Freeze**: the outputs hold the last picture while the scene runs on underneath, again to let go |
| <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>T</kbd> | **Test pattern**: square cells, a circle that shows any stretch, the middle crossed, the edge, color bars and a grey ramp, for lining up a projector |

Blackout and Freeze have their own buttons in the top bar (in Live, large ones by the monitor; in the Output menu on a narrow window), the test pattern its switch in the setup panel. Blackout, Freeze and the tempo can also be bound to a controller or sent by OSC.

**Accent color.** In **Preferences → Appearance**, pick a swatch or open the color picker. The accent follows you across themes, with brightness adjusted for contrast. Reset restores the current theme’s default. Signal colors and video output stay independent.

**Stage theme.** In a dark club the laptop lights up your face. <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>L</kbd> (<kbd>Cmd</kbd> on a Mac), or the switch in **Preferences → Appearance → Theme**, turns the interface near black: dim grey text, an amber accent by default, warnings yellow and errors red, and the preview and scene pictures at about two thirds of their brightness. The output isn't touched. It stays on until you flip it back, to the theme you had.

**Projector lag.** A projector shows the picture a little after it's drawn, often 30 to 100 ms, so on the wall the beat lands late. In the setup panel, set **Projector lag** to that delay: everything that moves on the beat (launches, transitions, the Beat, LFOs, sequencers, a Media List's turns) is drawn that much early and lands on time. Clap along with a scene that flashes on the beat and raise it until the flash is on your clap. What the music itself moves (a kick heard, the bass) can't be drawn before it's heard, so it stays a little late. The setting stays with this computer, not with the show.

**Speaker lag.** Bluetooth speakers play the computer's sound 100 to 300 ms after Velo hears it, so the pictures run ahead of the music. In the audio menu (the sound's chip, top left), set **Speaker lag** to that delay: what Velo hears of the computer's sound, of one app or of an audio file waits that long, and everything the music moves lands with the sound. Raise it until a kick's flash is on the kick you hear. A microphone hears the room as it is and isn't held back. The setting stays with this computer too.

## Lights

Velo can light the room in the colours of the picture. You need DMX fixtures on an Art-Net node, on the same network as this computer.

1. **Output → Lights…** (<kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>L</kbd>), and **+** for each fixture.
2. Set its universe, its address and its kind (RGB, RGBW, with a dimmer or not), as on the fixture itself. **Hold** the bulb to light it white and find it in the room.
3. Drag its square on the picture: it takes the colour of what's under it. Or give it one colour of its own.
4. **Pulses with** makes it follow the kick, the bass, the beat or any shared signal.
5. Turn on **Send to the lights**.

Blackout and Freeze hold the lights too. Whether to send, and where, stays with this computer; the lights are saved with the show.

## Before the show

**Output → Check the show…** (<kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>C</kbd>) goes through everything that could go wrong tonight, worst first: files that are gone, shaders that don't build, scenes too heavy for this computer, no sound, no output open, a controller that isn't plugged in, lights it can't reach, a laptop on its battery. Each comes with the button that fixes it.

## The Output's grade

The **Output** node, last in every scene, grades what goes out: the displays, the shares and the preview alike. Select it to see its values in the inspector, or open them on its card with the chevron in its footer.

| Value | What it does |
|---|---|
| **Exposure** | Brighter or darker, in stops (from -3 to +3) |
| **Contrast** | Flatter or harder (1 leaves it) |
| **Saturation** | Grey at 0, richer above 1 |
| **Hue** | Turns every color round the wheel |
| **Colorize** | Tints the picture through a color you pick |
| **Invert** | Negative |
| **Vignette** | Darkens the corners |
| **Fade** | Fades to black |

Each is a value like any other: map the kick onto Exposure, or give Fade to a macro and you have a fader to black on your controller. At its defaults the grade leaves the picture exactly as it was.
