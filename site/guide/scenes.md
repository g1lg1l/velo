# Scenes and launching

A **scene** is one look you can launch: "Intro", "Build", "Drop". Each scene has its own graph, so two scenes can be built completely differently. The scenes panel on the left shows a card for each, with a live thumbnail.

<figure>
  <img src="/shots/scenes.jpg" alt="Two scenes: Intro live, Drop selected and previewed, its launch set to four bars with a Crossfade" />
  <figcaption>Intro is live; Drop is selected, shown in the preview and ready to launch on four bars.</figcaption>
</figure>

## Making scenes

- The **+** at the top of the scenes panel starts a new scene from a template: **Velo**, **Tunnel**, **Kaleido Bloom**, **Pulse Rings** or **Liquid**. Each is a small patch already moving with the music, with named macros. <kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>N</kbd> makes an empty one.
- Double-click a card to rename it, or press <kbd>F2</kbd>.
- Right-click a card for more: launch it, duplicate it, give it an icon, delete it (<kbd>Ctrl</kbd> <kbd>Backspace</kbd>).
- The green **Shared signals** entry at the top isn't a scene: it holds the signal nodes every scene can use, such as one kick for the whole show ([Signals](./signals#shared-signals)). It never goes out on its own.
- **Keep in My scenes**, on a card's right-click menu, keeps the scene and its files for every show: it's in the **+** menu from then on, with its picture. A scene file from someone else goes in that folder too (**Show the folder**), or drop it on Velo's window.
- **File → Import Scenes** brings every scene of another show into this one, with the shared signals they use.
- A card that says **HEAVY HERE** was too much for this computer's GPU the last time you edited it: it took more than three quarters of a frame at the output's refresh rate, so it may drop frames. Hover it for the numbers. This is kept per computer, not in the show. To check a whole show on a new computer, right-click any card and pick **Measure every scene** (<kbd>Ctrl</kbd> <kbd>Shift</kbd> <kbd>M</kbd>): each scene goes into the editor for a second or two while the output plays on, then you're back where you were, with a count of the heavy ones. <kbd>Esc</kbd> stops it.

## Live and selected

Two scenes matter at any moment:

- The **live** scene is the one on the outputs. Its card says LIVE.
- The **selected** scene is the one on the canvas, the one you're editing.

When they're different, Velo renders both: the outputs keep the live one, and the preview shows the selected one, marked `PREVIEW`, with a **Launch** button. When they're the same, the preview says `LIVE`. You can build the next look while the audience still sees this one.

## Launching

| To launch | Do |
|---|---|
| Scene 1 to 9 | Press <kbd>1</kbd> to <kbd>9</kbd> |
| The selected scene | Tap <kbd>Space</kbd> (holding it pans the canvas), or click **Launch** on the preview |
| Any scene | Right-click its card and choose **Launch** |
| From a controller | Learn a pad on a scene card, or send a program change ([MIDI and OSC](./midi-osc)) |

Launching the live scene again calls off a launch that's waiting.

## When it starts

With no node selected, the inspector shows the scene's **Launch** settings: how this scene comes in.

- **Starts on**: **Now**, the next **Beat**, the next **Bar**, or the next **4 bars**. A launch waits for that boundary and its card shows a countdown ring. The grid counts from the tempo's first beat (a tap series' first tap, or a resync), so bars land where the music's do.
- **Transition**: how it replaces the live one.
- **Beats**: how long the transition lasts, 1 to 32 beats.

One launch waits at a time: a new one replaces it.

## Transitions

| Transition | What you see |
|---|---|
| **Cut** | The new scene at once |
| **Crossfade** | One picture fading into the other |
| **Wipe** | A soft edge sweeping across |
| **Zoom** | Each picture read nearer or further as they swap |
| **Glitch** | Blocks turning over at random, colors split |
| **Flash** | Through white |
| **Luma** | The new scene's light parts first, its darkest last |
| **Dissolve** | Pixel by pixel, each at its own moment |

Every transition but Cut takes the length in beats. During it both scenes render, and the mix happens in the same pass that draws the outputs, so it costs almost nothing extra.

## Autopilot

The airplane at the top of the scenes panel turns on the **autopilot**, for nights when you can't drive the visuals yourself. While it's on, Velo launches the next scene by itself:

