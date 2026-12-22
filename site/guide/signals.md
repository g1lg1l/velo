# Signals and jacks

Pictures travel on wires. Numbers travel as **signals**: the music's level and hits, the tempo, an LFO, a macro. A signal moves a value through a **mapping**, and you make one by dragging.

## Audio In

Audio In turns music into signals. The meter shows the current level and recent peak. Beside it, four lights track the beat through the bar at the displayed BPM. Each row pairs the current signal strength with a curve showing the last second and a half.

It puts out eight signals:

| Signal | What it follows |
|---|---|
| <span class="sig">Level</span> | How loud it is overall |
| <span class="sig">Bass</span> · <span class="sig">Mid</span> · <span class="sig">High</span> | The low end (under 150 Hz), the middle (to 2 kHz) and the top |
| <span class="sig">Kick</span> · <span class="sig">Snare</span> · <span class="sig">Hat</span> | The hits, as an envelope that jumps on each one and falls back (the snare counts claps too) |
| <span class="sig">Melody</span> | How much of the sound is tune rather than drums (with the hits in Model mode) |

Each signal is levelled on its own as the music goes, so a quiet track still moves things and a loud one doesn't pin them.

### What it listens to

Click the source in the Audio In header to choose what Velo hears. This changes the shared input for all scenes. The audio chip in the top bar and the inspector offer the same choices.

- **Computer audio**: whatever the computer plays, with no cables or virtual devices. This is the default.
- **Default input**: the system's microphone or line in.
- **Devices**: every input device, such as an audio interface, a mixer with USB audio or a microphone. Velo listens to its inputs 1 and 2. On an interface with more inputs, pick the pair the music comes in on under **Channels** (Inputs 3–4, say); it's kept with the device.
- **One app** (macOS 14.2 and later, Windows 11): just one app's sound, say Spotify, so notifications and calls stay out. An app shows up here once it has played something. Velo waits for the app while it's closed.
- **Play an MP3…**: a song from a file, played in a loop through your speakers. Handy to build a show when nothing else is playing.
- **Demo beat**: Velo's own loop, to see the pictures move right away. The **Audio In** card offers it too while no sound arrives. The next time Velo opens, it listens to your usual input again.

Picking the computer's or one app's sound also turns on **Follow the music**, so the tempo comes from what plays.

::: tip On macOS
macOS asks before Velo can capture the computer's sound. If the chip says **No sound: allow Velo**, its menu's first item, **Let Velo hear the computer…**, shows the way: **System Settings → Privacy & Security → Screen & System Audio Recording** (or **Microphone** for an input), allow Velo, then reopen it. Meanwhile the Audio In card says that no sound comes in.
:::

### Hits: Simple and Model

Select the Audio In to see how it finds the hits:

- **Simple** watches each hit's band rise, in dB. Its graph shows the rise and the threshold as a line: a hit where the curve crosses it. Drag the line to move it.
- **Model** uses a small drum network that runs live, trained on generated drums and a library of electronic music. Its graph shows the network's confidence and the line it fires at, which you drag the same way.

## The tempo

The tempo chip in the top bar shows the BPM and a dot on every beat. The tempo comes from one of these:

- **Tap**: click the chip on the beat, or press <kbd>T</kbd>. The first tap is a downbeat.
- **Typed**: the chip's menu sets the BPM by hand and puts the downbeat on now. Setting it by hand stops following the music.
- **Follow the music**: Velo hears the tempo and shows how sure it is. With **Beat 1 on drops** on as well, a drop after 8 bars or more without bass puts the bar's first beat on it, so launches and patterns line up with the music's bars.
- **Ableton Link**: shares tempo and bar with Live, DJ apps and phones on the same network. The chip says how many peers it found.
- **MIDI clock**: from any port, picked up when it arrives.

