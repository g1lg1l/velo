//! The MCP side of Velo's agents, shared by the `velo-mcp` bridge and Velo's own AI panel
//! (which drives local models with the same tools): the tool list, what the AI is told about
//! Velo, and the line to a running Velo's agent server.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

pub const PROTOCOLS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

pub const INSTRUCTIONS: &str = "Velo is a live-visuals app: each scene is a graph of GPU nodes (generators, effects, a Shader node running \
your own WGSL) wired into an Output, moved by the music through mappings (a source like kick or bass moves a parameter) and macros. \
Every edit is an operator: find them with search_operators, run them with run_operator. Start with list_nodes (every node kind in a \
line, recipes, shader and effect presets, the audio sources) and query_project; describe_node gives the parameters of the kinds you \
pick. To make something new: use_recipe when one is close, or scene.add (it becomes the selected scene, which the preview shows), \
node.add, edge.connect into an Output, node.set_param, mapping.add. Motion and reacting to the music are signal nodes (LFO, Envelope, \
Spring, Counter…) and mappings, not shader code. A preset is a ready Shader node: node.add with its preset name. Write a Shader \
node's own WGSL only when no node, recipe or preset does it. For a picture of something (a creature, an object, a \
place, a texture from life) use an AI Image node: set its prompt and call generate_image; it plays the pictures a model on the user's \
computer makes, and feeds effects like any picture. Look at the result with snapshot. \
The project's shared signals are signal nodes every scene reads (a composite kick, an energy follower): node and edge operators \
edit them with scene \"shared\", and any scene's mapping.add takes \"shared:<node id>/<output>\" as its source. \
The live scene is the audience's: work on another one unless the user allowed otherwise. Everything you change until checkpoint is \
one undo step for the user.";

/// Velo's data folder, as the app finds it (eframe's storage dir, or `VELO_DATA`).
pub fn data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("VELO_DATA") {
        return Some(dir.into());
    }
    let home = || std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("Velo").join("data"))
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library").join("Application Support").join("Velo"))
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).or_else(|| home().map(|h| h.join(".local").join("share"))).map(|d| d.join("velo"))
    }
}