- every **4, 8, 16 or 32 bars**, or every so many seconds;
- in order, or at random (never the scene that's going out);
- and, if you ask, **on a drop**: when the bass comes back after a breakdown, at least 4 bars after the last drop. It listens to the bass, not the volume, so a breakdown as loud as the rest still counts;
- and, if you ask, **on sections**: when a drop, a build, a breakdown or a chill comes in, as the Section node hears it.

The autopilot skips scenes marked **HEAVY HERE**, unless every scene it could turn to is heavy. The autopilot launches a beat ahead, so each scene's own boundary lands on the turn. It's off every time Velo starts; its settings stay.

**When silent** picks a scene to hold while the music stops: a DJ changeover, the minutes before the set. After that many seconds of silence (8 to start with; silence is everything under the Audio In's gate) the autopilot launches it, takes no turns while it lasts, and when the music returns launches the scene that was out before, each launch on its own boundary. The silence scene is saved with the project and takes no turns of its own; with the autopilot off it never goes out by itself.

## The timeline

The **Timeline** tab, in the top bar beside Live, plays your scenes in an order you choose, on the beat, and can turn them into a movie.

<figure>
  <img src="/shots/timeline.jpg" alt="The Timeline: scenes as blocks with their pictures on a ruler of bars, a loop over three of them, the macros' lines, and the track's wave with its intro, build, drop and break; above, the scenes to drag in, the picture on air and the settings of the block picked" />
  <figcaption>A show on its track: the loop plays three blocks three times, and the block picked is set on the right.</figcaption>
</figure>

- **Build it:** drag scenes onto it from the list, or press **+**. Drag a block to move it, its right edge to stretch it. Cut, double or remove the one you picked with the keys in the bar (or <kbd>Ctrl</kbd> <kbd>D</kbd> and <kbd>Del</kbd>).
- **Set a block:** click it, and the panel on the right shows it. Choose how long it stays (1 to 64 bars, or **Until the drop**) and where its macros go: left as they are, where the knobs are now, one of the scene's variations, or values you set one by one. With **Glide** they travel there over the block instead of all at once.
- **Repeat a part:** drag in the lane under the ruler, over the blocks to repeat, and click it to set how many times they play before the timeline goes on.
- **Put a track under it:** pick an audio file in the **Music** track. Velo finds its tempo and its first beat; if bar 1 isn't on the beat, drag the wave until it is. The timeline then plays the track and stays on it.
- **Or record it:** press the round **Rec** key, launch scenes and turn macros, then press it again. What you played becomes blocks at the end, ready to adjust.

**A show from the music.** With a track under it, the timeline marks its parts: intro, build, drop, break. Click the **Music** track's settings, then **Lay out my scenes**: your scenes go on the parts, the same one at every drop, ready to adjust. Or **Ask the AI for a show**: Chat opens with the parts written down; add the mood you want and send.

**More timelines.** The tabs over the tracks are timelines: one a song, one an act. **+** adds one; right-click a tab to rename, double, move or delete it. The key beside Hold says what happens at the end: start over, stop, or go on to the next timeline.

Click the ruler to put the playhead somewhere, or move it a bar at a time with <kbd>←</kbd> and <kbd>→</kbd>; <kbd>Home</kbd> takes it back to the start. Right-click a block to play from it, double it, loop it or remove it. Pinch, or hold <kbd>Ctrl</kbd> and scroll, to zoom; the arrows key fits the whole timeline again. Drag the top edge of the tracks to make them taller.

Play and pause it with <kbd>Space</kbd> in its tab, or with <kbd>Q</kbd> from anywhere: in Live, its keys are over the scenes. You always lead: launch another scene and the timeline pauses, and <kbd>Q</kbd> picks up the block it was on. Over a track the music goes on instead, and your scene stays until the next block. <kbd>K</kbd> holds the current block for as long as you want.

The timeline is saved with the project; the track stays where it is on your disk, and Velo asks for it if it isn't there when you open the project. Playing it moves the macros for real, so the project shows as changed.

### Make a movie of it

Press **Export**, choose the framing (whole, 9:16, 1:1 or 4:5) and **Export the movie**. The timeline plays through once from the start, on the output too, so it takes as long as it lasts. The movie starts and ends with it and has your track as its sound. It lands where [recordings](/guide/outputs#recording) do, and needs ffmpeg like they do.

## Layers

A layer is a scene that stays over or under whichever one goes out: a logo, a texture, a haze. The **Layers** panel (<kbd>Ctrl</kbd> <kbd>Alt</kbd> <kbd>J</kbd>, or the stack at the top of the scenes) shows them as they pile up, with the scene on air in the middle.

- Drag a scene from the list into it to make it a layer; drag layers over or under each other.
- Each has a fader for how much of it shows, a blend (Over, Add, Screen, Multiply) and an eye to switch it off.
- Right-click a fader to learn it on a knob of your controller.

## Never a hitch

The selected scene is always built, so launching it is instant. A scene that isn't built yet is built first, in the background, and launches on the next boundary after it's ready. The last few scenes you used stay built, so going back and forth is instant too.
