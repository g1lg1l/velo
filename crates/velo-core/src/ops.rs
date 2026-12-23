//! Operators: the single entry point for every edit (UI, keymaps, the command palette, later
//! MIDI, scripts and agents).
//! From Ravune (bd10814), trimmed for Velo.
//! The macro and variation operators (set, store, recall, randomize) and the bindings' replace
//! rule from Ravune (03cb268), adapted for Velo.

use std::collections::BTreeMap;

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

use crate::*;

/// A named, documented action.
pub struct Operator {
    /// Stable id, e.g. `scene.add`. Used by keymaps, scripts and agents.
    pub id: &'static str,
    pub label: &'static str,
    /// Shown in the command palette, tooltips and agent tool docs.
    pub description: &'static str,
    /// Example props as JSON; `{}` means it runs without input (command palette).
    pub example: &'static str,
    /// Whether it changes the project (and gets an undo step).
    pub undo: bool,
    pub poll: fn(&Session) -> bool,
    pub exec: fn(&mut Session, Value) -> Result<(), String>,
}

pub fn find(id: &str) -> Option<&'static Operator> {
    OPERATORS.iter().find(|o| o.id == id)
}

fn props<T: DeserializeOwned>(v: Value) -> Result<T, String> {
    serde_json::from_value(v).map_err(|e| format!("bad props: {e}"))
}

/// The timeline the props name, if it's one of `all`.
fn timeline_at(all: &[Arc<Sequence>], v: Value) -> Result<usize, String> {
    #[derive(Deserialize)]
    struct At {
        timeline: usize,
    }
    let At { timeline } = props(v)?;
    if timeline < all.len() { Ok(timeline) } else { Err(format!("no timeline {timeline}")) }
}

fn always(_: &Session) -> bool {
    true
}