pub fn tools() -> Value {
    let object = |props: Value, required: &[&str]| json!({ "type": "object", "properties": props, "required": required });
    let none = || object(json!({}), &[]);
    json!([
        { "name": "list_nodes", "description": "Read first: every node kind Velo has in a line (what it does, its ports), recipes that build common looks from them, the shader and effect presets by name, the audio sources mappings can use.",
          "inputSchema": none() },
        { "name": "describe_node", "description": "The node kinds you'll use, whole: parameters (id, type, range, default, an int's named choices), and for velo.shader or velo.shader_fx its presets and how to write its WGSL.",
          "inputSchema": object(json!({ "kinds": { "type": "array", "items": { "type": "string" }, "description": "node kinds from list_nodes, e.g. [\"velo.polar\", \"velo.lfo\"]" } }), &["kinds"]) },
        { "name": "use_recipe", "description": "Build one of list_nodes' recipes as a new scene, selected: a look made of Velo's own nodes, already moved by the music, to tune from. Answers the scene and its nodes' ids.",
          "inputSchema": object(json!({ "name": { "type": "string", "description": "the recipe's name, e.g. \"Ring Tunnel\"" } }), &["name"]) },
        { "name": "query_project", "description": "Read the project: a summary (scenes, which is live, the selected one in detail: nodes, params, mappings, wires, macros; the shared signals every scene can map), one scene with everything including shader code, or all of it.",
          "inputSchema": object(json!({ "what": { "type": "string", "enum": ["summary", "scene", "full"] }, "scene": { "type": "string", "description": "a scene id for what=scene (default: the selected one; \"shared\": the shared signals)" } }), &[]) },
        { "name": "search_operators", "description": "Find Velo operators (every edit is one) by words in their id, label or description. Returns ids, descriptions and example props.",
          "inputSchema": object(json!({ "query": { "type": "string", "description": "e.g. \"node\", \"mapping\", \"macro\", \"shader code\"; empty lists all" } }), &[]) },
        { "name": "run_operator", "description": "Run one operator with JSON props (see search_operators for examples). Answers the new node or scene's id, and for shader code whether it compiles. Edits until the next checkpoint undo together with one Ctrl+Z.",
          "inputSchema": object(json!({ "id": { "type": "string" }, "props": { "type": "object" } }), &["id"]) },
        { "name": "snapshot", "description": "Look at what the preview shows now (the selected scene, or the live one while it's selected): a PNG.", "inputSchema": none() },
        { "name": "video_frames", "description": "Look at a video the user gave as a reference (or a GIF, an image sequence's folder, a picture): frames from it as JPEGs, with the video's size and length. HAP movies can't be looked at yet.",
          "inputSchema": object(json!({ "path": { "type": "string", "description": "the file, as the user gave it" }, "count": { "type": "integer", "description": "frames spread evenly over it, 1..12 (default 6)" }, "times": { "type": "array", "items": { "type": "number" }, "description": "or: the seconds to look at (at most 12)" } }), &["path"]) },
        { "name": "show_check", "description": "What would go wrong at the show: missing files, shaders that don't build, scenes too heavy for this computer, no sound, no output, controllers not connected, lights not reached. Each is broken, to look at, or fine.", "inputSchema": none() },
        { "name": "shader_errors", "description": "Shader nodes whose code doesn't compile in the latest build, with the line and naga's message.", "inputSchema": none() },
        { "name": "listen", "description": "What the music is doing right now: each audio source (level, bass, mid, high, kick, snare, hat, beat, bar_phase) 0..1, and the input's name.", "inputSchema": none() },
        { "name": "generate_image", "description": "Have a model on the user's computer paint pictures for an AI Image node (velo.ai_image), from its prompt: they go into the node one by one as they're made (seconds each), and it plays them in turn like a Media List, on the beat or on every kick. Answers at once; don't wait for the pictures. Fails if the user has no image server running (Preferences → AI and agents).",
          "inputSchema": object(json!({ "node": { "type": "string", "description": "the AI Image node's id" }, "prompt": { "type": "string", "description": "what the pictures show, in English (image models read it best; sets the node's prompt, the one it has if left out): a subject, a style, colors, light" }, "count": { "type": "integer", "description": "how many pictures, 1..8 (default 1)" } }), &["node"]) },
        { "name": "generation_status", "description": "How an AI Image node's pictures are coming (every AI Image's, without node): being made (done of asked), held until its scene leaves the output, how many it plays, or why the last ones failed.",
          "inputSchema": object(json!({ "node": { "type": "string" } }), &[]) },
        { "name": "checkpoint", "description": "Close the current undo step: later edits undo separately.", "inputSchema": none() },
        { "name": "undo", "description": "Take back the last undo step (everything since the last checkpoint, if you edited).", "inputSchema": none() },
        { "name": "save_project", "description": "Save the project to its file (only if the user allowed it in Preferences → AI and agents).", "inputSchema": none() },
    ])
}

/// The line to Velo, opened on the first tool call.
pub struct Velo {
    lines: BufReader<TcpStream>,
    out: TcpStream,
    next: u64,
}

impl Velo {
    /// Connects to the Velo whose data folder is `dir` (default: the one Velo uses). `panel`:
    /// Velo's own AI panel started this bridge (the user is typing in Velo).
    pub fn connect(dir: Option<&Path>, panel: bool) -> Result<Self, String> {
        let off = "Velo isn't listening: open Velo, then Preferences → AI and agents → \"Let agents use Velo\"";
        let file = dir.map(Path::to_path_buf).or_else(data_dir).ok_or(off)?.join("agent.json");
        let info: Value = std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).ok_or(off)?;
        let port = info["port"].as_u64().ok_or(off)? as u16;
        let out = TcpStream::connect(("127.0.0.1", port)).map_err(|e| format!("{off} ({e})"))?;
        let lines = BufReader::new(out.try_clone().map_err(|e| e.to_string())?);
        let mut velo = Self { lines, out, next: 1 };
        velo.call("hello", json!({ "token": info["token"], "panel": panel }))?;
        Ok(velo)
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        writeln!(self.out, "{}", json!({ "id": id, "method": method, "params": params })).map_err(|e| e.to_string())?;
        let mut line = String::new();
        if self.lines.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            return Err("Velo closed the connection".into());
        }
        let reply: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        match reply.get("error") {
            Some(e) => Err(e.as_str().map_or_else(|| e.to_string(), String::from)),
            None => Ok(reply["result"].clone()),
        }
    }
}