**Master speed**, at the bottom of the chip's menu, sets how fast every look moves: 1 as made, 0.5 at half time for a breakdown, 0 holds them still, up to 4. Only the looks' time changes: the beat, the bar and the music go on as they were, and moving the speed never makes the picture jump. The arrow puts it back to 1. Right-click it to learn a knob for it; a knob's middle is 1. It starts at 1 every time Velo starts.

The **Beat** node turns the tempo into signals: a hit on every beat and a ramp through the bar.

## Mapping a value

There are two ways to make a signal move a value, and they make the same link.

**From the deck.** Choose **Modulations** in the bottom deck to see the live sources and what they control. Drag one (say **Kick**) onto any slider in the inspector. The slider now shows the range the signal can take it to and where it is right now.

**From a signal's card.** Drag from a signal's output port (Audio In's Bass row, an LFO) onto any card. The card's values open in a list; pick one and a new jack slides out of the card's foot for it, the cable snapping in.

A value can follow several signals; they add up.

### Changing a link

Click a mapping's green chip under its slider, or click its cable on the canvas, to open its popover:

| Setting | What it does |
|---|---|
| **Value** | Which of the card's values it moves; **Move another value too** adds one |
| **Amount** | How far it moves the value, either way. <kbd>Alt</kbd> and drag on the slider sets it too |
| **Attack** | How fast the value rises when the signal does |
| **Release** | How slowly it falls back |
| **Invert** | Turns the signal upside down |
| **Remove all** | Takes the link off |

The envelope screen in the popover draws the attack and release, and the part a knob sets lights up as you point at it.

<figure>
  <img src="/shots/mapping.jpg" alt="A mapping's popover: Audio In's Kick moving Kaleido's Zoom by 50 percent, its envelope drawn, with Attack 5 ms, Release 150 ms and Invert off" />
  <figcaption>Kick moving Kaleido's zoom: 50 %, a 5 ms attack and a 150 ms release.</figcaption>
</figure>

## Jacks

A signal plugged into a card goes into a **jack** at the card's foot, one line each: where it comes from and what it moves, such as `Audio In · Mid → Smoke`. The whole card, jacks included, sits inside one border that glows with the beat.

### Moving a signal's cable

A signal's cable comes out of its jack like a wire:

- **Onto another card**: that card's values open. Pick one and the cable plugs in there; the old card lets go of it. It's one undo step.
- **Onto nothing**: the link is gone, and the cable springs back into its output.

## Shared signals

A show often reads the music the same way in every scene: one kick made of the bass and the beat, a pulse, how much energy there is, a drop. Instead of building those nodes again in each scene, build them once in the **shared signals**.

- **Shared signals** is the first entry in the scenes panel, in green. Click it and its canvas opens: add signal nodes with <kbd>Tab</kbd> (only signal nodes go there) and wire them as in any scene.
- Its nodes' outputs show up on the deck's sources, marked with a 📡. Drag one onto any slider, in any scene.
- They run once for the whole show, whichever scenes are on: the live one, one fading out, the layers, the one you edit. Two scenes crossfading on one shared kick pulse together.
- Change a threshold in the shared signals and every scene follows. Select a shared node to see what it moves in every scene, and change any of those links from there.
- A card moved by a shared signal dragged from the deck has a jack for it, with no cable on the canvas: its node lives on the shared canvas.
- To see it on the scene's canvas, add it as a node: press <kbd>Tab</kbd> and pick it under **Shared**. You get a card linked to the shared signal, with a cable to whatever it moves, and you can wire it into the scene's own signal nodes.
<figure>
  <img src="/shots/linked.jpg" alt="A scene's canvas with a linked card named Pump wired to a Kaleido; the inspector shows the shared signal, read by this scene only, Edit here off, its Math and Remap settings greyed out" />
  <figcaption>A shared signal in a scene: a linked card with its cable, its settings locked until Edit here is on.</figcaption>
</figure>

- Built something in a scene that every scene should have? Select its signal nodes (a whole group, or one), right-click and choose **Share with every scene**. They move to the shared signals, and a linked card stays in their place, wired as before.
- Want this scene to go its own way? Right-click the linked card and choose **Make local**: the scene gets its own copy of that signal and of what feeds it, and the other scenes keep the shared one.
- A scene whose sliders read shared signals through jacks alone can show them all as linked cards: open the command palette and run **Show Shared Signals**.
- A linked card's settings are locked: they belong to the shared signals. Turn **Edit here** on in its inspector to change them without leaving the scene. It tells you how many scenes read that signal, because the change reaches all of them.

<figure>
  <img src="/shots/shared.jpg" alt="The Shared signals canvas: Audio In feeding a Beat Kick named Pump, an Energy follower and their product, the shared signals entry lit at the top of the scenes panel, a scene playing in the preview" />
  <figcaption>The shared signals: one kick, one energy, for every scene.</figcaption>
</figure>

The shared signals can't be launched, made a layer or deleted. If you delete one of their nodes, the values it moved go back to where they were set; undo brings it back.

## Reading a signal's card

A signal node's card says what happens inside it. At the top, what it does with its settings, in a line (`trigger × in · silent under 0.20 · falls in 260 ms`). In the middle, the last second and a half on a grid from 0 to 1: what comes in as thin grey lines, the level it must cross as a dashed one, what it gives as the green curve running to its port. A Sequencer's steps and a Counter's places are a row of squares, the one it's on lit. In the foot, each input by name with its value, and what goes out in green.

<figure>
  <img src="/shots/signals.jpg" alt="Signal cards: Audio In wired into a Kick and an Energy follower, the Kick into a Pulse envelope moving a Noise, a sequencer stepping a counter every 4 bars; each card with its line, its grid and its values" />
  <figcaption>Each card says what it does, and draws what goes in and what comes out.</figcaption>
</figure>

## Other signals

Signals and logic nodes turn numbers into other numbers. A few to start with:

- **Beat Kick**: a kick on every beat, as strong as the bass, and none while the bass is under its threshold. It stays on the grid where a heard kick misses or doubles, and goes quiet in a breakdown. Wire a Sequencer into its trigger for another rhythm, or another signal into `in` for another strength. Drag the white markers on the two meters to adjust their thresholds directly on the node. The curve shows the resulting pulse. The inspector also shows both input levels and thresholds. **Minimum strength** gates the output. A rising edge across **Trigger threshold** starts a pulse. **Attack** controls the rise time, and **Release** controls the fade.
- **Band**: how loud the music is between two frequencies you pick, for what the fixed bands lump together: the acid line (300 to 1500 Hz), the vocals, the low end. With **Auto** on it fills 0 to 1 over the range it has moved in lately; off, it reads the spectrum as the Waveform draws it.
- **LFO**: a shape that repeats over a number of beats. The moving dot shows the current position in the cycle. The value above the curve shows its strength.
- **Time**: a ramp or a wave over a number of seconds.
- **Sequencer**: a value a step on each beat.
- **Envelope**: a rise and a fall on each hit. Lower its **Sustain** and it falls there over **Decay** first; in **Gate** mode it stays there while what comes in stays over the threshold, as long as a pad is held.
- **Section**: where the music is in the track, as four outputs: **Drop**, **Build**, **Breakdown** and **Chill**, each 1 while it lasts. It hears the bass, the body and the top against how loud they have been lately, so the input's gain doesn't matter, and catches a drop within a beat. Put it in the shared signals and map Drop onto anything that should go big.
- **Remap**: brings a signal into the range you want, smoothed.
- **Math**: two signals made one: added, multiplied, the larger.
- **Gain**: what comes in made stronger, up to 16 times and never past 1: for a signal too faint to move much.
- **Probe**: a picture read as a number (its brightness or a channel, over all of it, a part or a point), so a picture can move any value.

Each one's line in the node menu says what it does.
