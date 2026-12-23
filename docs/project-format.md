# Velo: Project Files

How a show is saved. The model is `velo-core` (`Project` in `lib.rs`); reading and writing is `crates/velo/src/files.rs`.

## 1. Decisions

| Question | Decision | Why |
|---|---|---|
| Container | **One file** `Show.velo`, a zip; a folder bundle `Show.velo/` and a plain `.velo` RON file also open and save as they are (older projects, the autosave) | One file to keep, mail or put on a stick; an outside editor still gets real shader files (§2) |
| Text format | **RON** (`project.ron`) | Maps Rust enums naturally, allows comments and trailing commas, readable by hand |
| References | **Stable string ids** (`s_qaLQ`, `n_IZKa`), never indices or names | Renaming and reordering never break wires, mappings, macros or bindings |
| Versioning | `format: N` and a migration for each step | Old shows must open years later |
| Missing files | The node shows black, the project still loads; Velo says how many and finds them by name in a folder you pick (§5) | A missing file must never block a show |

## 2. Layout

```
Show.velo            a zip (a bundle is the same as a folder)
├── project.ron      the document: canvas, scenes (nodes, wires, mappings, macros, variations, launch), bindings, shared signals
├── shaders/         each Shader node's code: tunnel.wgsl, or name.fs for an ISF shader
└── media/           exported to share only: the files the nodes show (§5)
```

- **Save As** makes one file. A bundle saves as a bundle, writing only the shader files that changed, so an outside editor isn't told about the others, then `project.ron` without the code.
- "Open in editor" on a one-file project writes the node's file to a folder of the project's own in Velo's data folder (`editing/`) and watches it there; in a bundle it's the bundle's `shaders/`.
- A shader file name is a plain `.wgsl` or `.fs` name inside `shaders/`; anything else is refused, so a shared project can never read or write outside its folder.
- In memory each Shader node holds its code (`Node::code`); `Node::file` names its file in the bundle (ARCHITECTURE.md D18). A single-file project keeps the code inline.
- The shader files (the bundle's, or the editing folder's) are checked twice a second: a save from an outside editor comes in as one undoable `node.set_code`. "Open in editor" in the inspector opens the file in the editor set in Preferences → Code.
- Open dialogs that can't pick a folder open a bundle through its `project.ron`; the macOS app declares `.velo` a package, so Finder shows a bundle as one file.

Outside the project, in Velo's data folder (the OS app-data folder, or `VELO_DATA` when set): preferences, the autosave and the crash lock, `crash.log` (a report for each crash, the newest 256 KB), the AI chats and their pictures, the agents' server port and secret, the scene cards' pictures (`shots/`, safe to delete: they're made again).

## 3. `project.ron`

Abridged from a real file:

```ron
(
    format: 8,
    name: "Untitled",
    canvas: (width: 1920, height: 1080, fps: 60),
    scenes: [(
        id: "s_qaLQ",
        name: "Tunnel",
        nodes: [(
            id: "n_IZKa",
            kind: "velo.shader",
            name: "Tunnel",
            pos: (0.0, 0.0),
            file: Some("tunnel.wgsl"),
        ), (
            id: "n_e1cN",
            kind: "velo.feedback",
            name: "Feedback",
            pos: (216.0, 0.0),
            params: { "decay": (0.85, 0.0, 0.0, 0.0), "zoom": (1.02, 0.0, 0.0, 0.0) },
            mappings: [
                (param: "rotate", source: "n_a1b2/6", amount: 0.15, attack_ms: 5.0, release_ms: 150.0),
                (param: "zoom", source: "shared:n_Kq9P/0", amount: 0.1, attack_ms: 5.0, release_ms: 250.0),
            ],
        ), (
            id: "n_vmKC",
            kind: "velo.output",
            name: "Output",
            pos: (432.0, 0.0),
        )],
        edges: [(from: ("n_IZKa", 0), to: ("n_e1cN", 0)), (from: ("n_e1cN", 0), to: ("n_vmKC", 0))],
        launch: (transition: Crossfade, duration: 4.0, quantize: Bar),
        macros: ((name: "Speed", value: 0.5, targets: [(node: "n_IZKa", param: "speed", min: 0.1, max: 2.0)]), /* … eight in all */),
    )],
    bindings: [
        (control: Midi(port: None, channel: 0, msg: Cc(21)), target: Macro(0), behavior: Absolute(takeover: Pickup)),
        (control: Key("4"), target: Macro(3), behavior: Toggle),
    ],
    shared: (
        id: "shared",
        name: "Shared signals",
        nodes: [(
            id: "n_Kq9P",
            kind: "velo.beatkick",
            name: "Pump",
            pos: (0.0, 0.0),
            params: { "release_ms": (400.0, 0.0, 0.0, 0.0), "threshold": (0.25, 0.0, 0.0, 0.0) },
        )],
        edges: [],
        launch: (transition: Crossfade, duration: 4.0, quantize: Bar),
    ),
)
```