fn has_scenes(s: &Session) -> bool {
    !s.project.scenes.is_empty()
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SceneRef {
    /// A scene id; none means the active scene.
    scene: Option<String>,
    #[serde(alias = "label")]
    name: Option<String>,
    icon: Option<String>,
}

#[derive(Deserialize)]
struct AddNode {
    kind: String,
    /// Where on the canvas; none (agents leave it out): right of the node furthest right.
    #[serde(default)]
    pos: Option<[f32; 2]>,
    /// A name to start from ("Blur" becomes "Blur 2" if taken); the kind's label by default.
    #[serde(default, alias = "label")]
    name: Option<String>,
    /// Parameter values and mappings to start from (a duplicate's): each as `node.set_param`
    /// takes it, a number or up to four.
    #[serde(default)]
    params: BTreeMap<String, ParamValue>,
    #[serde(default)]
    mappings: Vec<Mapping>,
    /// A Shader node's WGSL.
    #[serde(default)]
    code: Option<String>,
    /// An Image node's file or folder.
    #[serde(default)]
    media: Option<String>,
    /// A Text node's words ("Text" if none); an AI Image's prompt.
    #[serde(default, alias = "prompt")]
    text: Option<String>,
    #[serde(default)]
    icon: String,
    /// A Shared node's output of the shared signals ("shared:n_ab12/0").
    #[serde(default)]
    link: Option<String>,
    #[serde(default)]
    scene: Option<String>,
}

/// Props of `node.paste`.
#[derive(Deserialize)]
struct Paste {
    nodes: Vec<Node>,
    #[serde(default)]
    edges: Vec<Edge>,
    pos: [f32; 2],
    #[serde(default)]
    scene: Option<String>,
}

/// Props of `node.set_text`.
#[derive(Deserialize)]
struct SetText {
    node: String,
    text: String,
    #[serde(default)]
    scene: Option<String>,
}

#[derive(Deserialize)]
struct SetMedia {
    node: String,
    /// An image, a GIF, a movie or a folder of frames (a Text node: a font); empty for none.
    media: String,
    #[serde(default)]
    scene: Option<String>,
}

#[derive(Deserialize)]
struct SetCode {
    node: String,
    code: String,
    #[serde(default)]
    scene: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NodeRef {
    node: Option<String>,
    pos: Option<[f32; 2]>,
    /// Several nodes moved together, `by` an offset (a group drag: one snapshot per frame).
    nodes: Vec<String>,
    by: Option<[f32; 2]>,
    name: Option<String>,
    icon: Option<String>,
    on: Option<bool>,
    scene: Option<String>,
}

/// Props of `tie.add`.
#[derive(Deserialize)]
struct AddTie {
    pos: [f32; 2],
    cables: Vec<String>,
    #[serde(default)]
    scene: Option<String>,
}

/// Props of `tie.move` and `tie.remove`.
#[derive(Deserialize)]
struct TieRef {
    tie: String,
    #[serde(default)]
    pos: Option<[f32; 2]>,
    #[serde(default)]
    scene: Option<String>,
}

/// Props of `group.add`, `group.rename` and `group.remove`.
#[derive(Deserialize)]
struct GroupProps {
    #[serde(default)]
    group: Option<String>,
    #[serde(default)]
    nodes: Vec<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    scene: Option<String>,
}

/// Props of `note.add`, `note.set` and `note.remove`.
#[derive(Deserialize)]
struct NoteProps {
    #[serde(default)]
    note: Option<String>,
    #[serde(default)]
    pos: Option<[f32; 2]>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    size: Option<f32>,
    #[serde(default)]
    mono: Option<bool>,
    #[serde(default)]
    bold: Option<bool>,
    #[serde(default)]
    italic: Option<bool>,
    #[serde(default)]
    scene: Option<String>,
}

/// Props of `node.replace`.
#[derive(Deserialize)]
struct ReplaceNode {
    node: String,
    kind: String,
    #[serde(default)]
    params: BTreeMap<String, [f32; 4]>,
    #[serde(default)]
    mappings: Vec<Mapping>,
    /// A Shader node's WGSL (its old code, if it was one, by default).
    #[serde(default)]
    code: Option<String>,
    /// Its name as it is, even one that only said the old kind (a built-in edited as a shader).
    #[serde(default)]
    keep_name: bool,
    #[serde(default)]
    scene: Option<String>,
}

/// Ports as [node id, port index].
#[derive(Deserialize)]
struct Wire {
    #[serde(default)]
    from: Option<(String, u8)>,
    to: (String, u8),
    #[serde(default)]
    scene: Option<String>,
}

fn node_index(scene: &Scene, id: &str) -> Result<usize, String> {
    scene.nodes.iter().position(|n| n.id == id).ok_or_else(|| format!("no node {id}"))
}

/// How far right of the node furthest right a node added with no place goes, in canvas units.
const NEXT_NODE: f32 = 240.0;

/// A parameter value: a number, an on/off, or up to four numbers (a color, a vec2). Words are
/// read only to say where they go instead (agents put a prompt among the numbers).
#[derive(Deserialize)]
#[serde(untagged)]
enum ParamValue {
    Number(f32),
    Bool(bool),
    List(Vec<f32>),
    Words(String),
}

impl ParamValue {
    /// The value as its vec4 slot takes it.
    fn slot(self, id: &str) -> Result<[f32; 4], String> {
        let mut slot = [0.0; 4];
        match self {
            ParamValue::Number(x) => slot[0] = x,
            ParamValue::Bool(b) => slot[0] = f32::from(u8::from(b)),
            ParamValue::List(list) if (1..=4).contains(&list.len()) => slot[..list.len()].copy_from_slice(&list),
            ParamValue::List(_) => return Err(format!("{id} takes one to four numbers")),
            ParamValue::Words(words) => return Err(format!("{id} takes a number, true/false or up to four numbers, not words ({words:?}): a Text's words and an AI Image's prompt go in text")),
        }
        if id.trim().is_empty() || slot.iter().any(|x| !x.is_finite()) {
            return Err("a parameter id and finite values are required".into());
        }
        Ok(slot)
    }
}

#[derive(Deserialize)]
struct SetParam {
    node: String,
    param: String,
    value: ParamValue,
    #[serde(default)]
    scene: Option<String>,
}

/// A Mapping node's surface: the one to remove (from 1, as its input and its parameters are
/// numbered), or the shape of the one to add.
#[derive(Deserialize)]
struct SurfaceRef {
    node: String,
    #[serde(default)]
    surface: Option<usize>,
    #[serde(default)]
    triangle: bool,
    #[serde(default)]
    scene: Option<String>,
}

/// A mapping, by its node, parameter and source; the rest are what `mapping.set` changes.
#[derive(Deserialize)]
struct MapRef {
    node: String,
    param: String,
    source: String,
    #[serde(default)]
    amount: Option<f32>,
    #[serde(default)]
    attack_ms: Option<f32>,
    #[serde(default)]
    release_ms: Option<f32>,
    #[serde(default)]
    invert: Option<bool>,
    #[serde(default)]
    scene: Option<String>,
}

/// The node's mappings and the index of the one `m` names, if it has it.
fn mapping<'a>(s: &'a mut Session, m: &MapRef) -> Result<(&'a mut Vec<Mapping>, Option<usize>), String> {
    let scene = s.graph_mut(m.scene.as_deref())?;
    let i = node_index(scene, &m.node)?;
    // a shared source ("kick") names its Audio In's or Beat's output; a shared graph's output
    // ("shared:n_ab12") is kept with its port
    let source = match shared_output(&m.source) {
        Some((id, port)) => shared_key(id, port),
        None => scene.signal_key(&m.source).unwrap_or_else(|| m.source.clone()),
    };
    let list = &mut scene.nodes[i].mappings;
    let at = list.iter().position(|x| x.param == m.param && x.source == source);
    Ok((list, at))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SetLayer {
    scene: Option<String>,
    layer: Option<Layer>,
    blend: Option<LayerBlend>,
    opacity: Option<f32>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Restack {
    top: Vec<String>,
    bottom: Vec<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SetAutopilot {
    scene: Option<String>,
    on: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SetSilence {
    scene: Option<String>,
    on: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SetLaunch {
    scene: Option<String>,
    transition: Option<Transition>,
    duration: Option<f32>,
    quantize: Option<Quantize>,
}

/// Props of the macro and variation operators: a scene (the selected one by default), a
/// macro or variation by index, and what the operator changes.
#[derive(Deserialize, Default)]
#[serde(default)]
struct MacroRef {
    scene: Option<String>,
    index: Option<usize>,
    value: Option<f32>,
    name: Option<String>,
    node: Option<String>,
    param: Option<String>,
    min: Option<f32>,
    max: Option<f32>,
    seed: Option<u64>,
    morph_beats: Option<f32>,
}

impl MacroRef {
    fn finite(&self) -> Result<(), String> {
        if [self.value, self.min, self.max, self.morph_beats].iter().flatten().any(|x| !x.is_finite()) {
            return Err("values must be finite".into());
        }
        Ok(())
    }

    /// The scene's macro this names.
    fn target<'a>(&self, s: &'a mut Session) -> Result<&'a mut Macro, String> {
        let i = self.index.ok_or("index is required")?;
        s.scene_mut(self.scene.as_deref())?.macros.get_mut(i).ok_or_else(|| format!("no macro {i}: there are {MACROS}"))
    }

    /// The node and parameter this names.
    fn param(&self) -> Result<(String, String), String> {
        let node = self.node.clone().ok_or("node is required")?;
        let param = self.param.clone().filter(|p| !p.trim().is_empty()).ok_or("a parameter id is required")?;
        Ok((node, param))
    }
}

/// The longest morph a variation takes, in beats.
pub const MAX_MORPH_BEATS: f32 = 64.0;

#[derive(Deserialize, Default)]
#[serde(default)]
struct BindingRef {
    index: Option<usize>,
    target: Option<Target>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct SetCanvas {
    width: Option<f32>,
    height: Option<f32>,
    fps: Option<f32>,
}

pub static OPERATORS: &[Operator] = &[
    // ---- scenes ----
    Operator {
        id: "scene.add",
        label: "New Scene",
        description: "Add an empty scene and select it.",
        example: "{}",
        undo: true,
        poll: always,
        exec: |s, v| {
            let SceneRef { name, .. } = props(v)?;
            let p = &mut s.project;
            let id = new_id("s_", |id| p.scene(id).is_some());
            let name = name.unwrap_or_else(|| format!("Scene {}", p.scenes.len() + 1));
            p.scenes.push(Arc::new(Scene { id: id.clone(), name, ..Default::default() }));
            s.active_scene = Some(id);
            Ok(())
        },
    },
    Operator {
        id: "scene.duplicate",
        label: "Duplicate Scene",
        description: "Copy a scene (the selected one unless scene has an id) with its nodes, wires, mappings, macros and variations, right after it, and select the copy; name gives it a name (\"Drop 2\" by default).",
        example: "{}",
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SceneRef { scene, name, .. } = props(v)?;
            let i = s.scene_index(scene.as_deref())?;
            let copy = adopt(&s.project, Scene::clone(&s.project.scenes[i]), name);
            let id = copy.id.clone();
            s.project.scenes.insert(i + 1, Arc::new(copy));
            s.active_scene = Some(id);
            Ok(())
        },
    },
    Operator {
        id: "scene.import",
        label: "Import Scene",
        description: "Add scenes from another project, given whole as `scene` (or several as `scenes`, as a project file holds them), after the others, and select the last: each gets new ids, its own shader files and a free name. With `shared`, that project's shared signal graph, the shared signals the scenes read come along into this project's (new ids, once for all of them); without it, mappings of shared signals keep their names and read 0 until this project has such a node.",
        example: r#"{"scene": {"id": "s_ab12", "name": "Drop", "nodes": [], "edges": []}}"#,
        undo: true,
        poll: always,
        exec: |s, v| {
            let bad = |e: serde_json::Error| format!("bad scene: {e}");
            let mut scenes: Vec<Scene> = match (v.get("scenes"), v.get("scene")) {
                (Some(list), _) => serde_json::from_value(list.clone()).map_err(bad)?,
                (None, Some(one)) => vec![serde_json::from_value(one.clone()).map_err(bad)?],
                (None, None) => Vec::new(),
            };
            if scenes.is_empty() {
                return Err("a scene is required".into());
            }
            if let Some(from) = v.get("shared") {
                let from: Scene = serde_json::from_value(from.clone()).map_err(|e| format!("bad shared graph: {e}"))?;
                import_shared(&mut s.project, &mut scenes, &from);
            }
            for scene in scenes {
                let copy = adopt(&s.project, scene, None);
                s.active_scene = Some(copy.id.clone());
                s.project.scenes.push(Arc::new(copy));
            }
            Ok(())
        },
    },
    Operator {
        id: "scene.rename",
        label: "Rename Scene",
        description: "Give a scene a name, e.g. \"Drop\" (the selected one unless scene has an id).",
        example: r#"{"name": "Drop"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SceneRef { scene, name, .. } = props(v)?;
            let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).ok_or("name is required")?;
            let i = s.scene_index(scene.as_deref())?;
            Arc::make_mut(&mut s.project.scenes[i]).name = name;
            Ok(())
        },
    },
    Operator {
        id: "scene.set_icon",
        label: "Set Scene Icon",
        description: "Show an emoji before a scene's name, e.g. \"🔥\" (the selected one unless scene has an id); empty takes it away.",
        example: r#"{"icon": "🔥"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SceneRef { scene, icon, .. } = props(v)?;
            let i = s.scene_index(scene.as_deref())?;
            Arc::make_mut(&mut s.project.scenes[i]).icon = short_icon(&icon.ok_or("icon is required")?);
            Ok(())
        },
    },
    Operator {
        id: "scene.remove",
        label: "Delete Scene",
        description: "Delete a scene (the selected one unless scene has an id); the next one gets selected.",
        example: "{}",
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SceneRef { scene, .. } = props(v)?;
            let i = s.scene_index(scene.as_deref())?;
            let scenes = &mut s.project.scenes;
            let gone = scenes.remove(i);
            if s.active_scene.as_ref() == Some(&gone.id) {
                s.active_scene = scenes.get(i.min(scenes.len().saturating_sub(1))).map(|c| c.id.clone());
            }
            for q in s.project.timelines.iter_mut().chain([&mut s.project.sequence]) {
                if q.steps.iter().any(|b| b.scene == gone.id) {
                    Arc::make_mut(q).without(&gone.id);
                }
            }
            s.project.bindings.retain(|b| b.target != Target::Layer(gone.id.clone()));
            Ok(())
        },
    },
    Operator {
        id: "scene.move",
        label: "Move Scene",
        description: "Put a scene (the selected one unless scene has an id) at another place in the list: to is its index after the move (0 is the first; past the end means the last). Number keys and controllers launch scenes by place, so they follow the new order.",
        example: r#"{"to": 0}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            #[derive(Deserialize)]
            struct MoveScene {
                #[serde(default)]
                scene: Option<String>,
                to: usize,
            }
            let MoveScene { scene, to } = props(v)?;
            let i = s.scene_index(scene.as_deref())?;
            let scenes = &mut s.project.scenes;
            let moved = scenes.remove(i);
            scenes.insert(to.min(scenes.len()), moved);
            Ok(())
        },
    },
    Operator {
        id: "scene.select",
        label: "Select Scene",
        description: "Show a scene in the editor, by its id; \"shared\" opens the shared signals' canvas.",
        example: r#"{"scene": "s_7Kq2"}"#,
        undo: false,
        poll: always,
        exec: |s, v| {
            let SceneRef { scene, .. } = props(v)?;
            let scene = scene.ok_or("scene is required")?;
            if scene == SHARED {
                s.active_scene = Some(scene);
                return Ok(());
            }
            let i = s.scene_index(Some(&scene))?;
            s.active_scene = Some(s.project.scenes[i].id.clone());
            Ok(())
        },
    },
    Operator {
        id: "scene.set_launch",
        label: "Set Launch",
        description: "How a scene goes out when launched (the selected one unless scene has an id): transition Cut, Crossfade, Wipe, Zoom, Glitch, Flash, Luma or Dissolve, duration in beats (1 to 32, every transition but Cut takes it), quantize Off, Beat, Bar or Bars4 (the boundary it waits for).",
        example: r#"{"transition": "Crossfade", "duration": 8, "quantize": "Bar"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SetLaunch { scene, transition, duration, quantize } = props(v)?;
            if duration.is_some_and(|d| !d.is_finite()) {
                return Err("duration must be finite".into());
            }
            let launch = &mut s.scene_mut(scene.as_deref())?.launch;
            if let Some(t) = transition {
                launch.transition = t;
            }
            if let Some(d) = duration {
                launch.duration = LAUNCH_BEATS.clamp(d);
            }
            if let Some(q) = quantize {
                launch.quantize = q;
            }
            Ok(())
        },
    },
    Operator {
        id: "scene.set_layer",
        label: "Set Layer",
        description: "Make a scene (the selected one unless scene has an id) a layer that shows over (Top) or under (Bottom) whichever scene goes out, or a Scene launched like the others again; blend Over, Add, Screen (lights on black, the default) or Multiply says how it goes with the rest; opacity (0 to 1) how much of it shows.",
        example: r#"{"layer": "Top", "blend": "Screen", "opacity": 0.6}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SetLayer { scene, layer, blend, opacity } = props(v)?;
            let scene = s.scene_mut(scene.as_deref())?;
            if let Some(layer) = layer {
                scene.layer = layer;
            }
            if let Some(blend) = blend {
                scene.blend = blend;
            }
            if let Some(opacity) = opacity {
                scene.opacity = Some(opacity.clamp(0.0, 1.0)).filter(|&o| o < 1.0);
            }
            Ok(())
        },
    },
    Operator {
        id: "scene.stack",
        label: "Order the Layers",
        description: "Put the layers in order, each list from the uppermost down: top the scene ids shown over whichever scene goes out, bottom those shown under it. A scene that wasn't a layer becomes one. They share the places they had in the scenes' list, so no other scene's number changes.",
        example: r#"{"top": ["s_7Kq2", "s_9kAf"], "bottom": []}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let Restack { top, bottom } = props(v)?;
            // the engine draws the list's first layer nearest the program
            let order: Vec<(String, Layer)> = top.into_iter().rev().map(|id| (id, Layer::Top)).chain(bottom.into_iter().map(|id| (id, Layer::Bottom))).collect();
            let mut places = order.iter().map(|(id, _)| s.scene_index(Some(id))).collect::<Result<Vec<_>, _>>()?;
            let mut scenes: Vec<_> = places.iter().map(|&i| s.project.scenes[i].clone()).collect();
            places.sort_unstable();
            if places.windows(2).any(|w| w[0] == w[1]) {
                return Err("a layer is there twice".into());
            }
            for ((place, scene), (_, layer)) in places.into_iter().zip(&mut scenes).zip(&order) {
                if scene.layer != *layer {
                    Arc::make_mut(scene).layer = *layer;
                }
                s.project.scenes[place] = scene.clone();
            }
            Ok(())
        },
    },
    Operator {
        id: "scene.set_autopilot",
        label: "Set Autopilot",
        description: "Whether the autopilot takes a scene (the selected one unless scene has an id) in its turns: on true or false. Layers never are.",
        example: r#"{"on": false}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SetAutopilot { scene, on } = props(v)?;
            s.scene_mut(scene.as_deref())?.manual = !on;
            Ok(())
        },
    },
    Operator {
        id: "scene.set_silence",
        label: "Set Silence Scene",
        description: "Whether a scene (the selected one unless scene has an id) is the one the autopilot puts out while the music is silent: on true makes it the only one, false none. Layers can't be.",
        example: r#"{"on": true}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SetSilence { scene, on } = props(v)?;
            let id = s.scene_mut(scene.as_deref())?.id.clone();
            for scene in &mut s.project.scenes {
                // (only the scenes it changes are copied)
                let silence = on && scene.id == id && scene.layer == Layer::Scene;
                if scene.silence != silence {
                    Arc::make_mut(scene).silence = silence;
                }
            }
            Ok(())
        },
    },
    // ---- nodes (the canvas selects them: selection is UI state, not an edit) ----
    Operator {
        id: "node.add",
        label: "Add Node",
        description: "Add a node of a kind (\"velo.noise\", \"velo.blur\"…) at a canvas position, in the selected scene unless scene has an id (\"shared\": the shared signals, which take signal nodes only, no Probe). Optional: name, params (each a number, true/false or up to four numbers), text (a Text's words, an AI Image's prompt).",
        example: r#"{"kind": "velo.noise", "pos": [0, 0]}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let AddNode { kind, pos, name, params, mappings, code, media, text, icon, link, scene: scene_id } = props(v)?;
            let mut params = params.into_iter().map(|(id, value)| value.slot(&id).map(|slot| (id, slot))).collect::<Result<BTreeMap<_, _>, _>>()?;
            if kind == AUDIO {
                params.entry("hidden".into()).or_insert([AUDIO_HIDDEN, 0.0, 0.0, 0.0]);
            }
            let info = node_kind(&kind).ok_or_else(|| format!("unknown node kind {kind}"))?;
            let id = new_id("n_", |id| s.project.graphs().any(|c| c.node(id).is_some()));
            let scene = s.graph_mut(scene_id.as_deref())?;
            if scene.id == SHARED && !shareable(&kind) {
                return Err(format!("the shared signals take signal nodes only (no Probe: there's no picture to read), not {}", info.label));
            }
            // a Shared node: the shared output it's linked to, named after it
            let (link, linked) = if kind == SHARED_IN {
                let (to, port) = link.as_deref().and_then(shared_output).ok_or("a Shared node needs link, an output of the shared signals (\"shared:n_ab12/0\")")?;
                let n = s.project.shared.node(to).filter(|n| node_kind(&n.kind).is_some_and(|k| usize::from(port) < k.outputs.len())).ok_or_else(|| format!("the shared signals have no output {to}/{port}"))?;
                (Some(shared_key(to, port)), Some(n.name.clone()))
            } else {
                (None, None)
            };
            let scene = s.graph_mut(scene_id.as_deref())?;
            let base = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).or(linked).unwrap_or_else(|| info.label.to_string());
            let taken = |name: &str| scene.nodes.iter().any(|n| n.name == name);
            let name = free_name(&base, taken);
            // an ISF shader (GLSL) keeps ISF's extension, so editors know it
            let isf = code.as_deref().is_some_and(|c| c.contains("void main") && !c.contains("fn main_image"));
            let file = is_shader(&kind).then(|| shader_file(&s.project, &name, if isf { "fs" } else { "wgsl" }));
            let scene = s.graph_mut(scene_id.as_deref())?;
            // with no place given, beside the others rather than on top of the first
            let pos = pos.unwrap_or_else(|| scene.nodes.iter().max_by(|a, b| a.pos[0].total_cmp(&b.pos[0])).map_or([0.0, 0.0], |n| [n.pos[0] + NEXT_NODE, n.pos[1]]));
            // words where the kind shows them: a Text's (its first if none), an AI Image's prompt
            let text = match first_text(&kind) {
                Some(first) => Some(text.unwrap_or(first)),
                None if kind == AI_IMAGE => text.filter(|t| !t.trim().is_empty()),
                None => None,
            };
            scene.nodes.push(Node { id, kind, name, off: false, pos, params, mappings, code, file, media, text, icon: short_icon(&icon), link });
            Ok(())
        },
    },
    Operator {
        id: "node.move",
        label: "Move Node",
        description: "Put a node somewhere else on the canvas (its top-left corner, in canvas units), or move several nodes by an offset.",
        example: r#"{"node": "n_ab12", "pos": [240, 0]}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let NodeRef { node, pos, nodes, by, scene, .. } = props(v)?;
            let scene = s.graph_mut(scene.as_deref())?;
            match (node, pos, by) {
                (Some(node), Some(pos), _) => {
                    let i = node_index(scene, &node)?;
                    scene.nodes[i].pos = pos;
                }
                (None, None, Some([dx, dy])) => {
                    for node in nodes {
                        let i = node_index(scene, &node)?;
                        let p = &mut scene.nodes[i].pos;
                        *p = [p[0] + dx, p[1] + dy];
                    }
                }
                _ => return Err("node and pos, or nodes and by, are required".into()),
            }
            Ok(())
        },
    },
    Operator {
        id: "tie.add",
        label: "Tie Cables",
        description: "Gather cables into a bundle with a tie at a point on the canvas (canvas units). Each cable by where it ends: a wire by its input (\"n_ab12/0\"), a signal's line by the node it moves and its source (\"n_cd34 n_ef56/2\").",
        example: r#"{"pos": [320, 40], "cables": ["n_ab12/0", "n_cd34/1"]}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let AddTie { pos, cables, scene } = props(v)?;
            if cables.is_empty() {
                return Err("cables are required".into());
            }
            let scene = s.graph_mut(scene.as_deref())?;
            let id = new_id("t_", |id| scene.ties.iter().any(|t| t.id == id));
            scene.ties.push(Tie { id, pos, cables });
            Ok(())
        },
    },
    Operator {
        id: "tie.move",
        label: "Move Tie",
        description: "Slide a cable tie somewhere else on the canvas, its cables with it.",
        example: r#"{"tie": "t_ab12", "pos": [360, 40]}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let TieRef { tie, pos, scene } = props(v)?;
            let pos = pos.ok_or("pos is required")?;
            let scene = s.graph_mut(scene.as_deref())?;
            scene.ties.iter_mut().find(|t| t.id == tie).ok_or_else(|| format!("no tie {tie}"))?.pos = pos;
            Ok(())
        },
    },
    Operator {
        id: "tie.remove",
        label: "Untie Cables",
        description: "Take a cable tie off: its cables go their own ways again.",
        example: r#"{"tie": "t_ab12"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let TieRef { tie, scene, .. } = props(v)?;
            let scene = s.graph_mut(scene.as_deref())?;
            remove(&mut scene.ties, "tie", &tie, |t| t.id == tie)
        },
    },
    Operator {
        id: "group.add",
        label: "Group Nodes",
        description: "Frame nodes together on the canvas under a name (the frame follows them; it changes nothing in the picture). A node sits in one group: it leaves the one it was in.",
        example: r#"{"nodes": ["n_ab12", "n_cd34"], "name": "Smoke"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let GroupProps { nodes, name, scene, .. } = props(v)?;
            let scene = s.graph_mut(scene.as_deref())?;
            let nodes: Vec<String> = nodes.into_iter().filter(|n| scene.node(n).is_some()).collect();
            if nodes.is_empty() {
                return Err("nodes of this scene are required".into());
            }
            ungroup(&mut scene.groups, |n| nodes.contains(n));
            let id = new_id("g_", |id| scene.groups.iter().any(|g| g.id == id));
            let name = name.unwrap_or_else(|| format!("Group {}", scene.groups.len() + 1));
            scene.groups.push(Group { id, name, nodes });
            Ok(())
        },
    },
    Operator {
        id: "group.rename",
        label: "Rename Group",
        description: "Give a group of nodes another name.",
        example: r#"{"group": "g_ab12", "name": "Smoke"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let GroupProps { group, name, scene, .. } = props(v)?;
            let (group, name) = (group.ok_or("group is required")?, name.ok_or("name is required")?);
            let scene = s.graph_mut(scene.as_deref())?;
            scene.groups.iter_mut().find(|g| g.id == group).ok_or_else(|| format!("no group {group}"))?.name = name;
            Ok(())
        },
    },
    Operator {
        id: "group.remove",
        label: "Ungroup Nodes",
        description: "Take the frame off a group of nodes: the nodes stay.",
        example: r#"{"group": "g_ab12"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let GroupProps { group, scene, .. } = props(v)?;
            let group = group.ok_or("group is required")?;
            let scene = s.graph_mut(scene.as_deref())?;
            remove(&mut scene.groups, "group", &group, |g| g.id == group)
        },
    },
    Operator {
        id: "note.add",
        label: "Add Note",
        description: "Write words on the canvas at a point (canvas units): a title over a part of the graph, a note to self. size scales them (1 is a heading, 0.6 a label, up to 8 for a title read from far out); mono, bold and italic set them in the monospace face, heavier, slanted.",
        example: r#"{"pos": [-400, -120], "text": "SMOKE", "size": 1}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let NoteProps { pos, text, size, mono, bold, italic, scene, .. } = props(v)?;
            let pos = pos.ok_or("pos is required")?;
            let scene = s.graph_mut(scene.as_deref())?;
            let id = new_id("x_", |id| scene.notes.iter().any(|n| n.id == id));
            let [mono, bold, italic] = [mono, bold, italic].map(Option::unwrap_or_default);
            scene.notes.push(Note { id, pos, text: text.unwrap_or_default(), size: size.unwrap_or(1.0).clamp(0.3, 8.0), mono, bold, italic });
            Ok(())
        },
    },
    Operator {
        id: "note.set",
        label: "Change Note",
        description: "Change a note on the canvas: its words, where it is, how large, and how they are set (mono, bold, italic).",
        example: r#"{"note": "x_ab12", "text": "SMOKE", "pos": [-400, -120]}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let NoteProps { note, pos, text, size, mono, bold, italic, scene } = props(v)?;
            let note = note.ok_or("note is required")?;
            let scene = s.graph_mut(scene.as_deref())?;
            let n = scene.notes.iter_mut().find(|n| n.id == note).ok_or_else(|| format!("no note {note}"))?;
            if let Some(pos) = pos {
                n.pos = pos;
            }
            if let Some(text) = text {
                n.text = text;
            }
            if let Some(size) = size {
                n.size = size.clamp(0.3, 8.0);
            }
            (n.mono, n.bold, n.italic) = (mono.unwrap_or(n.mono), bold.unwrap_or(n.bold), italic.unwrap_or(n.italic));
            Ok(())
        },
    },
    Operator {
        id: "note.remove",
        label: "Delete Note",
        description: "Take a note off the canvas.",
        example: r#"{"note": "x_ab12"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let NoteProps { note, scene, .. } = props(v)?;
            let note = note.ok_or("note is required")?;
            let scene = s.graph_mut(scene.as_deref())?;
            remove(&mut scene.notes, "note", &note, |n| n.id == note)
        },
    },
    Operator {
        id: "node.rename",
        label: "Rename Node",
        description: "Give a node a name, e.g. \"Tunnel\".",
        example: r#"{"node": "n_ab12", "name": "Tunnel"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let NodeRef { node, name, scene, .. } = props(v)?;
            let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).ok_or("name is required")?;
            let scene = s.graph_mut(scene.as_deref())?;
            let i = node_index(scene, &node.ok_or("node is required")?)?;
            scene.nodes[i].name = name;
            Ok(())
        },
    },
    Operator {
        id: "node.toggle",
        label: "Turn Node On or Off",
        description: "Turn one or more nodes on or off. Without on, each node flips. Output nodes stay on.",
        example: r#"{"nodes": ["n_ab12"], "on": false}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let NodeRef { nodes, on, scene, .. } = props(v)?;
            if nodes.is_empty() {
                return Err("nodes are required".into());
            }
            let scene = s.graph_mut(scene.as_deref())?;
            for id in nodes {
                let i = node_index(scene, &id)?;
                let node = &mut scene.nodes[i];
                if !node_kind(&node.kind).is_some_and(|k| k.category == Category::Output) {
                    node.off = on.map_or(!node.off, |on| !on);
                }
            }
            Ok(())
        },
    },
    Operator {
        id: "node.set_icon",
        label: "Set Node Icon",
        description: "Show an emoji before a node's name, e.g. \"🌊\"; empty takes it away.",
        example: r#"{"node": "n_ab12", "icon": "🌊"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let NodeRef { node, icon, scene, .. } = props(v)?;
            let scene = s.graph_mut(scene.as_deref())?;
            let i = node_index(scene, &node.ok_or("node is required")?)?;
            scene.nodes[i].icon = short_icon(&icon.ok_or("icon is required")?);
            Ok(())
        },
    },
    Operator {
        id: "node.remove",
        label: "Delete Node",
        description: "Delete a node and its wires.",
        example: r#"{"node": "n_ab12"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let NodeRef { node, scene, .. } = props(v)?;
            let node = node.ok_or("node is required")?;
            let scene = s.graph_mut(scene.as_deref())?;
            let i = node_index(scene, &node)?;
            scene.nodes.remove(i);
            scene.edges.retain(|e| e.from.0 != node && e.to.0 != node);
            for m in &mut scene.macros {
                m.targets.retain(|t| t.node != node);
            }
            // out of its group too, the group with it once it's empty
            ungroup(&mut scene.groups, |n| *n == node);
            s.project.bindings.retain(|b| !matches!(&b.target, Target::Param { node: n, .. } if *n == node));
            Ok(())
        },
    },
    Operator {
        id: "node.paste",
        label: "Paste Nodes",
        description: "Add copies of nodes, given whole as a scene holds them, with the wires among them, their top-left corner at pos (canvas units), in the selected scene unless scene has an id: each gets a new id, a free name and its own shader file. A wire or a mapping from a node that isn't in that scene is left out.",
        example: r#"{"nodes": [{"id": "n_ab12", "kind": "velo.blur", "name": "Blur", "pos": [0, 0]}], "pos": [240, 0]}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let Paste { nodes, edges, pos, scene } = props(v)?;
            if nodes.is_empty() {
                return Err("nodes are required".into());
            }
            let [left, top] = nodes.iter().fold([f32::INFINITY; 2], |[x, y], n| [x.min(n.pos[0]), y.min(n.pos[1])]);
            // new ids and shader files, the wires and mappings among them following, as an imported scene's
            let mut copy = adopt(&s.project, Scene { nodes, edges, ..Default::default() }, None);
            // a Shared node only while its shared output is there (copied from another project, or deleted since)
            let shared = &s.project.shared;
            copy.nodes.retain(|n| n.kind != SHARED_IN || n.link.as_deref().and_then(shared_output).is_some_and(|(to, port)| shared.node(to).and_then(|x| node_kind(&x.kind)).is_some_and(|k| usize::from(port) < k.outputs.len())));
            if copy.nodes.is_empty() {
                return Err("the Shared nodes copied link to shared signals this project doesn't have".into());
            }
            let graph = s.graph_mut(scene.as_deref())?;
            for n in &copy.nodes {
                let info = node_kind(&n.kind).ok_or_else(|| format!("unknown node kind {}", n.kind))?;
                if graph.id == SHARED && !shareable(&n.kind) {
                    return Err(format!("the shared signals take signal nodes only (no Probe: there's no picture to read), not {}", info.label));
                }
            }
            let first = graph.nodes.len();
            for mut n in copy.nodes {
                let taken = |name: &str| graph.nodes.iter().any(|n| n.name == name);
                n.name = free_name(&n.name, taken);
                n.pos = [n.pos[0] - left + pos[0], n.pos[1] - top + pos[1]];
                graph.nodes.push(n);
            }
            // what reads a node that isn't here is left out
            let pasted = |id: &str| graph.nodes[first..].iter().any(|n| n.id == id);
            let edges: Vec<Edge> = copy.edges.into_iter().filter(|e| pasted(&e.from.0) && pasted(&e.to.0)).collect();
            for e in edges {
                if graph.wire_into(&e.to.0, e.to.1).is_none() && graph.can_connect((&e.from.0, e.from.1), (&e.to.0, e.to.1)).is_ok() {
                    graph.edges.push(e);
                }
            }
            let here: Vec<String> = graph.nodes.iter().map(|n| n.id.clone()).collect();
            for n in &mut graph.nodes[first..] {
                n.mappings.retain(|m| signal_output(&m.source).is_none_or(|(id, _)| here.iter().any(|h| h == id)));
            }
            Ok(())
        },
    },
    Operator {
        id: "node.share",
        label: "Share Signals",
        description: "Move signal nodes of a scene (a whole group of them, or one) into the shared signals, which run once for every scene, and leave a Shared node linked to each of their outputs the scene uses (the last node's, if it uses none) in their place: its wires and mappings now read those. Refused if one is no signal node (or a Probe), is fed by a node that stays in the scene, or has a parameter a signal moves. A group picked whole goes with its name.",
        example: r#"{"nodes": ["n_ab12", "n_cd34"]}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let NodeRef { nodes, scene, .. } = props(v)?;
            let graph = s.graph_mut(scene.as_deref())?;
            if graph.id == SHARED {
                return Err("these are shared already".into());
            }
            let scene_id = graph.id.clone();
            let picked: Vec<String> = graph.nodes.iter().filter(|n| nodes.contains(&n.id)).map(|n| n.id.clone()).collect();
            if picked.is_empty() {
                return Err("nodes of this scene are required".into());
            }
            let goes = |id: &str| picked.iter().any(|p| p == id);
            let name_of = |id: &str| graph.node(id).map_or_else(|| id.to_string(), |n| n.name.clone());
            for n in graph.nodes.iter().filter(|n| goes(&n.id)) {
                if !shareable(&n.kind) {
                    return Err(format!("{} can't be shared: the shared signals take signal nodes only (no Probe)", n.name));
                }
                if !n.mappings.is_empty() {
                    return Err(format!("{} has a parameter a signal moves, which the shared signals can't: unplug it first", n.name));
                }
            }
            if let Some(e) = graph.edges.iter().find(|e| goes(&e.to.0) && !goes(&e.from.0)) {
                return Err(format!("{} is fed by {}, which stays in the scene: share it too", name_of(&e.to.0), name_of(&e.from.0)));
            }
            // the outputs the scene goes on reading, in its wires' then its mappings' order
            let mut used: Vec<(String, u8)> = Vec::new();
            let wires = graph.edges.iter().filter(|e| goes(&e.from.0) && !goes(&e.to.0)).map(|e| e.from.clone());
            let maps = graph.nodes.iter().filter(|n| !goes(&n.id)).flat_map(|n| &n.mappings).filter_map(|m| signal_output(&m.source)).filter(|(id, _)| goes(id)).map(|(id, port)| (id.to_string(), port));
            for output in wires.chain(maps) {
                if !used.contains(&output) {
                    used.push(output);
                }
            }
            // none: the last node of the chain, what it was built for
            if used.is_empty() {
                let last = picked.iter().rev().find(|id| !graph.edges.iter().any(|e| e.from.0 == **id && goes(&e.to.0))).unwrap_or(&picked[picked.len() - 1]);
                used.push((last.clone(), 0));
            }
            let mut fresh: Vec<String> = Vec::new();
            for _ in &used {
                fresh.push(new_id("n_", |id| s.project.graphs().any(|c| c.node(id).is_some()) || fresh.iter().any(|f| f == id)));
            }
            let Project { scenes, shared, .. } = &mut s.project;
            let graph = scenes.iter_mut().find(|c| c.id == scene_id).map(Arc::make_mut).ok_or("no such scene")?;
            // below what's shared already, as they stood
            let bottom = shared.nodes.iter().map(|n| n.pos[1]).fold(f32::NEG_INFINITY, f32::max);
            let top = graph.nodes.iter().filter(|n| goes(&n.id)).map(|n| n.pos[1]).fold(f32::INFINITY, f32::min);
            let dy = if bottom.is_finite() { bottom + 200.0 - top } else { 0.0 };
            // a group picked whole goes along; a Shared node reading its only output takes its name
            let (whole, rest): (Vec<Group>, Vec<Group>) = std::mem::take(&mut graph.groups).into_iter().partition(|g| g.nodes.iter().all(|n| goes(n)));
            graph.groups = rest;
            let mut links: Vec<Node> = Vec::new();
            for (k, (id, port)) in used.iter().enumerate() {
                let Some(n) = graph.node(id) else { continue };
                let outputs = node_kind(&n.kind).map_or(&[][..], |kind| kind.outputs);
                let group = whole.iter().find(|g| g.nodes.contains(id)).filter(|g| used.iter().filter(|(u, _)| g.nodes.contains(u)).count() == 1);
                let base = match (group, outputs.get(usize::from(*port))) {
                    (Some(g), _) => g.name.clone(),
                    (None, Some(output)) if outputs.len() > 1 => format!("{} {output}", n.name),
                    _ => n.name.clone(),
                };
                let taken = |name: &str| graph.nodes.iter().filter(|n| !goes(&n.id)).chain(&links).any(|n| n.name == name);
                let name = free_name(&base, taken);
                // where the node stood, one under another when it had several outputs in use
                let under = used[..k].iter().filter(|(u, _)| u == id).count() as f32;
                let link = Node { id: fresh[k].clone(), kind: SHARED_IN.into(), name, pos: [n.pos[0], n.pos[1] + under * 160.0], link: Some(shared_key(id, *port)), ..Default::default() };
                links.push(link);
            }
            let reads = |source: &str| signal_output(source).and_then(|(id, port)| used.iter().position(|u| u.0 == id && u.1 == port)).map(|k| format!("{}/0", links[k].id));
            for e in graph.edges.iter_mut().filter(|e| !goes(&e.to.0)) {
                if let Some(k) = used.iter().position(|u| *u == e.from) {
                    e.from = (links[k].id.clone(), 0);
                }
            }
            for n in graph.nodes.iter_mut().filter(|n| !goes(&n.id)) {
                for m in &mut n.mappings {
                    if let Some(new) = reads(&m.source) {
                        retie(&mut graph.ties, &n.id, &m.source, &new);
                        m.source = new;
                    }
                }
            }
            ungroup(&mut graph.groups, |n| goes(n));
            for m in &mut graph.macros {
                m.targets.retain(|t| !goes(&t.node));
            }
            let (moved, stay): (Vec<Node>, Vec<Node>) = std::mem::take(&mut graph.nodes).into_iter().partition(|n| goes(&n.id));
            graph.nodes = stay;
            graph.nodes.extend(links);
            let (inner, kept): (Vec<Edge>, Vec<Edge>) = std::mem::take(&mut graph.edges).into_iter().partition(|e| goes(&e.from.0));
            graph.edges = kept;
            shared.edges.extend(inner.into_iter().filter(|e| goes(&e.to.0)));
            for mut n in moved {
                let taken = |name: &str| shared.nodes.iter().any(|n| n.name == name);
                n.name = free_name(&n.name, taken);
                n.pos[1] += dy;
                shared.nodes.push(n);
            }
            for mut g in whole {
                g.id = new_id("g_", |id| shared.groups.iter().any(|g| g.id == id));
                shared.groups.push(g);
            }
            Ok(())
        },
    },
    Operator {
        id: "node.make_local",
        label: "Make Local",
        description: "Turn a Shared node into this scene's own copy of what it's linked to: the shared signal node and every node wired into it, with their settings and wires, where the Shared node stood. Its wires and mappings read the copy; the shared signals stay as they are for the other scenes.",
        example: r#"{"node": "n_ab12"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let NodeRef { node, scene, .. } = props(v)?;
            let node = node.ok_or("node is required")?;
            let graph = s.graph_mut(scene.as_deref())?;
            let scene_id = graph.id.clone();
            let link = graph.nodes[node_index(graph, &node)?].clone();
            let linked = link.link.as_deref().filter(|_| link.kind == SHARED_IN).and_then(shared_output).map(|(id, port)| (id.to_string(), port));
            let (to, port) = linked.ok_or_else(|| format!("{} isn't a Shared node", link.name))?;
            let shared = &s.project.shared;
            let end = shared.node(&to).ok_or("the shared signal it was linked to is gone")?.pos;
            // the node behind it, then what's wired into that, upstream
            let mut chain = vec![to.clone()];
            let mut i = 0;
            while i < chain.len() {
                let feeds: Vec<String> = shared.edges.iter().filter(|e| e.to.0 == chain[i]).map(|e| e.from.0.clone()).collect();
                for from in feeds {
                    if !chain.contains(&from) {
                        chain.push(from);
                    }
                }
                i += 1;
            }
            let mut ids: BTreeMap<String, String> = BTreeMap::new();
            for id in &chain {
                let new = new_id("n_", |new| s.project.graphs().any(|c| c.node(new).is_some()) || ids.values().any(|v| v == new));
                ids.insert(id.clone(), new);
            }
            let Project { scenes, shared, .. } = &mut s.project;
            let graph = scenes.iter_mut().find(|c| c.id == scene_id).map(Arc::make_mut).ok_or("no such scene")?;
            graph.nodes.retain(|n| n.id != node);
            // as they stand in the shared signals, the linked one where the Shared node was
            for n in shared.nodes.iter().filter(|n| chain.contains(&n.id)) {
                let taken = |name: &str| graph.nodes.iter().any(|n| n.name == name);
                let name = free_name(&n.name, taken);
                graph.nodes.push(Node { id: ids[&n.id].clone(), name, pos: [n.pos[0] - end[0] + link.pos[0], n.pos[1] - end[1] + link.pos[1]], ..n.clone() });
            }
            for e in shared.edges.iter().filter(|e| chain.contains(&e.from.0) && chain.contains(&e.to.0)) {
                graph.edges.push(Edge { from: (ids[&e.from.0].clone(), e.from.1), to: (ids[&e.to.0].clone(), e.to.1) });
            }
            // what read the Shared node reads the copy's output
            for e in graph.edges.iter_mut().filter(|e| e.from.0 == node) {
                e.from = (ids[&to].clone(), port);
            }
            let now = format!("{}/{port}", ids[&to]);
            for n in &mut graph.nodes {
                for m in n.mappings.iter_mut().filter(|m| signal_output(&m.source).is_some_and(|(id, _)| id == node)) {
                    retie(&mut graph.ties, &n.id, &m.source, &now);
                    m.source.clone_from(&now);
                }
            }
            // in the group the Shared node was in, all of them
            for g in &mut graph.groups {
                if let Some(at) = g.nodes.iter().position(|n| *n == node) {
                    g.nodes.splice(at..=at, chain.iter().map(|id| ids[id].clone()));
                }
            }
            Ok(())
        },
    },
    Operator {
        id: "scene.link_shared",
        label: "Show Shared Signals",
        description: "Put on a scene's canvas the shared signals its mappings read without a cable (\"shared:n_ab12/0\"): a Shared node for each such output, in a column left of the graph, the mappings now reading it, so each has its cable. The selected scene unless scene has an id. What it plays doesn't change.",
        example: "{}",
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let NodeRef { scene, .. } = props(v)?;
            let scene_id = s.scene_mut(scene.as_deref())?.id.clone();
            let graph = s.project.scene(&scene_id).ok_or("no such scene")?;
            // each output once, in the order the mappings name them; one that's gone is left as it is
            let mut read: Vec<(String, u8)> = Vec::new();
            for (id, port) in graph.nodes.iter().flat_map(|n| &n.mappings).filter_map(|m| shared_output(&m.source)) {
                if s.project.shared.node(id).is_some() && !read.iter().any(|r| r.0 == id && r.1 == port) {
                    read.push((id.to_string(), port));
                }
            }
            if read.is_empty() {
                return Ok(());
            }
            let [x, y] = graph.nodes.iter().fold([f32::INFINITY; 2], |[x, y], n| [x.min(n.pos[0]), y.min(n.pos[1])]);
            let mut links: Vec<Node> = Vec::new();
            for (k, (id, port)) in read.iter().enumerate() {
                let Some(n) = s.project.shared.node(id) else { continue };
                let outputs = node_kind(&n.kind).map_or(&[][..], |kind| kind.outputs);
                let base = match outputs.get(usize::from(*port)) {
                    Some(output) if outputs.len() > 1 => format!("{} {output}", n.name),
                    _ => n.name.clone(),
                };
                let taken = |name: &str| graph.nodes.iter().chain(&links).any(|n| n.name == name);
                let name = free_name(&base, taken);
                let new = new_id("n_", |new| s.project.graphs().any(|c| c.node(new).is_some()) || links.iter().any(|l| l.id == new));
                links.push(Node { id: new, kind: SHARED_IN.into(), name, pos: [x - 300.0, y + k as f32 * 200.0], link: Some(shared_key(id, *port)), ..Default::default() });
            }
            let graph = s.scene_mut(Some(&scene_id))?;
            for m in graph.nodes.iter_mut().flat_map(|n| &mut n.mappings) {
                if let Some(k) = shared_output(&m.source).and_then(|(id, port)| read.iter().position(|r| r.0 == id && r.1 == port)) {
                    m.source = format!("{}/0", links[k].id);
                }
            }
            graph.nodes.extend(links);
            Ok(())
        },
    },
    Operator {
        id: "node.set_param",
        label: "Set Parameter",
        description: "Set one of a node's parameters by its id: a number, true/false, or a list of up to four numbers (a color, a vec2). Shaders clamp to their own ranges.",
        example: r#"{"node": "n_ab12", "param": "speed", "value": 0.5}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SetParam { node, param, value, scene } = props(v)?;
            let slot = value.slot(&param)?;
            // a shared signal's setting is changed from whichever scene reads it too (its Shared
            // node's inspector): ids are unique in the project, so the node says which graph
            let scene = scene.or_else(|| s.project.shared.node(&node).map(|_| SHARED.to_string()));
            let scene = s.graph_mut(scene.as_deref())?;
            let i = node_index(scene, &node)?;
            scene.nodes[i].params.insert(param, slot);
            Ok(())
        },
    },
    Operator {
        id: "node.set_code",
        label: "Edit Shader Code",
        description: "Replace a Shader node's WGSL: a /*{ JSON header }*/ declaring name, params and inputs, then fn main_image(uv: vec2f, px: vec2f) -> vec4f (docs/plugins.md). Errors come back from the build; the output keeps the last code that compiled.",
        example: r#"{"node": "n_ab12", "code": "/*{ \"name\": \"Red\" }*/\nfn main_image(uv: vec2f, px: vec2f) -> vec4f { return vec4f(1.0, 0.0, 0.0, 1.0); }"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SetCode { node, code, scene } = props(v)?;
            let scene = s.graph_mut(scene.as_deref())?;
            let i = node_index(scene, &node)?;
            if !is_shader(&scene.nodes[i].kind) {
                return Err(format!("{node} isn't a Shader node"));
            }
            scene.nodes[i].code = Some(code);
            Ok(())
        },
    },
    Operator {
        id: "node.replace",
        label: "Replace Node",
        description: "Turn a node into another kind where it stands, e.g. a Blur into a Kaleido: params and mappings to start from (none by default), its name if it was the old kind's (or as it is, with keep_name), and the wires that still fit; the rest of its wires, and mappings of outputs it no longer has, go.",
        example: r#"{"node": "n_ab12", "kind": "velo.kaleido"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let ReplaceNode { node, kind, params, mappings, code, keep_name, scene } = props(v)?;
            let new = node_kind(&kind).ok_or_else(|| format!("unknown node kind {kind}"))?;
            if kind == SHARED_IN {
                return Err("a Shared node is added with its link (node.add), not made from another node".into());
            }
            let graph = s.graph_mut(scene.as_deref())?;
            let i = node_index(graph, &node)?;
            let old = graph.nodes[i].clone();
            if old.kind == kind {
                return Ok(());
            }
            let shared = graph.id == SHARED;
            if shared && !shareable(&kind) {
                return Err(format!("the shared signals take signal nodes only (no Probe), not {}", new.label));
            }
            // a name that only said the old kind says the new one ("Blur 2" becomes "Kaleido")
            let said_kind = !keep_name && node_kind(&old.kind).is_some_and(|k| old.name == k.label || old.name.strip_prefix(k.label).is_some_and(|rest| rest.trim().parse::<u32>().is_ok()));
            let name = if said_kind {
                let taken = |name: &str| graph.nodes.iter().any(|n| n.id != node && n.name == name);
                free_name(new.label, taken)
            } else {
                old.name.clone()
            };
            let file = is_shader(&kind).then(|| old.file.clone().unwrap_or_else(|| shader_file(&s.project, &name, "wgsl")));
            let code = if is_shader(&kind) { old.code.clone().or(code) } else { None };
            let media = if shows_media(&kind) { old.media.clone() } else { None };
            let text = first_text(&kind).map(|first| old.text.clone().unwrap_or(first));
            let outputs = if new.category == Category::Signal { new.outputs.len() } else { 0 };
            // what the scenes took from a shared node's outputs, while it still has them
            if shared {
                for n in s.project.scenes.iter_mut().flat_map(|c| &mut Arc::make_mut(c).nodes) {
                    n.mappings.retain(|m| shared_output(&m.source).is_none_or(|(id, port)| id != node || usize::from(port) < outputs));
                }
            }
            let scene = s.graph_mut(scene.as_deref())?;
            scene.nodes[i] = Node { kind, name, off: old.off && new.category != Category::Output, params, mappings, code, file, media, text, link: None, ..old };
            // the wires that still fit (each checked as if made now), the rest go
            let edges = std::mem::take(&mut scene.edges);
            for e in edges {
                let touches = e.from.0 == node || e.to.0 == node;
                if !touches || scene.can_connect((&e.from.0, e.from.1), (&e.to.0, e.to.1)).is_ok() {
                    scene.edges.push(e);
                }
            }
            // what other nodes took from its outputs, while it still has them as a signal node
            for n in &mut scene.nodes {
                n.mappings.retain(|m| signal_output(&m.source).is_none_or(|(id, port)| id != node || usize::from(port) < outputs));
            }
            Ok(())
        },
    },
    Operator {
        id: "node.set_media",
        label: "Set Image",
        description: "Set what an Image or Video node shows: an image file (PNG, JPEG, WebP…), an animated GIF, a movie (.mov or .mp4: HAP, and on macOS H.264, HEVC or ProRes), or a folder of numbered frames played as an image sequence, by absolute path. On a Particles node, the picture each particle is, or a 3D model (.obj or .ply) they are born on with Shape Model; on a Mesh node, the 3D model (.obj or .ply with faces) it draws; on either, shape:<name> is a shape made in Velo instead (cube, sphere, torus, cylinder, cone, icosahedron or plane: a new Mesh starts on the torus); on a Media List or an AI Image, its files, a path a line; on a Text or Text List node, its own font (.ttf or .otf), which its Font set to File shows; on a Live node, its source, ndi:<name>, spout:<name> (Windows) or camera:<name> (Windows and macOS), or program: what plays under the layer its scene is (scene.set_layer, on top), for an effect over everything. Empty clears it.",
        example: r#"{"node": "n_ab12", "media": "/Users/me/Loops/tunnel.gif"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SetMedia { node, media, scene } = props(v)?;
            let scene = s.graph_mut(scene.as_deref())?;
            let i = node_index(scene, &node)?;
            if !shows_media(&scene.nodes[i].kind) && !sets_text(&scene.nodes[i].kind) && ![MEDIA_LIST, AI_IMAGE, PARTICLES, MESH, LIVE].contains(&scene.nodes[i].kind.as_str()) {
                return Err(format!("{node} isn't an Image, Video, Live, Media List, AI Image, Particles, Mesh, Text or Text List node"));
            }
            scene.nodes[i].media = Some(media.trim().to_string()).filter(|m| !m.is_empty());
            Ok(())
        },
    },
    Operator {
        id: "node.add_media",
        label: "Add a File",
        description: "Add a file at the end of what a Media List or an AI Image plays, by absolute path. An AI Image keeps its newest pictures, as many as its Pool says: the oldest goes. A file it already plays isn't added twice.",
        example: r#"{"node": "n_ab12", "media": "/Users/me/Pictures/one.png"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SetMedia { node, media, scene } = props(v)?;
            let scene = s.graph_mut(scene.as_deref())?;
            let i = node_index(scene, &node)?;
            let n = &mut scene.nodes[i];
            if !plays_list(&n.kind) {
                return Err(format!("{node} isn't a Media List or an AI Image node"));
            }
            let media = media.trim();
            if media.is_empty() {
                return Err("no file to add".into());
            }
            let mut files: Vec<String> = media_list(n).into_iter().map(String::from).collect();
            if files.iter().any(|f| f == media) {
                return Ok(());
            }
            files.push(media.to_string());
            let room = list_room(n);
            if n.kind == AI_IMAGE {
                // the newest stay
                files.drain(..files.len().saturating_sub(room));
            } else if files.len() > room {
                return Err(format!("a Media List plays {room} files at most"));
            }
            n.media = Some(files.join("\n"));
            Ok(())
        },
    },
    Operator {
        id: "node.set_text",
        label: "Set Text",
        description: "Set the words a Text node shows; a newline starts another line, and {time}, {bpm} and {to 23:00} show the local time, the tempo and the time left until 23:00. On a Text List each item starts with the record separator (U+001E) and may run over lines; words without one are an item a line. On an AI Image, the prompt its pictures are made from.",
        example: r#"{"node": "n_ab12", "text": "VELO"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SetText { node, text, scene } = props(v)?;
            let scene = s.graph_mut(scene.as_deref())?;
            let i = node_index(scene, &node)?;
            if !sets_text(&scene.nodes[i].kind) && scene.nodes[i].kind != AI_IMAGE {
                return Err(format!("{node} isn't a Text, Text List or AI Image node"));
            }
            scene.nodes[i].text = Some(text);
            Ok(())
        },
    },
    // ---- mappings (docs/graph.md §3): a source moves a parameter ----
    Operator {
        id: "mapping.add",
        label: "Map Source",
        description: "Let a signal node's output move one of a node's parameters, at half its range with 5 ms attack and 150 ms release. The source is \"node_id/output\" (an Audio In's 0 level to 6 hat and 7 melody, a Beat's 0 beat and 1 bar, any other signal node's 0), or level, bass, mid, high, kick, snare, hat, melody, beat, bar_phase: the scene's Audio In or Beat output of that name, the node added if the scene has none; or \"shared:node_id/output\", an output of the shared signals, which every scene can read. Mapping the same source twice does nothing. Onto a Media List's or an AI Image's Hit, it also sets their Clock to Hits: each hit then moves them on.",
        example: r#"{"node": "n_ab12", "param": "zoom", "source": "kick"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let mut m: MapRef = props(v)?;
            if m.param.trim().is_empty() {
                return Err("a parameter id is required".into());
            }
            let c = s.scene_index(m.scene.as_deref()).map_err(|e| if m.scene.as_deref().or(s.active_scene.as_deref()) == Some(SHARED) { "nothing in the shared signals takes a mapping: map their outputs in a scene".into() } else { e })?;
            node_index(&s.project.scenes[c], &m.node)?;
            // a shared source ("kick") comes from the scene's Audio In or Beat, added if missing
            if let Some(key) = signal_source(&mut s.project, c, &m.source) {
                m.source = key;
            }
            // a signal node's output: the node in this scene (or in the shared signals), the output one it has
            let has = |graph: &Scene, id: &str, port: u8| graph.node(id).and_then(|n| node_kind(&n.kind)).is_some_and(|k| k.category == Category::Signal && usize::from(port) < k.outputs.len());
            let shared = shared_output(&m.source).map(|(id, port)| (has(&s.project.shared, id, port), shared_key(id, port)));
            let signal = match shared {
                Some((ok, key)) => {
                    m.source = key;
                    ok
                }
                None => signal_output(&m.source).is_some_and(|(id, port)| has(&s.project.scenes[c], id, port)),
            };
            if !signal {
                return Err(format!("unknown source {}", m.source));
            }
            let hit = m.param == "hit";
            let (list, at) = mapping(s, &m)?;
            if at.is_none() {
                list.push(Mapping { param: m.param, source: m.source, amount: Mapping::AMOUNT, attack_ms: Mapping::ATTACK_MS, release_ms: Mapping::RELEASE_MS, invert: false });
            }
            // a list's Hit moves it only on Hits: mapping onto it asks for them (on Beats or
            // Seconds it would do nothing, and nothing would say why)
            let i = node_index(&s.project.scenes[c], &m.node)?;
            let n = &mut Arc::make_mut(&mut s.project.scenes[c]).nodes[i];
            if hit && plays_list(&n.kind) {
                n.params.insert("clock".into(), [LIST_CLOCK_HITS, 0.0, 0.0, 0.0]);
            }
            Ok(())
        },
    },
    Operator {
        id: "mapping.set",
        label: "Change Mapping",
        description: "Change how a source moves a parameter: amount (-1..1 of the parameter's range), attack_ms and release_ms (smoothing), invert.",
        example: r#"{"node": "n_ab12", "param": "zoom", "source": "kick", "amount": -0.25}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let m: MapRef = props(v)?;
            let numbers = [m.amount, m.attack_ms, m.release_ms];
            if numbers.iter().flatten().any(|x| !x.is_finite()) {
                return Err("values must be finite".into());
            }
            let (list, at) = mapping(s, &m)?;
            let x = &mut list[at.ok_or_else(|| format!("{} isn't mapped to {}", m.source, m.param))?];
            if let Some(a) = m.amount {
                x.amount = a.clamp(-1.0, 1.0);
            }
            if let Some(ms) = m.attack_ms {
                x.attack_ms = ms.clamp(0.0, Mapping::MAX_MS);
            }
            if let Some(ms) = m.release_ms {
                x.release_ms = ms.clamp(0.0, Mapping::MAX_MS);
            }
            if let Some(i) = m.invert {
                x.invert = i;
            }
            Ok(())
        },
    },
    Operator {
        id: "mapping.remove",
        label: "Remove Mapping",
        description: "Stop a source moving a parameter: it goes back to its base value.",
        example: r#"{"node": "n_ab12", "param": "zoom", "source": "kick"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let m: MapRef = props(v)?;
            let (list, at) = mapping(s, &m)?;
            list.remove(at.ok_or_else(|| format!("{} isn't mapped to {}", m.source, m.param))?);
            Ok(())
        },
    },
    Operator {
        id: "edge.connect",
        label: "Connect",
        description: "Wire an output into an input, each as [node, port]; the input's old wire goes. Loops only through a Feedback node.",
        example: r#"{"from": ["n_ab12", 0], "to": ["n_cd34", 0]}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let Wire { from, to, scene } = props(v)?;
            let from = from.ok_or("from is required")?;
            let scene = s.graph_mut(scene.as_deref())?;
            scene.can_connect((&from.0, from.1), (&to.0, to.1))?;
            scene.edges.retain(|e| e.to != to);
            scene.edges.push(Edge { from, to });
            Ok(())
        },
    },
    Operator {
        id: "edge.disconnect",
        label: "Disconnect",
        description: "Remove the wire into an input, given as [node, port].",
        example: r#"{"to": ["n_cd34", 0]}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let Wire { to, scene, .. } = props(v)?;
            let scene = s.graph_mut(scene.as_deref())?;
            let before = scene.edges.len();
            scene.edges.retain(|e| e.to != to);
            if scene.edges.len() == before { Err("nothing is wired into that input".into()) } else { Ok(()) }
        },
    },
    // ---- a Mapping node's surfaces (docs/graph.md, Mapping) ----
    Operator {
        id: "surface.add",
        label: "Add Surface",
        description: "Add a surface to a Mapping node: the first of its sixteen that isn't there, a quad, or a triangle with triangle: true. It shows white until a picture is wired into the input of its number. Its corners are the parameters top_n and bottom_n (a triangle's: top_n's first two numbers, then bottom_n).",
        example: r#"{"node": "n_ab12", "triangle": false}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SurfaceRef { node, triangle, scene, .. } = props(v)?;
            let scene = s.graph_mut(scene.as_deref())?;
            let i = node_index(scene, &node)?;
            if scene.nodes[i].kind != MAPPING {
                return Err(format!("{node} isn't a Mapping node"));
            }
            let free = (0..SURFACES).find(|&n| surface(scene, &scene.nodes[i], n).is_none()).ok_or("it has its sixteen surfaces already")?;
            // corners left from a surface that was here before (wired, moved, unwired) don't come back
            for side in ["top", "bottom"] {
                scene.nodes[i].params.remove(&format!("{side}_{}", free + 1));
            }
            scene.nodes[i].params.insert(format!("shape_{}", free + 1), [if triangle { 2.0 } else { 1.0 }, 0.0, 0.0, 0.0]);
            Ok(())
        },
    },
    Operator {
        id: "surface.remove",
        label: "Remove Surface",
        description: "Take a surface (1 to 16) off a Mapping node: its corners go back to where they start, and the wire into its input goes.",
        example: r#"{"node": "n_ab12", "surface": 2}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let SurfaceRef { node, surface: n, scene, .. } = props(v)?;
            let n = n.filter(|n| (1..=SURFACES).contains(n)).ok_or("surface is required, from 1 to 16")?;
            let scene = s.graph_mut(scene.as_deref())?;
            let i = node_index(scene, &node)?;
            if surface(scene, &scene.nodes[i], n - 1).is_none() {
                return Err(format!("{node} has no surface {n}"));
            }
            for param in ["shape", "top", "bottom"] {
                scene.nodes[i].params.remove(&format!("{param}_{n}"));
            }
            scene.edges.retain(|e| e.to != (node.clone(), (n - 1) as u8));
            Ok(())
        },
    },
    // ---- macros and variations (docs/scenes.md §2; Ravune's model) ----
    Operator {
        id: "macro.set",
        label: "Set Macro",
        description: "Turn one of a scene's eight macros (index 0 to 7) to a value from 0 to 1: every parameter it drives follows.",
        example: r#"{"index": 0, "value": 0.5}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let p: MacroRef = props(v)?;
            p.finite()?;
            let value = p.value.ok_or("value is required")?;
            p.target(s)?.value = value.clamp(0.0, 1.0);
            Ok(())
        },
    },
    Operator {
        id: "macro.rename",
        label: "Rename Macro",
        description: "Give a macro a name, e.g. \"Energy\" (empty: back to \"Macro n\").",
        example: r#"{"index": 0, "name": "Energy"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let p: MacroRef = props(v)?;
            let name = p.name.as_deref().ok_or("name is required")?.trim().to_string();
            p.target(s)?.name = name;
            Ok(())
        },
    },
    Operator {
        id: "macro.assign",
        label: "Assign to Macro",
        description: "Let a macro drive one of a node's parameters, from min (macro at 0) to max (macro at 1), in the parameter's units; the inspector passes the parameter's value and its maximum (left out: its stored value, else 0, and 1). Another macro driving it lets go.",
        example: r#"{"index": 0, "node": "n_ab12", "param": "zoom", "min": 1.0, "max": 4.0}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let p: MacroRef = props(v)?;
            p.finite()?;
            let (node, param) = p.param()?;
            let index = p.index.ok_or("index is required")?;
            let scene = s.scene_mut(p.scene.as_deref())?;
            let stored = {
                let n = &scene.nodes[node_index(scene, &node)?];
                let (id, axis) = match param.rsplit_once('.') {
                    Some((id, "y")) => (id, 1),
                    Some((id, "x")) => (id, 0),
                    _ => (param.as_str(), 0),
                };
                n.params.get(id).map(|v| v[axis])
            };
            if index >= MACROS {
                return Err(format!("no macro {index}: there are {MACROS}"));
            }
            for m in &mut scene.macros {
                m.targets.retain(|t| !(t.node == node && t.param == param));
            }
            let (min, max) = (p.min.or(stored).unwrap_or(0.0), p.max.unwrap_or(1.0));
            scene.macros[index].targets.push(MacroTarget { node, param, min, max });
            Ok(())
        },
    },
    Operator {
        id: "macro.unassign",
        label: "Unassign Macro",
        description: "Stop a macro driving a parameter: it goes back to its own value.",
        example: r#"{"index": 0, "node": "n_ab12", "param": "zoom"}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let p: MacroRef = props(v)?;
            let (node, param) = p.param()?;
            let m = p.target(s)?;
            let before = m.targets.len();
            m.targets.retain(|t| !(t.node == node && t.param == param));
            if m.targets.len() == before { Err(format!("the macro doesn't drive {param}")) } else { Ok(()) }
        },
    },
    Operator {
        id: "macro.target",
        label: "Set Macro Range",
        description: "Change where a macro takes a parameter: min with the macro at 0, max at 1, in the parameter's units.",
        example: r#"{"index": 0, "node": "n_ab12", "param": "zoom", "max": 2.5}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let p: MacroRef = props(v)?;
            p.finite()?;
            let (node, param) = p.param()?;
            let m = p.target(s)?;
            let t = m.targets.iter_mut().find(|t| t.node == node && t.param == param).ok_or_else(|| format!("the macro doesn't drive {param}"))?;
            t.min = p.min.unwrap_or(t.min);
            t.max = p.max.unwrap_or(t.max);
            Ok(())
        },
    },
    Operator {
        id: "macro.randomize",
        label: "Randomize Macros",
        description: "Turn every macro that drives something to a random position (again for another; a seed repeats one).",
        example: "{}",
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let p: MacroRef = props(v)?;
            let mut x = p.seed.unwrap_or_else(random_seed) | 1;
            let scene = s.scene_mut(p.scene.as_deref())?;
            let mut used = scene.macros.iter_mut().filter(|m| !m.targets.is_empty()).peekable();
            if used.peek().is_none() {
                return Err("no macro drives anything yet: right-click a parameter to assign one".into());
            }
            for m in used {
                x ^= x >> 12;
                x ^= x << 25;
                x ^= x >> 27;
                m.value = ((x.wrapping_mul(0x2545F4914F6CDD1D) >> 40) as f32 / (1u64 << 24) as f32 * 100.0).round() / 100.0;
            }
            Ok(())
        },
    },
    Operator {
        id: "variation.store",
        label: "Store Variation",
        description: "Keep where the scene's macros are now as a variation (A, B, C…), to recall or morph back to.",
        example: "{}",
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let p: MacroRef = props(v)?;
            let scene = s.scene_mut(p.scene.as_deref())?;
            if scene.variations.len() >= VARIATIONS {
                return Err("8 variations at most: remove one first".into());
            }
            let macros = scene.macros.each_ref().map(|m| m.value);
            scene.variations.push(Variation { name: p.name.map(|n| n.trim().to_string()).unwrap_or_default(), macros });
            Ok(())
        },
    },
    Operator {
        id: "variation.recall",
        label: "Recall Variation",
        description: "Put the scene's macros where a variation (index 0 is A) had them: at once, or gliding there over morph_beats on the beat clock.",
        example: r#"{"index": 0, "morph_beats": 4}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let p: MacroRef = props(v)?;
            p.finite()?;
            let i = p.index.ok_or("index is required")?;
            let scene = s.scene_mut(p.scene.as_deref())?;
            let values = scene.variations.get(i).ok_or("no such variation")?.macros;
            for (m, value) in scene.macros.iter_mut().zip(values) {
                m.value = value.clamp(0.0, 1.0);
            }
            let id = scene.id.clone();
            let beats = p.morph_beats.unwrap_or(0.0).clamp(0.0, MAX_MORPH_BEATS);
            s.morph = (beats > 0.0).then_some((id, beats));
            Ok(())
        },
    },
    Operator {
        id: "variation.remove",
        label: "Remove Variation",
        description: "Delete one of a scene's variations (index 0 is A): the later ones move up a letter.",
        example: r#"{"index": 0}"#,
        undo: true,
        poll: has_scenes,
        exec: |s, v| {
            let p: MacroRef = props(v)?;
            let i = p.index.ok_or("index is required")?;
            let list = &mut s.scene_mut(p.scene.as_deref())?.variations;
            if i >= list.len() {
                return Err("no such variation".into());
            }
            list.remove(i);
            Ok(())
        },
    },
    // ---- the sequence (docs/scenes.md §4) ----
    Operator {
        id: "sequence.set",
        label: "Set Sequence",
        description: "The show's scenes as blocks played in order, the whole of it at once (query_project has the one there is). steps: each a scene's id, bars (1 to 64), optional until_drop (it waits for the music's drop instead), macros (where the scene's eight go, 0 to 1; left out, they stay where they are) and glide (they travel there over the block). repeat plays the blocks from to to, both in and counted from 0, that many times; again starts over at the end. audio is the music they're laid over: a file's path, its bpm, and at, the second of it where bar 1 starts; with it nothing waits for a drop. name is what it's called; goes_on, when it doesn't start over, plays the show's next timeline after it. It sets the timeline that's open, or the one timeline counts from 0.",
        example: r#"{"steps": [{"scene": "s_7Kq2", "bars": 8}, {"scene": "s_9xYz", "bars": 16, "macros": [1, 0.5, 0, 0, 0, 0, 0, 0], "glide": true}], "repeat": {"from": 0, "to": 1, "times": 2}, "again": true}"#,
        undo: true,
        poll: always,
        exec: |s, v| {
            #[derive(Deserialize)]
            struct Props {
                timeline: Option<usize>,
                #[serde(flatten)]
                sequence: Sequence,
            }
            let Props { timeline, sequence } = props(v)?;
            let project = &mut s.project;
            let mut sequence = sequence.check(&project.scenes)?;
            let place = timeline.unwrap_or(project.timeline);
            let q = if place == project.timeline { &mut project.sequence } else { project.timelines.get_mut(place - usize::from(place > project.timeline)).ok_or_else(|| format!("no timeline {place}"))? };
            if sequence.name.is_empty() {
                sequence.name.clone_from(&q.name);
            }
            *q = Arc::new(sequence);
            Ok(())
        },
    },
    Operator {
        id: "sequence.add",
        label: "Add Timeline",
        description: "Another timeline in the show (a song of the set, an act), after the one that's open, and open it: empty, or with copy a copy of the one that's open.",
        example: r#"{"name": "Second act"}"#,
        undo: true,
        poll: always,
        exec: |s, v| {
            #[derive(Default, Deserialize)]
            #[serde(default)]
            struct Props {
                name: String,
                copy: bool,
            }
            let Props { name, copy } = props(v)?;
            let mut all: Vec<_> = s.project.all_timelines().cloned().collect();
            if all.len() >= TIMELINES {
                return Err(format!("{TIMELINES} timelines at most"));
            }
            let from = if copy { (*s.project.sequence).clone() } else { Sequence::default() };
            let place = s.project.timeline + 1;
            all.insert(place, Arc::new(Sequence { name, ..from }));
            s.project.set_timelines(all, place);
            Ok(())
        },
    },
    Operator {
        id: "sequence.open",
        label: "Open Timeline",
        description: "Open another of the show's timelines, counted from 0: the one shown, edited and played.",
        example: r#"{"timeline": 1}"#,
        undo: false,
        poll: always,
        exec: |s, v| {
            let all: Vec<_> = s.project.all_timelines().cloned().collect();
            let place = timeline_at(&all, v)?;
            s.project.set_timelines(all, place);
            Ok(())
        },
    },
    Operator {
        id: "sequence.move",
        label: "Move Timeline",
        description: "Put a timeline, counted from 0, at another place among the show's: to is its place after the move.",
        example: r#"{"timeline": 2, "to": 0}"#,
        undo: true,
        poll: always,
        exec: |s, v| {
            #[derive(Deserialize)]
            struct To {
                to: usize,
            }
            let mut all: Vec<_> = s.project.all_timelines().cloned().collect();
            let from = timeline_at(&all, v.clone())?;
            let To { to } = props(v)?;
            let to = to.min(all.len() - 1);
            let mut places: Vec<usize> = (0..all.len()).collect();
            let (moved, place) = (all.remove(from), places.remove(from));
            all.insert(to, moved);
            places.insert(to, place);
            let open = places.iter().position(|&p| p == s.project.timeline).unwrap_or(0);
            s.project.set_timelines(all, open);
            Ok(())
        },
    },
    Operator {
        id: "sequence.remove",
        label: "Delete Timeline",
        description: "Delete one of the show's timelines, counted from 0; if it was the open one, the next opens. The last one left is emptied.",
        example: r#"{"timeline": 1}"#,
        undo: true,
        poll: always,
        exec: |s, v| {
            let mut all: Vec<_> = s.project.all_timelines().cloned().collect();
            let place = timeline_at(&all, v)?;
            all.remove(place);
            let open = s.project.timeline;
            s.project.set_timelines(all, open - usize::from(place < open));
            Ok(())
        },
    },
    // ---- the lights (docs/control.md §8) ----
    Operator {
        id: "lights.set",
        label: "Set Lights",
        description: "The show's DMX lights, all of them at once (query_project has the ones there are). Each: a name, its universe (from 0) and address (its first channel, 1 to 512), its channels in order as letters, D dimmer, R, G, B, W, or a number for one that stays at it (\"D R G B 0\"); zone, the part of the picture it takes its colour from (left, top, width, height, 0 to 1), or color, one of its own (red, green, blue, 0 to 1); level, how bright, 1 as its colour is, up to 2; source, what it's as bright as: kick, bass, snare, hat, level, beat… or an output of the shared signals (\"shared:n_ab12/0\"), left out, as its colour. Sending them is the person's to switch on, in the Lights panel.",
        example: r#"{"lights": [{"name": "Left", "universe": 0, "address": 1, "channels": "D R G B", "zone": [0, 0.25, 0.3, 0.5]}, {"name": "Blinder", "address": 10, "channels": "D", "color": [1, 1, 1], "source": "kick"}]}"#,
        undo: true,
        poll: always,
        exec: |s, v| {
            #[derive(Deserialize)]
            struct Props {
                lights: Vec<Light>,
            }
            s.project.lights = Arc::new(lights::check(props::<Props>(v)?.lights)?);
            Ok(())
        },
    },
    // ---- bindings (docs/control.md §2): what controllers do ----
    Operator {
        id: "binding.add",
        label: "Bind Control",
        description: "Make a controller's knob, key or pad do something: a macro, a parameter, the master speed (\"Speed\": how fast every look's time runs, 0 to 4), a layer's opacity ({\"Layer\": its scene's id}), launching a scene, a variation, blackout, tap tempo. A key of the computer's keyboard is a control too: {\"Key\": \"4\"} (a letter, a digit, F1 to F12), with Trigger or Toggle; so is an OSC address outside /velo/: {\"Osc\": \"/1/fader1\"}. Momentary holds a macro, a parameter, a layer's opacity, the master speed, blackout or freeze at its top end while a note, a CC or an OSC address is held. It replaces that control's and that target's old binding.",
        example: r#"{"control": {"Midi": {"port": null, "channel": 0, "msg": {"Cc": 21}}}, "target": {"Macro": 0}, "behavior": {"Absolute": {"takeover": "Pickup"}}}"#,
        undo: true,
        poll: always,
        exec: |s, v| {
            let b: Binding = props(v)?;
            match &b.control {
                Control::Midi { channel, msg, .. } => {
                    let number = match msg {
                        MidiMsg::Cc(n) | MidiMsg::Note(n) => *n,
                        MidiMsg::ProgramChange => 0,
                        MidiMsg::Cc14(n) if *n >= 32 => return Err("a 14-bit controller is CC 0 to 31 (its fine half is CC n + 32)".into()),
                        MidiMsg::Cc14(n) => *n,
                    };
                    if *channel > 15 || number > 127 {
                        return Err("channel is 0 to 15, controllers and notes 0 to 127".into());
                    }
                }
                Control::Key(name) => {
                    if !Control::key_name(name) {
                        return Err(r#"a key is a letter ("A"), a digit ("4") or a function key ("F1" to "F12")"#.into());
                    }
                    // a key has no travel: it can only press
                    if !matches!(b.behavior, Behavior::Trigger | Behavior::Toggle) {
                        return Err("a key presses: its behavior is Trigger or Toggle".into());
                    }
                }
                Control::Osc(address) => {
                    // Velo's own addresses act already
                    if !address.starts_with('/') || address.starts_with("/velo/") || address.contains(char::is_whitespace) {
                        return Err(r#"an OSC address starts with / and is outside /velo/ ("/1/fader1")"#.into());
                    }
                    if matches!(b.behavior, Behavior::Relative { .. }) {
                        return Err("an OSC address sends its value: its behavior isn't Relative".into());
                    }
                }
            }
            let held = matches!(b.control, Control::Midi { msg: MidiMsg::Note(_) | MidiMsg::Cc(_), .. } | Control::Osc(_));
            if b.behavior == Behavior::Momentary && !(held && matches!(b.target, Target::Macro(_) | Target::Param { .. } | Target::Layer(_) | Target::Speed | Target::Blackout | Target::Freeze)) {
                return Err("Momentary holds a macro, a parameter, a layer's opacity, the master speed, blackout or freeze, from a note, a CC or an OSC address".into());
            }
            if matches!(b.behavior, Behavior::Relative { step, .. } if !(step > 0.0 && step <= 1.0)) {
                return Err("an encoder's step is a share of the travel, above 0 and at most 1".into());
            }
            if matches!(b.target, Target::Macro(i) if usize::from(i) >= MACROS) {
                return Err(format!("there are {MACROS} macros"));
            }
            if matches!(&b.target, Target::Layer(id) if s.project.scenes.iter().all(|c| c.id != *id)) {
                return Err("Layer names a scene by its id, and none has that one".into());
            }
            s.project.bindings.retain(|x| x.control != b.control && x.target != b.target);
            s.project.bindings.push(b);
            Ok(())
        },
    },
    Operator {
        id: "binding.remove",
        label: "Remove Binding",
        description: "Forget a controller binding, by its index in the list or by its target.",
        example: r#"{"target": "Blackout"}"#,
        undo: true,
        poll: |s| !s.project.bindings.is_empty(),
        exec: |s, v| {
            let BindingRef { index, target } = props(v)?;
            let list = &mut s.project.bindings;
            let i = match (index, target) {
                (Some(i), _) => Some(i).filter(|&i| i < list.len()),
                (None, Some(t)) => list.iter().position(|b| b.target == t),
                (None, None) => return Err("index or target is required".into()),
            };
            list.remove(i.ok_or("no such binding")?);
            Ok(())
        },
    },
    // ---- project ----
    Operator {
        id: "project.set_canvas",
        label: "Set Canvas",
        description: "What every output renders: width and height in pixels (past about 4K's pixels, brought down to them, its shape kept), frames per second.",
        example: r#"{"width": 1920, "height": 1080, "fps": 60}"#,
        undo: true,
        poll: always,
        exec: |s, v| {
            let SetCanvas { width, height, fps } = props(v)?;
            let c = &mut s.project.canvas;
            for (value, field, info) in [(width, &mut c.width, &CANVAS[0]), (height, &mut c.height, &CANVAS[1]), (fps, &mut c.fps, &CANVAS[2])] {
                if let Some(v) = value {
                    *field = info.clamp(v).round() as u32;
                }
            }
            (c.width, c.height) = fit_canvas(c.width, c.height);
            Ok(())
        },
    },
    // ---- history ----
    Operator {
        id: "edit.undo",
        label: "Undo",
        description: "Take back the last change.",
        example: "{}",
        undo: false,
        poll: |s| !s.undo.is_empty(),
        exec: |s, _| {
            s.step(true);
            Ok(())
        },
    },
    Operator {
        id: "edit.redo",
        label: "Redo",
        description: "Bring back the change you just undid.",
        example: "{}",
        undo: false,
        poll: |s| !s.redo.is_empty(),
        exec: |s, _| {
            s.step(false);
            Ok(())
        },
    },
];

fn random_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

/// A shared source ("kick", "bar_phase") as the output of scene `c`'s Audio In or Beat node,
/// the node added left of the graph when the scene has none; `None` for any other source.
/// What a new Audio In's card leaves out (its `hidden` parameter, a bit per output): kick, snare,
/// hat and melody, so it lists level, bass, mid and high; any in use shows anyway.
const AUDIO_HIDDEN: f32 = 240.0;

/// Format 2 → 3: a scene whose picture went out through a Grid (the last output something was
/// wired into, else the first, as it was) gets it into its Output node, added beside the grid
/// where there's none.
pub(crate) fn grid_out(scene: &mut Scene) {
    let outputs: Vec<usize> = (0..scene.nodes.len()).filter(|&i| scene.nodes[i].kind == OUTPUT || scene.nodes[i].kind == GRID).collect();
    let wired = |i: usize| scene.edges.iter().any(|e| e.to.0 == scene.nodes[i].id);
    let out = outputs.iter().rev().copied().find(|&i| wired(i)).or(outputs.first().copied());
    let Some(g) = out.filter(|&i| scene.nodes[i].kind == GRID) else { return };
    let grid = scene.nodes[g].id.clone();
    let output = match scene.nodes.iter().find(|n| n.kind == OUTPUT) {
        Some(n) => n.id.clone(),
        None => {
            let id = new_id("n_", |id| scene.node(id).is_some());
            let pos = [scene.nodes[g].pos[0] + 260.0, scene.nodes[g].pos[1]];
            scene.nodes.push(Node { id: id.clone(), kind: OUTPUT.into(), name: "Output".into(), pos, ..Default::default() });
            id
        }
    };
    scene.edges.retain(|e| e.to.0 != output);
    scene.edges.push(Edge { from: (grid, 0), to: (output, 0) });
}

/// Format 4: a Shader node that read an input (one is wired in, or its header asks for a texture
/// or an image) becomes a Shader FX.
pub(crate) fn shader_fx(scene: &mut Scene) {
    let wired: Vec<String> = scene.edges.iter().map(|e| e.to.0.clone()).collect();
    for n in scene.nodes.iter_mut().filter(|n| n.kind == SHADER) {
        let header = n.code.as_deref().map_or("", |c| c.split_once("*/").map_or(c, |(h, _)| h));
        if wired.contains(&n.id) || header.contains("\"texture\"") || header.contains("\"image\"") {
            n.kind = SHADER_FX.into();
        }
    }
}

pub(crate) fn signal_source(project: &mut Project, c: usize, source: &str) -> Option<String> {
    let (kind, port) = shared_signal(source)?;
    if let Some(key) = project.scenes[c].signal_key(source) {
        return Some(key);
    }
    let id = new_id("n_", |id| project.graphs().any(|c| c.node(id).is_some()));
    let nodes = &mut Arc::make_mut(&mut project.scenes[c]).nodes;
    let [x, y] = nodes.iter().fold([f32::INFINITY; 2], |[x, y], n| [x.min(n.pos[0]), y.min(n.pos[1])]);
    let pos = if x.is_finite() { [x - 260.0, y] } else { [0.0, 0.0] };
    let name = node_kind(kind).map_or(kind, |k| k.label).to_string();
    nodes.push(Node { id: id.clone(), kind: kind.into(), name, pos, params: if kind == AUDIO { BTreeMap::from([("hidden".into(), [AUDIO_HIDDEN, 0.0, 0.0, 0.0])]) } else { BTreeMap::new() }, ..Default::default() });
    Some(format!("{id}/{port}"))
}

/// An icon as kept: one character ("❄️" is ❄ and a variation selector the icon font draws
/// as nothing).
fn short_icon(icon: &str) -> String {
    icon.trim().chars().next().map(String::from).unwrap_or_default()
}

/// A fresh id, `prefix` and four random letters or digits, unlike any `taken` one
/// (xorshift64*, no extra crates).
/// `scene` made ready to join `p`: a new id and a free name (`name`, else its own), new node
/// ids with everything that named the old ones following them, and a shader file of its own for
/// each Shader node.
fn adopt(p: &Project, mut scene: Scene, name: Option<String>) -> Scene {
    scene.id = new_id("s_", |id| p.scene(id).is_some());
    let base = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| scene.name.clone());
    let taken = |name: &str| p.scenes.iter().any(|c| c.name == name);
    scene.name = free_name(&base, taken);
    // the files are picked one by one against the project with the ones picked so far in it:
    // two nodes of the same name never share one
    let mut files = p.clone();
    files.scenes.push(Arc::default());
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    for n in &mut scene.nodes {
        let new = new_id("n_", |id| p.graphs().any(|c| c.node(id).is_some()) || ids.values().any(|v| v == id));
        ids.insert(std::mem::replace(&mut n.id, new.clone()), new);
        if let Some(file) = &n.file {
            let ext = file.rsplit_once('.').map_or("wgsl", |(_, e)| e);
            n.file = Some(shader_file(&files, &n.name, ext));
            Arc::make_mut(files.scenes.last_mut().expect("pushed")).nodes.push(n.clone());
        }
    }
    let renamed = |id: &mut String| {
        if let Some(new) = ids.get(id.as_str()) {
            *id = new.clone();
        }
    };
    for e in &mut scene.edges {
        renamed(&mut e.from.0);
        renamed(&mut e.to.0);
    }
    for m in scene.nodes.iter_mut().flat_map(|n| &mut n.mappings) {
        if let Some(new) = signal_output(&m.source).and_then(|(id, port)| Some(format!("{}/{port}", ids.get(id)?))) {
            m.source = new;
        }
    }
    for t in scene.macros.iter_mut().flat_map(|m| &mut m.targets) {
        renamed(&mut t.node);
    }
    scene
}