- `kind` is a built-in id (`velo.noise`, `velo.shader`, `velo.output`…). An unknown kind (from a newer Velo) loads and keeps its wires.
- A scene's `silence: true` makes it the one the autopilot holds while the music is silent (scenes.md §3), on one scene at most; left out otherwise. It needs no format step: an older Velo skips the field and simply never goes to it.
- `sequence` is the scenes as blocks played in order (scenes.md §4): `steps`, each a `scene`, `bars`, `until_drop`, `macros` (eight values, or left out) and `glide`; `repeat`, the run played `times` times, blocks `from` to `to`, both in and counted from 0; `again`, whether it starts over; and `audio`, the music under it, left out with none: its `path`, its `bpm` and `at`, the second of the file bar 1 falls on. Left out while it's empty. It needs no format step: an older Velo skips it, and saving there drops it.
- `sequence` is the timeline that is open; the show's others are in `timelines`, in order without it, and `timeline` is its place among them all. Each may have a `name` and `goes_on` (at its end the next one plays). Left out while there is one.
- `lights` are the show's DMX lights (control.md §8): `name`, `universe`, `address`, `channels`, `zone`, `color`, `level`, `source`. Where they are sent isn't in the project. A layer's `opacity` is left out at 1.
- `params` holds only the values the user changed, one vec4 each (a float uses the first number); the rest keep the shader header's defaults.
- A mapping's `source` is a signal node's output, `"<node id>/<output index>"` (here the scene's Audio In, output 6: the hat), or an output of the shared signals, `"shared:<node id>/<output index>"`.
- A Shared node (`kind: "velo.shared"`) has a `link`, the output of the shared signals it stands for on its scene's canvas, named as a mapping names it (`link: Some("shared:n_Kq9P/0")`).
- `shared` is the shared signal graph (graph.md §3): scene-shaped (its `id` is always `"shared"`, whatever a hand-edited file says; its `launch` means nothing), only its signal nodes run. Left out while it has no nodes, groups or notes.
- `media` holds an Image or Video node's file (or folder of frames) and a Text node's font file, as an absolute path; `text` holds a Text node's words.
- UI-only data lives inline and the engine ignores it: node positions, a node's emoji `icon`, a scene's cable `ties` (each `(id, pos, cables)`, a cable named by where it ends: a wire by its input, `"n_ab12/0"`, a signal's line by the node it moves and its source, `"n_cd34 n_ef56/2"`).
- A binding's `control` is a MIDI message or, from format 5, a key of the computer's keyboard by its name (`Key("A")`, `Key("4")`, `Key("F5")`; control.md §2), and from format 8 an OSC address (`Osc("/1/fader1")`). From format 8 its `behavior` may be `Momentary`.
- Empty lists and untouched macros are left out; maps are sorted, so saves give small diffs.

## 4. Saving safely

- Every file is written to `<name>.tmp`, synced, then renamed over the old one: a crash mid-save never corrupts a show.
- **Autosave**: every 60 s, unsaved work is written to `autosave-<pid>.velo` in Velo's data folder, beside `session-<pid>.lock`, which the running Velo holds with an OS file lock (each running Velo has its own pair). At start, a lock nobody holds is a session that crashed or quit with work unsaved: its snapshot is set aside as `recover.velo` and offered ("Restore unsaved work?"). It stays there until it's restored or discarded, while the new session autosaves as usual. A failed autosave says so.
- A file saved by a newer Velo (a higher `format`) is refused with a message instead of being opened and overwritten.

## 5. Media, import and export

Saved, a project keeps its media where they are, by absolute path: saving stays quick with gigabytes of movies.

- **File → Export with Media** (and **Export as a project** on a scene's menu, for that scene alone, without the controller bindings) writes one file with `media/` in it: each file or folder of frames once, stored as it is (pictures and movies are packed already), the nodes' paths made `media/...`. It opens on any computer.
- Opening such a file writes `media/` out to a folder of its own in Velo's data folder (`media/<name>-<hash>`) and points the nodes there. Only names inside `media/` are read, and nothing is written outside that folder.
- **File → Import Scenes** adds every scene of another project (one file, bundle or RON) to the open one as one undo step (`scene.import`): new ids, a shader file of its own for each Shader node, a free name. The shared signals those scenes read come along: the nodes their mappings name and everything wired into them, once for all the scenes, into this project's shared signals with new ids and free names, under what's there; the mappings follow them. A mapping of a shared node the other project doesn't have keeps its name and reads 0. (An agent calling `scene.import` without `shared` gets the scenes alone, their shared mappings reading 0.)
- **Export as a project** of one scene keeps the whole shared signal graph, so the scene plays the same wherever it opens.
- A file a node shows, or the timeline's music, that isn't there (an absolute path, a Media List's line by line) is counted when the project opens: the message says how many, with **Find them…**, and **File → Find missing files…** shows while there are some. It searches a folder picked, nearest first, for files or folders of the same names (hidden folders skipped, 50,000 entries at most, links to folders not followed), and points each node at the one found with `node.set_media`, one undo step for all. Two missing files of one name get the same file.

## 6. Migrations

A file parses into the current model (new fields have defaults), then `Project::migrate` brings it up step by step. Format 1 keeps a fixture file (`crates/velo-core/tests/fixtures/format-1.velo`), never regenerated; every step has a test.

| From | To | What changes |
|---|---|---|
| 1 | 2 | A mapping of a shared source (`"kick"`, `"bar_phase"`) points at the scene's Audio In or Beat node output (`"n_ab12/4"`); the node is added left of the graph when the scene has none |
| 2 | 3 | A Grid is no longer an output: where one went out, it now feeds the scene's Output node, added beside it when there's none |
| 3 | 4 | A Shader node that reads an input (one is wired in, or its header asks for a texture) becomes a Shader FX |
| 4 | 5 | Nothing in the file: a binding's control may now be a key (`Key("4")`), which format 4 has no name for. An older Velo refuses a format 5 file and never misreads it: by its number ("saved by a newer Velo") when no key is bound, and as not a valid project when one is, since it stops at the word it doesn't know before it gets to the number |
| 5 | 6 | Nothing in the file: a project may now hold `shared` signals and mappings reading them (`"shared:n_ab12/0"`), which format 5 has no idea of. A format-5 Velo refuses a format 6 file by its number (it would skip `shared` and leave those mappings moving nothing) |
| 6 | 7 | Nothing in the file: a scene may now hold Shared nodes (`velo.shared`), each with a `link` to an output of the shared signals. A format-6 Velo refuses a format 7 file by its number (it would load them as nodes of a kind it doesn't know, reading nothing) |
| 7 | 8 | Nothing in the file: a binding may now be `Momentary`, or have an OSC address for its control (`Osc("/1/fader1")`), which format 7 has no name for. A format-7 Velo refuses a format 8 file and never misreads it: by its number when no binding has them, as not a valid project when one does (as format 4 does a key) |
| 8 | 9 | Nothing in the file: a binding may now drive a layer's opacity (`Layer("s_7Kq2")`), which format 8 has no name for. A format-8 Velo refuses a format 9 file and never misreads it, as above; it would also have dropped the other timelines and the lights on saving |