/// What imported `scenes` read from their own project's shared signals (`from`) brought into this
/// project's: the nodes their mappings name and everything wired into those, once for all the
/// scenes, with new ids and free names, below what's there; the mappings follow them. A mapping
/// of a node `from` doesn't have keeps its name (and reads 0).
fn import_shared(project: &mut Project, scenes: &mut [Scene], from: &Scene) {
    let mut wanted: Vec<&str> = Vec::new();
    let read = |n: &'_ Node| n.mappings.iter().map(|m| m.source.clone()).chain(n.link.clone()).collect::<Vec<_>>();
    let sources: Vec<String> = scenes.iter().flat_map(|s| &s.nodes).flat_map(read).collect();
    for (id, _) in sources.iter().filter_map(|source| shared_output(source)) {
        if from.node(id).is_some() && !wanted.contains(&id) {
            wanted.push(id);
        }
    }
    // and what feeds them, upstream
    let mut i = 0;
    while i < wanted.len() {
        let to = wanted[i];
        for e in from.edges.iter().filter(|e| e.to.0 == to) {
            if from.node(&e.from.0).is_some() && !wanted.contains(&e.from.0.as_str()) {
                wanted.push(&e.from.0);
            }
        }
        i += 1;
    }
    let picked: Vec<&Node> = from.nodes.iter().filter(|n| wanted.contains(&n.id.as_str())).collect();
    // under what's there already, as they stood
    let bottom = project.shared.nodes.iter().map(|n| n.pos[1]).fold(f32::NEG_INFINITY, f32::max);
    let top = picked.iter().map(|n| n.pos[1]).fold(f32::INFINITY, f32::min);
    let dy = if bottom.is_finite() { bottom + 200.0 - top } else { 0.0 };
    let mut ids: BTreeMap<String, String> = BTreeMap::new();
    for n in picked {
        let id = new_id("n_", |id| project.graphs().any(|c| c.node(id).is_some()));
        let taken = |name: &str| project.shared.nodes.iter().any(|n| n.name == name);
        let name = free_name(&n.name, taken);
        ids.insert(n.id.clone(), id.clone());
        project.shared.nodes.push(Node { id, name, pos: [n.pos[0], n.pos[1] + dy], ..n.clone() });
    }
    for e in &from.edges {
        if let (Some(a), Some(b)) = (ids.get(&e.from.0), ids.get(&e.to.0)) {
            project.shared.edges.push(Edge { from: (a.clone(), e.from.1), to: (b.clone(), e.to.1) });
        }
    }
    let moved = |source: &str| shared_output(source).and_then(|(id, port)| Some(shared_key(ids.get(id)?, port)));
    for n in scenes.iter_mut().flat_map(|s| &mut s.nodes) {
        for m in &mut n.mappings {
            if let Some(key) = moved(&m.source) {
                m.source = key;
            }
        }
        if let Some(key) = n.link.as_deref().and_then(moved) {
            n.link = Some(key);
        }
    }
}

/// Takes out of `list` what `is` the one called `id`, or says there's no such `what`.
fn remove<T>(list: &mut Vec<T>, what: &str, id: &str, is: impl Fn(&T) -> bool) -> Result<(), String> {
    let before = list.len();
    list.retain(|x| !is(x));
    if list.len() == before { Err(format!("no {what} {id}")) } else { Ok(()) }
}

/// Takes the nodes `gone` names out of their groups, a group with them once it's empty.
fn ungroup(groups: &mut Vec<Group>, gone: impl Fn(&String) -> bool) {
    for g in groups.iter_mut() {
        g.nodes.retain(|n| !gone(n));
    }
    groups.retain(|g| !g.nodes.is_empty());
}

/// The cable from `was` into `node` held where it now starts, at `now`, by the tie it's in.
fn retie(ties: &mut [Tie], node: &str, was: &str, now: &str) {
    let (was, now) = (Tie::line(node, was), Tie::line(node, now));
    for cable in ties.iter_mut().flat_map(|t| &mut t.cables).filter(|c| **c == was) {
        cable.clone_from(&now);
    }
}

/// `base` when nothing has it for a name (`taken`), else the first of "base 2", "base 3" and on that's free.
fn free_name(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if taken(base) { (2..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap_or_else(|| base.into()) } else { base.into() }
}

fn new_id(prefix: &str, taken: impl Fn(&str) -> bool) -> String {
    const CHARS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let mut x = random_seed() | 1;
    let mut rnd = || {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        CHARS[(x.wrapping_mul(0x2545F4914F6CDD1D) >> 32) as usize % CHARS.len()] as char
    };
    loop {
        let id: String = prefix.chars().chain((0..4).map(|_| rnd())).collect();
        if !taken(&id) {
            return id;
        }
    }
}
