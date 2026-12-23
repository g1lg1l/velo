use serde_json::{Value, json};

use crate::*;

fn ok(s: &mut Session, id: &str, props: Value) {
    s.run(id, props).unwrap_or_else(|e| panic!("{id}: {e}"));
}

fn names(s: &Session) -> Vec<&str> {
    s.project.scenes.iter().map(|c| c.name.as_str()).collect()
}

/// A session with one scene, selected.
fn session() -> Session {
    let mut s = Session::default();
    ok(&mut s, "scene.add", json!({}));
    Session::with_project(s.project)
}

#[test]
fn undo_redo_round_trip() {
    let mut s = session();
    let original = s.project.clone();
    ok(&mut s, "scene.rename", json!({"name": "Intro"}));
    assert_eq!(names(&s), ["Intro"]);
    assert_eq!(s.undo_label(), Some("Rename Scene"));
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project, original);
    assert_eq!(s.redo_label(), Some("Rename Scene"));
    ok(&mut s, "edit.redo", json!({}));
    assert_eq!(names(&s), ["Intro"]);
    assert!(s.run("edit.redo", json!({})).is_err(), "nothing left to redo");
}

#[test]
fn a_step_copies_only_the_scene_it_changes_and_says_it_changed() {
    let mut s = session();
    ok(&mut s, "scene.add", json!({}));
    let (before, rev) = (s.project.clone(), s.revision());
    ok(&mut s, "scene.rename", json!({"name": "Intro"}));
    // the step kept shares the scene it didn't touch; the renamed one is a copy
    assert!(Arc::ptr_eq(&before.scenes[0], &s.project.scenes[0]) && !Arc::ptr_eq(&before.scenes[1], &s.project.scenes[1]));
    assert_ne!(s.revision(), rev, "an edit");
    let rev = s.revision();
    ok(&mut s, "scene.rename", json!({"name": "Intro"}));
    assert_eq!(s.revision(), rev, "the same name: no change");
    ok(&mut s, "edit.undo", json!({}));
    assert!(s.project == before && s.revision() != rev, "undo");
    let rev = s.revision();
    ok(&mut s, "edit.redo", json!({}));
    assert_ne!(s.revision(), rev, "redo");
    // a project opened in a new session never passes for one seen before
    assert_ne!(Session::with_project(s.project.clone()).revision(), s.revision());
}

#[test]
fn drags_merge_into_one_step() {
    let mut s = Session::default();
    for fps in [30.0, 40.0, 50.0] {
        s.run_merge("project.set_canvas", json!({"fps": fps}), "fps").unwrap();
    }
    s.close_merge();
    s.run_merge("project.set_canvas", json!({"fps": 24.0}), "fps").unwrap();
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project.canvas.fps, 50);
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project, Project::default());
}

#[test]
fn bad_input_changes_nothing() {
    let mut s = session();
    let original = s.project.clone();
    assert!(s.run("scene.rename", json!({})).is_err(), "a name is required");
    assert!(s.run("scene.rename", json!({"name": "   "})).is_err());
    assert!(s.run("scene.rename", json!({"scene": "s_nope", "name": "X"})).is_err());
    assert!(s.run("scene.select", json!({})).is_err());
    assert!(s.run("scene.select", json!({"scene": "s_nope"})).is_err());
    assert!(s.run("scene.remove", json!({"scene": "s_nope"})).is_err());
    assert!(s.run("project.set_canvas", json!({"fps": "fast"})).is_err());
    assert!(s.run("does.not_exist", json!({})).is_err());
    assert_eq!(s.project, original);
    assert_eq!(s.undo_label(), None);
}

#[test]
fn values_are_clamped_and_noops_skip_history() {
    let mut s = Session::default();
    ok(&mut s, "project.set_canvas", json!({"width": 1e9, "height": 0, "fps": 1000}));
    assert_eq!(s.project.canvas, Canvas { width: 8192, height: 16, fps: 240 });
    ok(&mut s, "edit.undo", json!({}));
    ok(&mut s, "project.set_canvas", json!({"fps": 60}));
    assert_eq!(s.undo_label(), None, "setting the same value is not an undo step");
}

#[test]
fn scenes_keep_their_ids_through_add_select_rename_remove() {
    let mut s = Session::default();
    assert!(s.run("scene.remove", json!({})).is_err(), "nothing to delete");
    ok(&mut s, "scene.add", json!({}));
    ok(&mut s, "scene.add", json!({}));
    ok(&mut s, "scene.add", json!({"name": "Drop"}));
    assert_eq!(names(&s), ["Scene 1", "Scene 2", "Drop"]);
    let ids: Vec<String> = s.project.scenes.iter().map(|c| c.id.clone()).collect();
    for id in &ids {
        assert!(id.len() == 6 && id.starts_with("s_") && id[2..].chars().all(|c| c.is_ascii_alphanumeric()), "{id}");
    }
    assert!(ids.iter().enumerate().all(|(i, id)| !ids[..i].contains(id)), "ids are unique");
    assert_eq!(s.active_scene.as_ref(), Some(&ids[2]), "a new scene is selected");
    // selecting is not an edit: no undo step for it
    let before = s.project.clone();
    ok(&mut s, "scene.select", json!({"scene": ids[0]}));
    assert_eq!(s.undo_label(), Some("New Scene"));
    assert_eq!(s.project, before, "selecting doesn't touch the document (nothing to save)");
    ok(&mut s, "scene.rename", json!({"scene": ids[1], "name": "Build"}));
    assert_eq!(s.project.scenes[1].id, ids[1], "renaming keeps the id");
    ok(&mut s, "scene.remove", json!({}));
    assert_eq!(names(&s), ["Build", "Drop"]);
    assert_eq!(s.active_scene.as_ref(), Some(&ids[1]), "the next one takes over");
    ok(&mut s, "scene.remove", json!({"scene": ids[2]}));
    assert_eq!(s.active_scene.as_ref(), Some(&ids[1]), "deleting another keeps the selection");
    ok(&mut s, "scene.remove", json!({}));
    assert!(s.project.scenes.is_empty() && s.active_scene.is_none());
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&s), ["Build"]);
    assert_eq!(s.active().map(|c| c.id.as_str()), Some(ids[1].as_str()), "undo brings the scene back, selected");
}

#[test]
fn text_files_become_text_list_items() {
    assert_eq!(file_items(b"One\r\n  Two\n\n", "txt"), ["One", "Two"], "a line an item");
    assert_eq!(file_items(b"Intro\nfirst line\n\n\nDrop\n", "TXT"), ["Intro\nfirst line", "Drop"], "empty lines part blocks");
    // Excel's Italian CSV: semicolons, quotes, a newline in a cell, Windows-1252
    let csv = b"Nome;Ruolo\n\"Rossi; Mario\";\"DJ \"\"set\"\"\nlive\"\n\xC8 l\x92ora;\n";
    assert_eq!(file_items(csv, "csv"), ["Nome\nRuolo", "Rossi; Mario\nDJ \"set\"\nlive", "È l’ora"]);
    assert_eq!(file_items("\u{FEFF}a,b\tc\r\n".as_bytes(), "tsv"), ["a,b\nc"]);
}

#[test]
fn a_texts_placeholders_show_the_clock() {
    let at = |h: u32, m: u32, s: u32| h * 3600 + m * 60 + s;
    assert!(matches!(live_text("VELO", 0, 128.0), std::borrow::Cow::Borrowed("VELO")), "no braces, nothing made");
    assert_eq!(live_text("{time} at {bpm} BPM", at(21, 5, 59), 127.6), "21:05 at 128 BPM");
    assert_eq!(live_text("{time}", at(0, 0, 0), 0.0), "00:00");
    assert_eq!(live_text("doors {to 23:00}", at(22, 55, 1), 0.0), "doors 4:59");
    assert_eq!(live_text("{to 23:00}", at(21, 55, 1), 0.0), "1:04:59", "over an hour");
    assert_eq!(live_text("{to 23:00}", at(23, 0, 0), 0.0), "0:00");
    assert_eq!(live_text("{to 23:00}", at(1, 30, 0), 0.0), "0:00", "after it");
    assert_eq!(live_text("{to 1:00}", at(23, 30, 0), 0.0), "1:30:00", "past long ago: tomorrow's");
    assert_eq!(live_text("{to 23:00}", at(10, 0, 0), 0.0), "13:00:00");
    assert_eq!(live_text("{x} {to 25:00} {time {{bpm}", at(9, 7, 0), 120.0), "{x} {to 25:00} {time {120", "the rest stays as typed");
    assert_eq!(live_text("{time", at(9, 7, 0), 0.0), "{time");
}

#[test]
fn scenes_move_in_one_undo_step() {
    let mut s = Session::default();
    for name in ["A", "B", "C"] {
        ok(&mut s, "scene.add", json!({"name": name}));
    }
    let a = s.project.scenes[0].id.clone();
    ok(&mut s, "scene.move", json!({"scene": a, "to": 2}));
    assert_eq!(names(&s), ["B", "C", "A"]);
    assert_eq!(s.active().map(|c| c.name.as_str()), Some("C"), "the selection stays on its scene");
    ok(&mut s, "scene.move", json!({"to": 99}));
    assert_eq!(names(&s), ["B", "A", "C"], "past the end is the last place");
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&s), ["B", "C", "A"]);
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(names(&s), ["A", "B", "C"]);
    assert!(s.run("scene.move", json!({"scene": "s_nope", "to": 0})).is_err());
}

#[test]
fn project_round_trips_through_ron() {
    let mut s = session();
    ok(&mut s, "scene.add", json!({"name": "Drop"}));
    ok(&mut s, "project.set_canvas", json!({"width": 1280, "height": 720, "fps": 30}));
    let text = ron::ser::to_string_pretty(&s.project, ron::ser::PrettyConfig::default()).unwrap();
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
    // a file missing fields takes the defaults
    let sparse: Project = ron::from_str(r#"(scenes: [(id: "s_7Kq2", name: "Drop")])"#).unwrap();
    assert_eq!((sparse.format, sparse.canvas), (FORMAT, Canvas::default()));
}

#[test]
fn registry_is_consistent() {
    for (i, op) in OPERATORS.iter().enumerate() {
        assert!(OPERATORS[..i].iter().all(|o| o.id != op.id), "duplicate id {}", op.id);
        assert!(serde_json::from_str::<Value>(op.example).is_ok(), "{} example", op.id);
    }
}

#[test]
fn norm_round_trips() {
    for info in &CANVAS {
        let v = info.from_norm(0.37);
        assert!((info.from_norm(info.to_norm(v)) - v).abs() <= v.abs() * 1e-4 + 1e-4);
        assert_eq!(info.clamp(info.default), info.default);
    }
}

// ---- graph ----------------------------------------------------------------

/// Adds a node to the active scene and returns its id.
fn add(s: &mut Session, kind: &str, x: f32) -> String {
    ok(s, "node.add", json!({ "kind": kind, "pos": [x, 0.0] }));
    s.active().unwrap().nodes.last().unwrap().id.clone()
}

fn connect(s: &mut Session, from: &str, to: &str, port: u8) -> Result<(), String> {
    s.run("edge.connect", json!({ "from": [from, 0], "to": [to, port] }))
}

fn wires(s: &Session) -> Vec<(String, String, u8)> {
    s.active().unwrap().edges.iter().map(|e| (e.from.0.clone(), e.to.0.clone(), e.to.1)).collect()
}

#[test]
fn nodes_add_with_fresh_ids_and_names() {
    let mut s = session();
    let a = add(&mut s, "velo.noise", 0.0);
    let b = add(&mut s, "velo.noise", 200.0);
    ok(&mut s, "node.add", json!({ "kind": "velo.blur", "name": "Rumore" }));
    let names: Vec<&str> = s.active().unwrap().nodes.iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["Noise", "Noise 2", "Rumore"], "a taken name gets a number; the UI may pass its own (translated) name");
    assert!(a != b && a.len() == 6 && a.starts_with("n_"), "{a} {b}");
    assert_eq!(s.undo_label(), Some("Add Node"));
    assert!(s.run("node.add", json!({ "kind": "velo.nope" })).is_err());
    assert!(s.run("node.add", json!({ "kind": "velo.noise", "scene": "s_nope" })).is_err());
    ok(&mut s, "node.rename", json!({ "node": a, "name": " Tunnel " }));
    assert_eq!(s.active().unwrap().node(&a).unwrap().name, "Tunnel");
    assert!(s.run("node.rename", json!({ "node": a, "name": "" })).is_err());
}

#[test]
fn nodes_are_grouped_and_notes_written_on_the_canvas() {
    let mut s = session();
    let (a, b, c) = (add(&mut s, "velo.noise", 0.0), add(&mut s, "velo.blur", 200.0), add(&mut s, "velo.color", 400.0));
    ok(&mut s, "group.add", json!({ "nodes": [a, b], "name": "Smoke" }));
    let group = s.active().unwrap().groups[0].clone();
    assert!(group.id.starts_with("g_") && group.name == "Smoke" && group.nodes == [a.clone(), b.clone()], "{group:?}");
    assert!(s.run("group.add", json!({ "nodes": ["n_nope"] })).is_err(), "a group holds nodes of the scene");
    // a node sits in one group: grouped again, it leaves the first
    ok(&mut s, "group.add", json!({ "nodes": [b, c] }));
    let groups = &s.active().unwrap().groups;
    assert_eq!((groups[0].nodes.clone(), groups[1].nodes.clone()), (vec![a.clone()], vec![b.clone(), c.clone()]));
    ok(&mut s, "group.rename", json!({ "group": group.id, "name": "Fog" }));
    assert_eq!(s.active().unwrap().groups[0].name, "Fog");
    // deleted, a node leaves its group, and the group goes with its last node
    ok(&mut s, "node.remove", json!({ "node": a }));
    assert_eq!(s.active().unwrap().groups.len(), 1);
    let last = s.active().unwrap().groups[0].id.clone();
    ok(&mut s, "group.remove", json!({ "group": last }));
    assert!(s.active().unwrap().groups.is_empty() && s.active().unwrap().node(&b).is_some(), "ungrouped, the nodes stay");

    ok(&mut s, "note.add", json!({ "pos": [-40.0, -80.0], "text": "SMOKE" }));
    let note = s.active().unwrap().notes[0].clone();
    assert!(note.id.starts_with("x_") && note.text == "SMOKE" && note.size == 1.0, "{note:?}");
    ok(&mut s, "note.set", json!({ "note": note.id, "text": "FOG", "pos": [10.0, 20.0], "size": 0.6 }));
    let note = s.active().unwrap().notes[0].clone();
    assert_eq!((note.text.as_str(), note.pos, note.size), ("FOG", [10.0, 20.0], 0.6));
    // how the words are set: each on its own, the others as they were
    ok(&mut s, "note.set", json!({ "note": note.id, "bold": true, "mono": true }));
    ok(&mut s, "note.set", json!({ "note": note.id, "italic": true, "mono": false }));
    let set = &s.active().unwrap().notes[0];
    assert_eq!((set.mono, set.bold, set.italic, set.size), (false, true, true, 0.6));
    ok(&mut s, "note.remove", json!({ "note": note.id }));
    assert!(s.active().unwrap().notes.is_empty());
    assert!(s.run("note.remove", json!({ "note": note.id })).is_err());
}

#[test]
fn cables_tie_slide_and_untie() {
    let mut s = session();
    let a = add(&mut s, "velo.noise", 0.0);
    let cables = [format!("{a}/0"), Tie::line(&a, "n_x/1")];
    ok(&mut s, "tie.add", json!({ "pos": [100.0, 20.0], "cables": cables }));
    let tie = s.active().unwrap().ties[0].clone();
    assert!(tie.id.starts_with("t_") && tie.cables == cables, "{tie:?}");
    assert!(s.run("tie.add", json!({ "pos": [0, 0], "cables": [] })).is_err(), "a tie holds something");
    for x in [110.0, 130.0] {
        s.run_merge("tie.move", json!({ "tie": tie.id, "pos": [x, 20.0] }), "tie.move").unwrap();
    }
    s.close_merge();
    assert_eq!(s.active().unwrap().ties[0].pos, [130.0, 20.0]);
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.active().unwrap().ties[0].pos, [100.0, 20.0], "the slide undoes at once");
    ok(&mut s, "tie.remove", json!({ "tie": tie.id }));
    assert!(s.active().unwrap().ties.is_empty());
    assert!(s.run("tie.remove", json!({ "tie": tie.id })).is_err());
    // a project with ties saves them, one without has no trace of them
    ok(&mut s, "edit.undo", json!({}));
    let text = serde_json::to_string(&s.project).unwrap();
    assert!(text.contains("\"ties\""));
    let back: Project = serde_json::from_str(&text).unwrap();
    assert_eq!(back.scenes[0].ties, s.active().unwrap().ties);
}

#[test]
fn a_node_drag_is_one_undo_step() {
    let mut s = session();
    let a = add(&mut s, "velo.noise", 0.0);
    for x in [10.0, 20.0, 30.0] {
        s.run_merge("node.move", json!({ "node": a, "pos": [x, 5.0] }), "node.move").unwrap();
    }
    s.close_merge();
    assert_eq!(s.active().unwrap().node(&a).unwrap().pos, [30.0, 5.0]);
    assert_eq!(s.undo_label(), Some("Move Node"));
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.active().unwrap().node(&a).unwrap().pos, [0.0, 0.0], "the whole drag undoes at once");
    // a group drag moves every node by the same offset
    let b = add(&mut s, "velo.blur", 200.0);
    for _ in 0..2 {
        s.run_merge("node.move", json!({ "nodes": [a, b], "by": [5.0, -1.0] }), "node.move").unwrap();
    }
    s.close_merge();
    let pos = |s: &Session, id: &str| s.active().unwrap().node(id).unwrap().pos;
    assert_eq!((pos(&s, &a), pos(&s, &b)), ([10.0, -2.0], [210.0, -2.0]));
    assert!(s.run("node.move", json!({ "node": a })).is_err(), "pos is required");
    assert!(s.run("node.move", json!({ "nodes": [a, "n_nope"], "by": [1, 1] })).is_err());
    assert_eq!(pos(&s, &a), [10.0, -2.0], "a failed move moves nothing");
    ok(&mut s, "edit.undo", json!({}));
    ok(&mut s, "edit.undo", json!({}));
    ok(&mut s, "edit.undo", json!({}));
    assert!(s.active().unwrap().nodes.is_empty());
}

#[test]
fn a_blend_shows_the_inputs_it_asks_for_and_every_wired_one() {
    let mut s = session();
    let noise = add(&mut s, "velo.noise", 0.0);
    let blend = add(&mut s, BLEND, 200.0);
    let shown = |s: &Session| inputs_shown(s.active().unwrap(), s.active().unwrap().node(&blend).unwrap());
    assert_eq!(shown(&s), 2, "two to start");
    ok(&mut s, "node.set_param", json!({ "node": blend, "param": "inputs", "value": 5.0 }));
    assert_eq!(shown(&s), 5);
    connect(&mut s, &noise, &blend, 9).unwrap();
    assert_eq!(shown(&s), 10, "a wire into the tenth keeps it shown");
    let scene = s.active().unwrap();
    assert_eq!(engine_param(scene, scene.node(&blend).unwrap(), "inputs"), Some([10.0, 0.0, 0.0, 0.0]), "and the engine reads it");
    let blur = add(&mut s, "velo.blur", 400.0);
    assert_eq!(inputs_shown(s.active().unwrap(), s.active().unwrap().node(&blur).unwrap()), 1, "any other kind: all it has");
    // a Switch shows its count, up to sixteen
    let switch = add(&mut s, SWITCH, 600.0);
    ok(&mut s, "node.set_param", json!({ "node": switch, "param": "count", "value": 12.0 }));
    assert_eq!(inputs_shown(s.active().unwrap(), s.active().unwrap().node(&switch).unwrap()), 12);
    connect(&mut s, &noise, &switch, 15).unwrap();
    assert_eq!(inputs_shown(s.active().unwrap(), s.active().unwrap().node(&switch).unwrap()), 16, "the sixteenth wired");
    // a Shader FX shows its map when its code declares one, or one is wired
    let fx = add(&mut s, SHADER_FX, 800.0);
    let shown = |s: &Session| inputs_shown(s.active().unwrap(), s.active().unwrap().node(&fx).unwrap());
    assert_eq!(shown(&s), 1, "the picture alone");
    let two = r#"/*{ "name": "Two", "category": "effect", "inputs": [{ "id": "src", "type": "texture" }, { "id": "map", "type": "texture" }] }*/"#;
    ok(&mut s, "node.set_code", json!({ "node": fx, "code": two }));
    assert_eq!(shown(&s), 2, "and its map");
    connect(&mut s, &noise, &fx, 1).unwrap();
    ok(&mut s, "node.set_code", json!({ "node": fx, "code": "/*{ \"name\": \"One\" }*/" }));
    assert_eq!(shown(&s), 2, "a wired map stays shown");
}

#[test]
fn wires_follow_the_rules() {
    let mut s = session();
    let noise = add(&mut s, "velo.noise", 0.0);
    let blur = add(&mut s, "velo.blur", 200.0);
    let color = add(&mut s, "velo.color", 400.0);
    let feedback = add(&mut s, "velo.feedback", 600.0);
    let blend = add(&mut s, "velo.blend", 800.0);
    connect(&mut s, &noise, &blur, 0).unwrap();
    connect(&mut s, &blur, &color, 0).unwrap();
    assert!(connect(&mut s, &blur, &blur, 0).is_err(), "no node feeds itself");
    assert!(connect(&mut s, &color, &blur, 1).is_err(), "Blur has one input");
    assert!(s.run("edge.connect", json!({ "from": [noise, 1], "to": [blur, 0] })).is_err(), "Noise has one output");
    assert!(connect(&mut s, &color, &noise, 0).is_err(), "Noise has no input");
    // color → blur would close blur → color → blur
    let before = s.project.clone();
    assert!(connect(&mut s, &color, &blur, 0).unwrap_err().contains("Feedback"));
    assert_eq!(s.project, before, "a refused wire changes nothing");
    // …but a loop through Feedback is the point of Feedback
    connect(&mut s, &color, &feedback, 0).unwrap();
    connect(&mut s, &feedback, &blend, 0).unwrap();
    connect(&mut s, &blend, &feedback, 0).unwrap();
    connect(&mut s, &noise, &blend, 1).unwrap();
    // an input takes one wire: connecting again replaces it
    connect(&mut s, &blur, &blend, 1).unwrap();
    assert_eq!(s.active().unwrap().wire_into(&blend, 1).unwrap().from.0, blur);
    assert_eq!(wires(&s).len(), 5);
    ok(&mut s, "edge.disconnect", json!({ "to": [blend, 1] }));
    assert!(s.active().unwrap().wire_into(&blend, 1).is_none());
    assert!(s.run("edge.disconnect", json!({ "to": [blend, 1] })).is_err(), "nothing left to unplug");
    assert_eq!(s.undo_label(), Some("Disconnect"));
    // numbers into numbers, pictures into pictures; a Probe is the signal node a picture goes into
    let (probe, remap) = (add(&mut s, PROBE, 1000.0), add(&mut s, REMAP, 1200.0));
    connect(&mut s, &noise, &probe, 0).unwrap();
    assert!(connect(&mut s, &noise, &remap, 0).unwrap_err().contains("Probe"));
    connect(&mut s, &probe, &remap, 0).unwrap();
    assert!(connect(&mut s, &remap, &probe, 0).is_err(), "a signal doesn't go into a Probe");
    assert!(connect(&mut s, &probe, &blur, 0).is_err(), "nor its signal into a picture's input");
}

#[test]
fn removing_a_node_takes_its_wires_and_undo_brings_both_back() {
    let mut s = session();
    let noise = add(&mut s, "velo.noise", 0.0);
    let blur = add(&mut s, "velo.blur", 200.0);
    let out = add(&mut s, "velo.output", 400.0);
    connect(&mut s, &noise, &blur, 0).unwrap();
    connect(&mut s, &blur, &out, 0).unwrap();
    let before = s.project.clone();
    ok(&mut s, "node.remove", json!({ "node": blur }));
    assert!(s.active().unwrap().node(&blur).is_none() && wires(&s).is_empty());
    assert!(s.run("node.remove", json!({ "node": blur })).is_err());
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project, before);
}

#[test]
fn graphs_round_trip_through_ron() {
    let mut s = session();
    let noise = add(&mut s, "velo.noise", 0.0);
    let out = add(&mut s, "velo.output", 240.5);
    connect(&mut s, &noise, &out, 0).unwrap();
    let text = ron::ser::to_string_pretty(&s.project, ron::ser::PrettyConfig::default()).unwrap();
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
    // scenes from before the canvas load as empty graphs
    let old: Project = ron::from_str(r#"(scenes: [(id: "s_7Kq2", name: "Drop")])"#).unwrap();
    assert!(old.scenes[0].nodes.is_empty() && old.scenes[0].edges.is_empty());
}

#[test]
fn the_catalog_is_consistent() {
    for (i, k) in NODE_KINDS.iter().enumerate() {
        assert!(NODE_KINDS[..i].iter().all(|o| o.id != k.id), "duplicate kind {}", k.id);
        assert!(k.id.starts_with("velo."), "{}", k.id);
        let (ins, outs) = (k.inputs.len(), k.outputs.len());
        match k.category {
            // a generator reads no picture, bar Particles' and Mesh's: emit and sprite, skin feed them, they aren't what they show
            Category::Generator => assert_eq!(
                (ins, outs),
                (
                    if k.id == PARTICLES {
                        2
                    } else if k.id == MESH {
                        1
                    } else {
                        0
                    },
                    1
                ),
                "{}",
                k.id
            ),
            Category::Effect => assert!(ins >= 1 && outs == 1, "{}", k.id),
            Category::Composite | Category::Control => assert!(ins >= 2 && outs == 1, "{}", k.id),
            Category::Output => assert!(ins >= 1 && outs == 0, "{}", k.id),
            // the signal engine reads two inputs at most
            Category::Signal => assert!(ins <= 2 && outs >= 1, "{}", k.id),
        }
    }
    assert!(node_kind(FEEDBACK).is_some());
}

#[test]
fn the_menu_shows_each_group_once_logic_after_the_signals_that_feed_it() {
    let mut groups: Vec<&str> = Vec::new();
    for g in NODE_KINDS.iter().map(NodeKind::group) {
        if groups.last() != Some(&g) {
            assert!(!groups.contains(&g), "{g} comes twice in the catalog's order");
            groups.push(g);
        }
    }
    assert_eq!(groups[groups.len() - 2..], ["Signals", "Logic"]);
    assert_eq!((node_kind(AUDIO).unwrap().group(), node_kind(COMPARE).unwrap().group(), node_kind(TIMER).unwrap().group()), ("Signals", "Logic", "Logic"));
}

#[test]
fn a_parameter_drag_is_one_undo_step_and_values_round_trip() {
    let mut s = session();
    let noise = add(&mut s, "velo.noise", 0.0);
    for v in [1.0, 2.0, 3.5] {
        s.run_merge("node.set_param", json!({ "node": noise, "param": "scale", "value": v }), "param").unwrap();
    }
    s.close_merge();
    let params = |s: &Session| s.active().unwrap().node(&noise).unwrap().params.clone();
    assert_eq!(params(&s)["scale"], [3.5, 0.0, 0.0, 0.0]);
    assert_eq!(s.undo_label(), Some("Set Parameter"));
    ok(&mut s, "node.set_param", json!({ "node": noise, "param": "tint", "value": [1.0, 0.5, 0.25, 1.0] }));
    ok(&mut s, "node.set_param", json!({ "node": noise, "param": "radial", "value": true }));
    assert_eq!((params(&s)["tint"], params(&s)["radial"][0]), ([1.0, 0.5, 0.25, 1.0], 1.0));
    // bad values change nothing
    let before = s.project.clone();
    assert!(s.run("node.set_param", json!({ "node": noise, "param": "scale", "value": [] })).is_err());
    assert!(s.run("node.set_param", json!({ "node": noise, "param": "scale", "value": [1, 2, 3, 4, 5] })).is_err());
    assert!(s.run("node.set_param", json!({ "node": noise, "param": "", "value": 1 })).is_err());
    assert!(s.run("node.set_param", json!({ "node": "n_nope", "param": "scale", "value": 1 })).is_err());
    assert_eq!(s.project, before);
    // saved and loaded; a node without changes writes no params at all
    let text = ron::ser::to_string_pretty(&s.project, ron::ser::PrettyConfig::default()).unwrap();
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
    add(&mut s, "velo.blur", 200.0);
    let plain = ron::ser::to_string(&s.active().unwrap().nodes[1]).unwrap();
    assert!(!plain.contains("params"), "{plain}");
    // the drag undoes at once, the later edits one by one
    ok(&mut s, "edit.undo", json!({}));
    ok(&mut s, "edit.undo", json!({}));
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(params(&s).len(), 1);
    ok(&mut s, "edit.undo", json!({}));
    assert!(params(&s).is_empty());
    // a duplicate starts from its original's values
    ok(&mut s, "node.add", json!({ "kind": "velo.noise", "params": { "scale": [9.0, 0.0, 0.0, 0.0] } }));
    assert_eq!(s.active().unwrap().nodes.last().unwrap().params["scale"][0], 9.0);
}

#[test]
fn a_mappings_surfaces_are_added_and_removed_by_hand_or_come_with_a_wire() {
    let mut s = session();
    let (noise, map) = (add(&mut s, "velo.noise", 0.0), add(&mut s, MAPPING, 200.0));
    let there = |s: &Session| {
        let scene = s.active().unwrap();
        (0..SURFACES).filter_map(|n| surface(scene, scene.node(&map).unwrap(), n).map(|shape| (n + 1, shape))).collect::<Vec<_>>()
    };
    // as before surfaces were added by hand: one for each wired input, a quad
    ok(&mut s, "edge.connect", json!({ "from": [noise, 0], "to": [map, 1] }));
    assert_eq!(there(&s), [(2, Surface::Quad)]);
    // added by hand: the first that isn't there, with nothing wired; a triangle the next
    ok(&mut s, "surface.add", json!({ "node": map }));
    ok(&mut s, "surface.add", json!({ "node": map, "triangle": true }));
    assert_eq!(there(&s), [(1, Surface::Quad), (2, Surface::Quad), (3, Surface::Triangle)]);
    // what the engine is told of each: its shape, and whether a picture is wired into it
    let told = |s: &Session, n: usize| engine_param(s.active().unwrap(), s.active().unwrap().node(&map).unwrap(), &format!("shape_{n}")).map(|v| [v[0], v[1]]);
    assert_eq!([told(&s, 1), told(&s, 2), told(&s, 3), told(&s, 4)], [Some([1.0, 0.0]), Some([1.0, 1.0]), Some([2.0, 0.0]), Some([0.0, 0.0])]);
    // removed: its wire and its corners go with it, in one step
    ok(&mut s, "node.set_param", json!({ "node": map, "param": "top_2", "value": [0.1, 0.1, 0.4, 0.1] }));
    ok(&mut s, "surface.remove", json!({ "node": map, "surface": 2 }));
    assert_eq!(there(&s), [(1, Surface::Quad), (3, Surface::Triangle)]);
    let scene = s.active().unwrap();
    assert!(scene.wire_into(&map, 1).is_none() && !scene.node(&map).unwrap().params.contains_key("top_2"));
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(there(&s).len(), 3);
    assert!(s.active().unwrap().wire_into(&map, 1).is_some(), "undone: wired again");
    ok(&mut s, "edit.redo", json!({}));
    assert!(s.run("surface.remove", json!({ "node": map, "surface": 2 })).is_err(), "not there");
    assert!(s.run("surface.remove", json!({ "node": map, "surface": 17 })).is_err());
    assert!(s.run("surface.add", json!({ "node": noise })).is_err(), "a Noise has no surfaces");
    // corners left behind by a surface that was wired, moved and unwired don't come back with a new one
    ok(&mut s, "node.set_param", json!({ "node": map, "param": "top_2", "value": [0.3, 0.3, 0.6, 0.3] }));
    ok(&mut s, "surface.add", json!({ "node": map }));
    assert!(there(&s).contains(&(2, Surface::Quad)) && !s.active().unwrap().node(&map).unwrap().params.contains_key("top_2"));
    ok(&mut s, "surface.remove", json!({ "node": map, "surface": 2 }));
    // sixteen at most
    for _ in 0..14 {
        ok(&mut s, "surface.add", json!({ "node": map }));
    }
    assert_eq!(there(&s).len(), SURFACES);
    assert!(s.run("surface.add", json!({ "node": map })).is_err());
}

#[test]
fn mappings_add_once_change_in_one_drag_step_and_go() {
    let mut s = session();
    let kaleido = add(&mut s, "velo.kaleido", 0.0);
    let maps = |s: &Session| s.active().unwrap().node(&kaleido).unwrap().mappings.clone();
    let zoom_kick = json!({ "node": kaleido, "param": "zoom", "source": "kick" });
    ok(&mut s, "mapping.add", zoom_kick.clone());
    // the kick of the scene's Audio In, added for it
    let audio = s.active().unwrap().nodes.iter().find(|n| n.kind == AUDIO).map(|n| n.id.clone()).expect("an Audio In");
    assert_eq!(maps(&s), vec![Mapping { param: "zoom".into(), source: format!("{audio}/4"), amount: 0.5, attack_ms: 5.0, release_ms: 150.0, invert: false }]);
    assert_eq!(s.undo_label(), Some("Map Source"));
    // the same source again: nothing new, no undo step
    ok(&mut s, "mapping.add", zoom_kick.clone());
    assert_eq!(maps(&s).len(), 1);
    ok(&mut s, "mapping.add", json!({ "node": kaleido, "param": "zoom", "source": "bass" }));
    assert_eq!(maps(&s).len(), 2, "several sources on one parameter");
    assert_eq!(s.active().unwrap().nodes.iter().filter(|n| n.kind == AUDIO).count(), 1, "one Audio In for both");
    // an Alt-drag of the amount is one step, clamped
    for a in [0.6, 0.9, 1.7] {
        s.run_merge("mapping.set", json!({ "node": kaleido, "param": "zoom", "source": "kick", "amount": a }), "amount").unwrap();
    }
    s.close_merge();
    assert_eq!(maps(&s)[0].amount, 1.0);
    ok(&mut s, "mapping.set", json!({ "node": kaleido, "param": "zoom", "source": "kick", "attack_ms": -3.0, "release_ms": 1e9, "invert": true }));
    assert_eq!((maps(&s)[0].attack_ms, maps(&s)[0].release_ms, maps(&s)[0].invert), (0.0, Mapping::MAX_MS, true));
    // bad input changes nothing
    let before = s.project.clone();
    assert!(s.run("mapping.add", json!({ "node": kaleido, "param": "zoom", "source": "cowbell" })).is_err());
    assert!(s.run("mapping.add", json!({ "node": kaleido, "param": " ", "source": "kick" })).is_err());
    assert!(s.run("mapping.add", json!({ "node": "n_nope", "param": "zoom", "source": "kick" })).is_err());
    assert!(s.run("mapping.set", json!({ "node": kaleido, "param": "spin", "source": "kick", "amount": 0.1 })).is_err(), "not mapped");
    assert!(s.run("mapping.remove", json!({ "node": kaleido, "param": "spin", "source": "kick" })).is_err());
    assert_eq!(s.project, before);
    // saved and loaded
    let text = ron::ser::to_string_pretty(&s.project, ron::ser::PrettyConfig::default()).unwrap();
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
    ok(&mut s, "mapping.remove", zoom_kick);
    assert_eq!(maps(&s).iter().map(|m| m.source.clone()).collect::<Vec<_>>(), [format!("{audio}/1")]);
    // undo walks back: remove, the settings, the drag, the second source
    for left in [2, 2, 2, 1] {
        ok(&mut s, "edit.undo", json!({}));
        assert_eq!(maps(&s).len(), left);
    }
    assert_eq!(maps(&s)[0].amount, 0.5, "the drag undoes at once");
}

#[test]
fn files_from_before_mappings_load_and_nodes_without_them_write_none() {
    let old: Project = ron::from_str(r#"(scenes: [(id: "s_1", name: "Drop", nodes: [(id: "n_1", kind: "velo.noise", name: "Noise", pos: (0.0, 0.0))])])"#).unwrap();
    assert!(old.scenes[0].nodes[0].mappings.is_empty());
    let plain = ron::ser::to_string(&old.scenes[0].nodes[0]).unwrap();
    assert!(!plain.contains("mappings"), "{plain}");
    let m = Mapping { param: "zoom".into(), source: "kick".into(), amount: 0.5, attack_ms: 5.0, release_ms: 150.0, invert: false };
    assert!(!ron::ser::to_string(&m).unwrap().contains("invert"), "invert is written only when on");
}

#[test]
fn launch_settings_set_clamp_undo_and_load_from_old_files() {
    let mut s = session();
    let launch = |s: &Session| s.active().unwrap().launch;
    assert_eq!(launch(&s), Launch { transition: Transition::Crossfade, duration: 4.0, quantize: Quantize::Bar }, "a bar's wait, a crossfade of a bar");
    ok(&mut s, "scene.set_launch", json!({ "transition": "Cut", "quantize": "Bars4" }));
    assert_eq!(launch(&s), Launch { transition: Transition::Cut, duration: 4.0, quantize: Quantize::Bars4 });
    assert_eq!(s.undo_label(), Some("Set Launch"));
    ok(&mut s, "scene.set_launch", json!({ "duration": 99.6 }));
    assert_eq!(launch(&s).duration, 32.0, "clamped to whole beats");
    ok(&mut s, "scene.set_launch", json!({ "duration": 2.4 }));
    assert_eq!(launch(&s).duration, 2.0);
    let before = s.project.clone();
    assert!(s.run("scene.set_launch", json!({ "quantize": "Sometimes" })).is_err());
    assert!(s.run("scene.set_launch", json!({ "scene": "s_nope", "duration": 1 })).is_err());
    assert_eq!(s.project, before);
    ok(&mut s, "edit.undo", json!({}));
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(launch(&s).duration, 4.0);
    // saved and loaded; files from before launching take the defaults
    let text = ron::ser::to_string_pretty(&s.project, ron::ser::PrettyConfig::default()).unwrap();
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
    let old: Project = ron::from_str(r#"(scenes: [(id: "s_1", name: "Drop")])"#).unwrap();
    assert_eq!(old.scenes[0].launch, Launch::default());
    assert_eq!(Quantize::ALL.map(Quantize::beats), [0.0, 1.0, 4.0, 16.0]);
}

// ---- macros, variations, bindings -----------------------------------------

#[test]
fn macros_set_rename_assign_and_undo() {
    let mut s = session();
    let kaleido = add(&mut s, "velo.kaleido", 0.0);
    let macros = |s: &Session| s.active().unwrap().macros.clone();
    assert_eq!(macros(&s), <[Macro; MACROS]>::default(), "eight unnamed macros at 0");
    // a knob drag is one undo step, clamped
    for v in [0.2, 0.5, 1.4] {
        s.run_merge("macro.set", json!({ "index": 2, "value": v }), "macro 2").unwrap();
    }
    s.close_merge();
    assert_eq!(macros(&s)[2].value, 1.0);
    assert_eq!(s.undo_label(), Some("Set Macro"));
    ok(&mut s, "macro.rename", json!({ "index": 2, "name": " Energy " }));
    assert_eq!(macros(&s)[2].name, "Energy");
    // assigned from a parameter: its stored value → the maximum the inspector passes
    ok(&mut s, "node.set_param", json!({ "node": kaleido, "param": "zoom", "value": 1.5 }));
    ok(&mut s, "macro.assign", json!({ "index": 2, "node": kaleido, "param": "zoom", "max": 4.0 }));
    assert_eq!(macros(&s)[2].targets, [MacroTarget { node: kaleido.clone(), param: "zoom".into(), min: 1.5, max: 4.0 }]);
    assert_eq!(s.active().unwrap().driver(&kaleido, "zoom").map(|(i, t)| (i, t.at(0.5))), Some((2, 2.75)));
    // another macro takes it over: one driver per parameter
    ok(&mut s, "macro.assign", json!({ "index": 0, "node": kaleido, "param": "zoom", "min": 1.0, "max": 2.0 }));
    assert!(macros(&s)[2].targets.is_empty() && macros(&s)[0].targets.len() == 1);
    ok(&mut s, "macro.assign", json!({ "index": 0, "node": kaleido, "param": "spin" }));
    assert_eq!((macros(&s)[0].targets[1].min, macros(&s)[0].targets[1].max), (0.0, 1.0), "nothing stored, no range given: 0 → 1");
    // a range drag is one step
    for max in [2.5, 3.0] {
        s.run_merge("macro.target", json!({ "index": 0, "node": kaleido, "param": "zoom", "max": max }), "range").unwrap();
    }
    s.close_merge();
    assert_eq!(macros(&s)[0].targets[0].max, 3.0);
    // bad input changes nothing
    let before = s.project.clone();
    assert!(s.run("macro.set", json!({ "index": 8, "value": 0.5 })).is_err(), "eight macros");
    assert!(s.run("macro.set", json!({ "index": 0 })).is_err(), "a value is required");
    assert!(s.run("macro.assign", json!({ "index": 0, "node": "n_nope", "param": "zoom" })).is_err());
    assert!(s.run("macro.assign", json!({ "index": 9, "node": kaleido, "param": "zoom" })).is_err());
    assert!(s.run("macro.target", json!({ "index": 1, "node": kaleido, "param": "zoom", "max": 2 })).is_err(), "macro 1 doesn't drive it");
    assert!(s.run("macro.unassign", json!({ "index": 1, "node": kaleido, "param": "zoom" })).is_err());
    assert_eq!(s.project, before);
    ok(&mut s, "macro.unassign", json!({ "index": 0, "node": kaleido, "param": "spin" }));
    assert_eq!(macros(&s)[0].targets.len(), 1);
    // deleting the node takes its targets; undo brings both back
    let before = s.project.clone();
    ok(&mut s, "node.remove", json!({ "node": kaleido }));
    assert!(macros(&s)[0].targets.is_empty());
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project, before);
    // undo walks back to the start
    while s.undo_label().is_some() {
        ok(&mut s, "edit.undo", json!({}));
    }
    assert_eq!(macros(&s), <[Macro; MACROS]>::default());
}

#[test]
fn variations_store_recall_morph_and_go() {
    let mut s = session();
    let kaleido = add(&mut s, "velo.kaleido", 0.0);
    let values = |s: &Session| s.active().unwrap().macros.each_ref().map(|m| m.value);
    ok(&mut s, "macro.set", json!({ "index": 0, "value": 0.1 }));
    ok(&mut s, "variation.store", json!({ "name": "Calm" }));
    ok(&mut s, "macro.set", json!({ "index": 0, "value": 0.9 }));
    ok(&mut s, "macro.set", json!({ "index": 3, "value": 0.4 }));
    ok(&mut s, "variation.store", json!({}));
    let scene = s.active().unwrap();
    assert_eq!(scene.variations.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["Calm", ""]);
    assert_eq!(scene.variations[1].macros, [0.9, 0.0, 0.0, 0.4, 0.0, 0.0, 0.0, 0.0]);
    // recall: at once, nothing for the engine to morph
    ok(&mut s, "variation.recall", json!({ "index": 0 }));
    assert_eq!(values(&s), [0.1, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    assert_eq!(s.morph, None);
    assert_eq!(s.undo_label(), Some("Recall Variation"));
    // with a morph: the document jumps, the session tells the engine to glide over 4 beats
    ok(&mut s, "variation.recall", json!({ "index": 1, "morph_beats": 4 }));
    assert_eq!(values(&s)[0], 0.9);
    assert_eq!(s.morph, Some((s.active_scene.clone().unwrap(), 4.0)));
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(values(&s)[0], 0.1, "a recall undoes like any edit");
    assert!(s.run("variation.recall", json!({ "index": 5 })).is_err());
    assert!(s.run("variation.recall", json!({})).is_err(), "index is required");
    // at most eight (A to H)
    for _ in 2..VARIATIONS {
        ok(&mut s, "variation.store", json!({}));
    }
    assert!(s.run("variation.store", json!({})).is_err());
    ok(&mut s, "variation.remove", json!({ "index": 0 }));
    assert_eq!(s.active().unwrap().variations.len(), VARIATIONS - 1);
    assert_eq!(s.active().unwrap().variations[0].macros[0], 0.9, "B became A");
    assert!(s.run("variation.remove", json!({ "index": 7 })).is_err());
    // randomize moves only the macros that drive something, the same way for a seed
    assert!(s.run("macro.randomize", json!({})).is_err(), "nothing to move yet");
    ok(&mut s, "macro.assign", json!({ "index": 5, "node": kaleido, "param": "zoom", "min": 1, "max": 3 }));
    let before = values(&s);
    ok(&mut s, "macro.randomize", json!({ "seed": 7 }));
    let after = values(&s);
    assert!((0..MACROS).filter(|&i| i != 5).all(|i| after[i] == before[i]));
    assert!((0.0..=1.0).contains(&after[5]) && (after[5] * 100.0).fract().abs() < 1e-3, "{}", after[5]);
    ok(&mut s, "edit.undo", json!({}));
    ok(&mut s, "macro.randomize", json!({ "seed": 7 }));
    assert_eq!(values(&s), after, "a seed repeats");
}

#[test]
fn bindings_replace_their_control_and_target_and_go() {
    let mut s = session();
    let cc = |n: u8| json!({ "Midi": { "port": "Launch Control XL", "channel": 0, "msg": { "Cc": n } } });
    let pickup = json!({ "Absolute": { "takeover": "Pickup" } });
    ok(&mut s, "binding.add", json!({ "control": cc(21), "target": { "Macro": 0 }, "behavior": pickup }));
    ok(&mut s, "binding.add", json!({ "control": { "Midi": { "port": null, "channel": 9, "msg": { "Note": 36 } } }, "target": { "LaunchScene": 0 }, "behavior": "Trigger" }));
    ok(&mut s, "binding.add", json!({ "control": { "Midi": { "port": null, "channel": 9, "msg": "ProgramChange" } }, "target": "LaunchSelected", "behavior": "Trigger" }));
    assert_eq!(s.project.bindings.len(), 3);
    assert_eq!(s.undo_label(), Some("Bind Control"));
    let b = s.project.binding(&Target::Macro(0)).unwrap();
    assert_eq!(b.control, Control::Midi { port: Some("Launch Control XL".into()), channel: 0, msg: MidiMsg::Cc(21) });
    assert_eq!(b.behavior, Behavior::Absolute { takeover: Takeover::Pickup });
    // the same knob on another macro moves over; the same macro on another knob too
    ok(&mut s, "binding.add", json!({ "control": cc(21), "target": { "Macro": 1 }, "behavior": pickup }));
    assert!(s.project.binding(&Target::Macro(0)).is_none() && s.project.bindings.len() == 3);
    ok(&mut s, "binding.add", json!({ "control": cc(22), "target": { "Macro": 1 }, "behavior": pickup }));
    assert_eq!(s.project.bindings.len(), 3);
    // bad input changes nothing
    let before = s.project.clone();
    assert!(s.run("binding.add", json!({ "control": { "Midi": { "port": null, "channel": 16, "msg": { "Cc": 1 } } }, "target": "Blackout", "behavior": "Toggle" })).is_err());
    assert!(s.run("binding.add", json!({ "control": cc(200), "target": "Blackout", "behavior": "Toggle" })).is_err());
    assert!(s.run("binding.add", json!({ "control": cc(1), "target": { "Macro": 8 }, "behavior": "Trigger" })).is_err());
    assert!(s.run("binding.add", json!({ "control": cc(1), "target": "Sometimes", "behavior": "Trigger" })).is_err());
    assert!(s.run("binding.remove", json!({ "index": 9 })).is_err());
    assert!(s.run("binding.remove", json!({ "target": "TapTempo" })).is_err());
    assert_eq!(s.project, before);
    // saved and loaded
    let text = ron::ser::to_string_pretty(&s.project, ron::ser::PrettyConfig::default()).unwrap();
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
    ok(&mut s, "binding.remove", json!({ "target": "LaunchSelected" }));
    ok(&mut s, "binding.remove", json!({ "index": 0 }));
    assert_eq!(s.project.bindings.len(), 1);
    ok(&mut s, "edit.undo", json!({}));
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project, before);
    // a parameter's binding goes with its node
    let noise = add(&mut s, "velo.noise", 0.0);
    ok(&mut s, "binding.add", json!({ "control": cc(30), "target": { "Param": { "node": noise, "param": "scale" } }, "behavior": { "Absolute": { "takeover": "Jump" } } }));
    ok(&mut s, "node.remove", json!({ "node": noise }));
    assert!(s.project.bindings.iter().all(|b| !matches!(b.target, Target::Param { .. })));
}

#[test]
fn a_key_is_a_control_that_presses() {
    let mut s = session();
    let key = |name: &str, target: Value, behavior: Value| json!({ "control": { "Key": name }, "target": target, "behavior": behavior });
    ok(&mut s, "binding.add", key("4", json!({ "Macro": 3 }), json!("Toggle")));
    ok(&mut s, "binding.add", key("F5", json!({ "LaunchScene": 0 }), json!("Trigger")));
    assert_eq!(s.project.binding(&Target::Macro(3)).map(|b| &b.control), Some(&Control::Key("4".into())));
    // one binding a key and one a target, as for MIDI: the key moves over, a MIDI knob takes the macro
    ok(&mut s, "binding.add", key("4", json!({ "Macro": 2 }), json!("Toggle")));
    assert!(s.project.binding(&Target::Macro(3)).is_none() && s.project.bindings.len() == 2);
    ok(&mut s, "binding.add", json!({ "control": { "Midi": { "port": null, "channel": 0, "msg": { "Cc": 21 } } }, "target": { "Macro": 2 }, "behavior": { "Absolute": { "takeover": "Pickup" } } }));
    assert!(s.project.bindings.iter().all(|b| b.control != Control::Key("4".into())) && s.project.bindings.len() == 2);
    // a key has no travel, and only letters, digits and function keys bind
    let before = s.project.clone();
    assert!(s.run("binding.add", key("4", json!({ "Macro": 0 }), json!({ "Absolute": { "takeover": "Jump" } }))).is_err());
    assert!(s.run("binding.add", key("4", json!({ "Macro": 0 }), json!({ "Relative": { "mode": "TwosComplement", "step": 0.1 } }))).is_err());
    for name in ["Escape", "Space", "a", "44", "F0", "F13", "F1 ", ""] {
        assert!(s.run("binding.add", key(name, json!("Blackout"), json!("Toggle"))).is_err(), "{name:?}");
    }
    assert_eq!(s.project, before);
    for name in ["A", "Z", "0", "9", "F1", "F9", "F10", "F12"] {
        assert!(Control::key_name(name), "{name}");
    }
    // undone, removed by its target, saved and loaded
    ok(&mut s, "binding.remove", json!({ "target": { "LaunchScene": 0 } }));
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project, before);
    let text = ron::ser::to_string(&s.project).unwrap();
    assert!(text.contains(r#"control:Key("F5")"#), "{text}");
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
}

#[test]
fn momentary_holds_what_has_two_ends_and_an_osc_address_is_a_control() {
    let mut s = session();
    let note = json!({ "Midi": { "port": null, "channel": 0, "msg": { "Note": 36 } } });
    let bind = |control: &Value, target: Value, behavior: Value| json!({ "control": control, "target": target, "behavior": behavior });
    ok(&mut s, "binding.add", bind(&note, json!("Blackout"), json!("Momentary")));
    ok(&mut s, "binding.add", bind(&json!({ "Osc": "/1/push1" }), json!({ "Macro": 0 }), json!("Momentary")));
    ok(&mut s, "binding.add", bind(&json!({ "Osc": "/1/fader1" }), json!({ "Macro": 1 }), json!({ "Absolute": { "takeover": "Pickup" } })));
    assert_eq!(s.project.binding(&Target::Macro(0)).map(|b| (&b.control, b.behavior)), Some((&Control::Osc("/1/push1".into()), Behavior::Momentary)));
    // nothing to hold: a launch, a program change, a key; Velo's own addresses act already
    let before = s.project.clone();
    assert!(s.run("binding.add", bind(&note, json!({ "LaunchScene": 0 }), json!("Momentary"))).is_err());
    assert!(s.run("binding.add", bind(&json!({ "Midi": { "port": null, "channel": 0, "msg": "ProgramChange" } }), json!("Freeze"), json!("Momentary"))).is_err());
    assert!(s.run("binding.add", bind(&json!({ "Key": "4" }), json!("Freeze"), json!("Momentary"))).is_err());
    for address in ["/velo/blackout", "fader", "/1/a b", ""] {
        assert!(s.run("binding.add", bind(&json!({ "Osc": address }), json!("Freeze"), json!("Toggle"))).is_err(), "{address:?}");
    }
    assert!(s.run("binding.add", bind(&json!({ "Osc": "/enc" }), json!({ "Macro": 2 }), json!({ "Relative": { "mode": "TwosComplement", "step": 0.1 } }))).is_err());
    assert_eq!(s.project, before);
    // saved and loaded, in a format an older Velo refuses by its number
    let text = ron::ser::to_string(&s.project).unwrap();
    assert!(text.starts_with(&format!("(format:{FORMAT},")) && text.contains(r#"control:Osc("/1/fader1")"#) && text.contains("behavior:Momentary"), "{text}");
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
}

#[test]
fn a_layers_opacity_is_a_control_until_its_scene_goes() {
    let mut s = session();
    ok(&mut s, "scene.add", json!({}));
    let id = s.project.scenes.last().unwrap().id.clone();
    let knob = |scene: &str| json!({ "control": { "Midi": { "port": null, "channel": 0, "msg": { "Cc": 21 } } }, "target": { "Layer": scene }, "behavior": { "Absolute": { "takeover": "Pickup" } } });
    assert!(s.run("binding.add", knob("s_gone")).is_err());
    ok(&mut s, "binding.add", knob(&id));
    let text = ron::ser::to_string(&s.project).unwrap();
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
    ok(&mut s, "scene.remove", json!({ "scene": id }));
    assert!(s.project.bindings.is_empty());
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project.bindings.len(), 1, "back with its scene");
}

#[test]
fn a_format_4_project_opens_with_its_bindings_as_they_were() {
    // format 4: before keys were controls. Nothing to change, only the number
    let old = r#"(format: 4, scenes: [(id: "s_1", name: "Drop", nodes: [], edges: [])], bindings: [
        (control: Midi(port: None, channel: 0, msg: Cc(21)), target: Macro(0), behavior: Absolute(takeover: Pickup)),
        (control: Midi(port: Some("Pads"), channel: 9, msg: Note(36)), target: LaunchScene(0), behavior: Trigger),
    ])"#;
    let mut project: Project = ron::from_str(old).unwrap();
    let bindings = project.bindings.clone();
    project.migrate();
    assert_eq!((project.format, &project.bindings), (FORMAT, &bindings));
    assert_eq!(bindings[0].control, Control::Midi { port: None, channel: 0, msg: MidiMsg::Cc(21) });
    // what format 5 adds: a key, which a format-4 Velo has no name for (it refuses the file by its number)
    project.bindings.push(Binding { control: Control::Key("4".into()), target: Target::Macro(3), behavior: Behavior::Toggle });
    let text = ron::ser::to_string(&project).unwrap();
    assert!(text.starts_with(&format!("(format:{FORMAT},")) && text.contains(r#"(control:Key("4"),target:Macro(3),behavior:Toggle)"#), "{text}");
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), project);
}

#[test]
fn macros_variations_and_bindings_round_trip_and_old_files_load() {
    let mut s = session();
    let kaleido = add(&mut s, "velo.kaleido", 0.0);
    ok(&mut s, "macro.assign", json!({ "index": 1, "node": kaleido, "param": "offset.x", "min": -0.5, "max": 0.5 }));
    ok(&mut s, "macro.set", json!({ "index": 1, "value": 0.25 }));
    ok(&mut s, "macro.rename", json!({ "index": 1, "name": "Drift" }));
    ok(&mut s, "variation.store", json!({ "name": "Build" }));
    ok(&mut s, "binding.add", json!({ "control": { "Midi": { "port": null, "channel": 0, "msg": { "Cc": 21 } } }, "target": { "Macro": 1 }, "behavior": { "Absolute": { "takeover": "Pickup" } } }));
    let text = ron::ser::to_string_pretty(&s.project, ron::ser::PrettyConfig::default()).unwrap();
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
    assert_eq!(s.project.format, FORMAT, "the format stays: everything new has a default");
    // files from before macros: eight blank ones, no variations, no bindings
    let old: Project = ron::from_str(r#"(format: 1, scenes: [(id: "s_1", name: "Drop", nodes: [], edges: [])])"#).unwrap();
    assert_eq!(old.scenes[0].macros, <[Macro; MACROS]>::default());
    assert!(old.scenes[0].variations.is_empty() && old.bindings.is_empty());
    // and an untouched scene writes none of it
    let plain = ron::ser::to_string(&old).unwrap();
    assert!(!plain.contains("macros") && !plain.contains("variations") && !plain.contains("bindings"), "{plain}");
}

#[test]
fn shader_code_is_kept_edited_undone_and_saved() {
    let mut s = session();
    let code = "/*{ \"name\": \"Red\" }*/\nfn main_image(uv: vec2f, px: vec2f) -> vec4f { return vec4f(1.0, 0.0, 0.0, 1.0); }";
    ok(&mut s, "node.add", json!({ "kind": SHADER, "code": code }));
    let id = s.active().unwrap().nodes[0].id.clone();
    // typing merges into one step
    s.run_merge("node.set_code", json!({ "node": id, "code": "a" }), "code").unwrap();
    s.run_merge("node.set_code", json!({ "node": id, "code": "ab" }), "code").unwrap();
    assert_eq!(s.active().unwrap().nodes[0].code.as_deref(), Some("ab"));
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.active().unwrap().nodes[0].code.as_deref(), Some(code));
    // only a Shader node has code
    let noise = add(&mut s, "velo.noise", 0.0);
    assert!(s.run("node.set_code", json!({ "node": noise, "code": "x" })).is_err());
    let text = ron::ser::to_string(&s.project).unwrap();
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
    assert_eq!(text.matches("code:").count(), 1, "nodes without code write none: {text}");
}

#[test]
fn shader_nodes_get_a_file_of_their_own() {
    let mut s = session();
    ok(&mut s, "node.add", json!({ "kind": SHADER, "name": "Tunnel / Warp!" }));
    ok(&mut s, "node.add", json!({ "kind": SHADER, "name": "Tunnel / Warp!" }));
    ok(&mut s, "scene.add", json!({}));
    ok(&mut s, "node.add", json!({ "kind": SHADER, "name": "Tunnel / Warp!" }));
    ok(&mut s, "node.add", json!({ "kind": SHADER, "name": "!!" }));
    ok(&mut s, "node.add", json!({ "kind": "velo.noise" }));
    let files: Vec<Option<&str>> = s.project.scenes.iter().flat_map(|c| &c.nodes).map(|n| n.file.as_deref()).collect();
    // the second is "Tunnel / Warp! 2" in the same scene; the third, in another scene, takes the next free file
    assert_eq!(files, [Some("tunnel-warp.wgsl"), Some("tunnel-warp-2.wgsl"), Some("tunnel-warp-3.wgsl"), Some("shader.wgsl"), None]);
}

/// A project as v0.1 writes it (format 1: the demo's four scenes, mappings, macros, a variation,
/// launch settings, a binding, a Shader node's code inline). It must open, unchanged, forever:
/// a new format adds a migration and keeps this test passing. Never regenerate the file.
#[test]
fn a_format_1_project_still_opens() {
    let project: Project = ron::from_str(include_str!("../tests/fixtures/format-1.velo")).expect("format 1 opens");
    assert_eq!(project.format, 1);
    assert_eq!((project.canvas.width, project.canvas.height), (1280, 720));
    let names: Vec<&str> = project.scenes.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Tunnel", "Kaleido Bloom", "Pulse Rings", "Liquid"]);
    let tunnel = &project.scenes[0].nodes[0];
    assert_eq!((tunnel.kind.as_str(), tunnel.file.as_deref()), (SHADER, Some("tunnel.wgsl")));
    assert!(tunnel.code.as_deref().is_some_and(|c| c.contains("fn main_image")));
    let bloom = &project.scenes[1];
    assert_eq!(bloom.launch.quantize, Quantize::Bars4);
    assert_eq!(bloom.variations.len(), 1);
    assert_eq!(bloom.macros[0].name, "Zoom");
    assert_eq!(bloom.nodes.iter().map(|n| n.mappings.len()).sum::<usize>(), 2);
    assert_eq!(project.bindings.len(), 1);
    // 1 → 2: mappings of shared sources come from an Audio In or a Beat, one per scene
    let mut project = project;
    project.migrate();
    assert_eq!(project.format, FORMAT);
    for scene in &project.scenes {
        let maps: Vec<&Mapping> = scene.nodes.iter().flat_map(|n| &n.mappings).collect();
        let audio: Vec<&Node> = scene.nodes.iter().filter(|n| n.kind == AUDIO).collect();
        assert_eq!(audio.len(), usize::from(!maps.is_empty()), "{}", scene.name);
        assert!(maps.iter().all(|m| m.source.starts_with(&format!("{}/", audio[0].id))), "{}: {maps:?}", scene.name);
    }
    let bloom = &project.scenes[1];
    let kaleido = bloom.nodes.iter().find(|n| n.mappings.len() == 1 && n.mappings[0].param == "zoom");
    assert!(kaleido.is_some_and(|n| n.mappings[0].source.ends_with("/4")), "Bloom's zoom on the kick");
}

#[test]
fn an_lfo_is_a_source_for_its_scene() {
    let mut s = session();
    let lfo = add(&mut s, LFO, 0.0);
    let kaleido = add(&mut s, "velo.kaleido", 200.0);
    ok(&mut s, "mapping.add", json!({ "node": kaleido, "param": "zoom", "source": lfo }));
    assert_eq!(s.active().unwrap().node(&kaleido).unwrap().mappings[0].source, lfo);
    // not a node of this scene, not an LFO: refused
    assert!(s.run("mapping.add", json!({ "node": kaleido, "param": "spin", "source": kaleido })).is_err());
    assert!(s.run("mapping.add", json!({ "node": kaleido, "param": "spin", "source": "n_nope" })).is_err());
}

#[test]
fn an_ai_image_keeps_its_prompt_and_its_newest_pictures() {
    let mut s = session();
    let ai = add(&mut s, AI_IMAGE, 0.0);
    let list = add(&mut s, MEDIA_LIST, 200.0);
    let blur = add(&mut s, "velo.blur", 400.0);
    let node = |s: &Session, id: &str| s.active().unwrap().node(id).unwrap().clone();
    ok(&mut s, "node.set_text", json!({ "node": ai, "text": "neon jellyfish in smoke" }));
    assert_eq!(node(&s, &ai).text.as_deref(), Some("neon jellyfish in smoke"));
    // pictures as they come, the newest last; one already there isn't added again
    for k in 0..3 {
        ok(&mut s, "node.add_media", json!({ "node": ai, "media": format!("/gen/{k}.png") }));
    }
    ok(&mut s, "node.add_media", json!({ "node": ai, "media": "/gen/1.png" }));
    assert_eq!(media_list(&node(&s, &ai)), ["/gen/0.png", "/gen/1.png", "/gen/2.png"]);
    // a pool of two: the oldest goes
    ok(&mut s, "node.set_param", json!({ "node": ai, "param": "pool", "value": 2.0 }));
    ok(&mut s, "node.add_media", json!({ "node": ai, "media": "/gen/3.png" }));
    assert_eq!(media_list(&node(&s, &ai)), ["/gen/2.png", "/gen/3.png"]);
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(media_list(&node(&s, &ai)), ["/gen/0.png", "/gen/1.png", "/gen/2.png"], "one undo step a picture");
    // a source onto Hit: the list moves on hits from then on
    assert!(!node(&s, &ai).params.contains_key("clock"));
    ok(&mut s, "mapping.add", json!({ "node": ai, "param": "hit", "source": "kick" }));
    assert_eq!(node(&s, &ai).params["clock"], [LIST_CLOCK_HITS, 0.0, 0.0, 0.0], "Clock on Hits");
    ok(&mut s, "edit.undo", json!({}));
    assert!(!node(&s, &ai).params.contains_key("clock") && node(&s, &ai).mappings.is_empty(), "one undo step");
    ok(&mut s, "mapping.add", json!({ "node": blur, "param": "hit", "source": "kick" }));
    assert!(!node(&s, &blur).params.contains_key("clock"), "only lists have a Clock");
    // a Media List takes them too, but never drops one
    ok(&mut s, "node.add_media", json!({ "node": list, "media": "/clips/a.mov" }));
    assert_eq!(media_list(&node(&s, &list)), ["/clips/a.mov"]);
    assert!(s.run("node.add_media", json!({ "node": blur, "media": "/a.png" })).is_err(), "only nodes that play a list");
    assert!(s.run("node.add_media", json!({ "node": ai, "media": "  " })).is_err(), "no file");
    assert!(plays_list(AI_IMAGE) && plays_list(MEDIA_LIST) && !plays_list(IMAGE));
    // saved and back
    let text = ron::to_string(&s.project).unwrap();
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
}

#[test]
fn nodes_take_params_and_words_as_agents_write_them() {
    let mut s = session();
    // a number, a bool, a list: as node.set_param takes them; a prompt by either name
    ok(&mut s, "node.add", json!({ "kind": AI_IMAGE, "label": "Jellyfish", "params": { "pool": 3, "load": true, "fade": [0.25] }, "prompt": "neon jellyfish" }));
    let n = s.active().unwrap().nodes.last().unwrap().clone();
    assert_eq!((n.name.as_str(), n.text.as_deref()), ("Jellyfish", Some("neon jellyfish")));
    assert_eq!((n.params["pool"], n.params["load"], n.params["fade"]), ([3.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 0.0], [0.25, 0.0, 0.0, 0.0]));
    ok(&mut s, "node.add", json!({ "kind": AI_IMAGE, "text": "a moth" }));
    assert_eq!(s.active().unwrap().nodes.last().unwrap().text.as_deref(), Some("a moth"), "an AI Image keeps the words it's given");
    ok(&mut s, "node.add", json!({ "kind": "velo.blur", "text": "nothing to show them" }));
    assert_eq!(s.active().unwrap().nodes.last().unwrap().text, None, "a node with no words drops them");
    // words among the numbers: refused, saying where they go, and nothing added
    let before = s.active().unwrap().nodes.len();
    let e = s.run("node.add", json!({ "kind": AI_IMAGE, "params": { "prompt": "neon jellyfish" } })).unwrap_err();
    assert!(e.contains("prompt") && e.contains("go in text"), "{e}");
    assert_eq!(s.active().unwrap().nodes.len(), before);
    let e = s.run("node.add", json!({ "kind": AI_IMAGE, "params": { "fade": [1, 2, 3, 4, 5] } })).unwrap_err();
    assert!(e.contains("one to four"), "{e}");
    // and a scene by its label
    ok(&mut s, "scene.add", json!({ "label": "Neon" }));
    assert_eq!(s.active().unwrap().name, "Neon");
    // nodes given no place line up instead of piling on one spot
    ok(&mut s, "node.add", json!({ "kind": "velo.noise" }));
    ok(&mut s, "node.add", json!({ "kind": "velo.blur" }));
    ok(&mut s, "node.add", json!({ "kind": "velo.output", "pos": [100.0, 50.0] }));
    let at: Vec<[f32; 2]> = s.active().unwrap().nodes.iter().map(|n| n.pos).collect();
    assert_eq!(at, [[0.0, 0.0], [240.0, 0.0], [100.0, 50.0]]);
}

#[test]
fn an_image_node_takes_a_file_or_a_folder() {
    let mut s = session();
    let image = add(&mut s, IMAGE, 0.0);
    let blur = add(&mut s, "velo.blur", 200.0);
    let media = |s: &Session| s.active().unwrap().node(&image).unwrap().media.clone();
    ok(&mut s, "node.set_media", json!({ "node": image, "media": " /loops/tunnel.gif " }));
    assert_eq!(media(&s).as_deref(), Some("/loops/tunnel.gif"));
    ok(&mut s, "node.set_media", json!({ "node": image, "media": "" }));
    assert_eq!(media(&s), None, "empty clears it");
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(media(&s).as_deref(), Some("/loops/tunnel.gif"));
    assert!(s.run("node.set_media", json!({ "node": blur, "media": "/a.png" })).is_err(), "only Image nodes");
    // a Text node takes a font file
    let caption = add(&mut s, TEXT, 400.0);
    ok(&mut s, "node.set_media", json!({ "node": caption, "media": "/fonts/Display.otf" }));
    assert_eq!(s.active().unwrap().node(&caption).unwrap().media.as_deref(), Some("/fonts/Display.otf"));
    // saved and back
    let text = ron::to_string(&s.project).unwrap();
    assert!(text.contains("tunnel.gif"));
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
}

#[test]
fn nodes_toggle_undo_and_save_only_when_off() {
    let mut s = session();
    let noise = add(&mut s, "velo.noise", 0.0);
    let blur = add(&mut s, "velo.blur", 200.0);
    let output = add(&mut s, "velo.output", 400.0);
    let states = |s: &Session| s.active().unwrap().nodes.iter().map(|n| n.off).collect::<Vec<_>>();
    let text = ron::to_string(&s.project).unwrap();
    assert!(!text.contains("off:"));
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project, "old files load with nodes on");
    for props in [json!({}), json!({ "nodes": [] }), json!({ "nodes": ["n_missing"] })] {
        assert!(s.run("node.toggle", props).is_err());
    }
    ok(&mut s, "node.toggle", json!({ "nodes": [noise], "on": false }));
    assert_eq!(states(&s), [true, false, false]);
    ok(&mut s, "node.toggle", json!({ "nodes": [noise, blur, output] }));
    assert_eq!(states(&s), [false, true, false], "each flips, except outputs");
    assert_eq!(s.undo_label(), Some("Turn Node On or Off"));
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(states(&s), [true, false, false]);
    let text = ron::to_string(&s.project).unwrap();
    assert_eq!(text.matches("off:true").count(), 1);
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
    ok(&mut s, "node.toggle", json!({ "nodes": [noise, blur, output], "on": false }));
    assert_eq!(states(&s), [true, true, false]);
    ok(&mut s, "node.toggle", json!({ "nodes": [noise, blur], "on": true }));
    assert!(!ron::to_string(&s.project).unwrap().contains("off:"));
}

#[test]
fn nodes_and_scenes_take_an_emoji() {
    let mut s = session();
    let noise = add(&mut s, "velo.noise", 0.0);
    ok(&mut s, "node.set_icon", json!({ "node": noise, "icon": " ❄️ " }));
    assert_eq!(s.active().unwrap().node(&noise).unwrap().icon, "❄", "one character, the variation selector dropped");
    ok(&mut s, "scene.set_icon", json!({ "icon": "🔥" }));
    assert_eq!(s.active().unwrap().icon, "🔥");
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.active().unwrap().icon, "");
    ok(&mut s, "node.set_icon", json!({ "node": noise, "icon": "" }));
    assert_eq!(s.active().unwrap().node(&noise).unwrap().icon, "");
    assert!(!ron::ser::to_string(&s.project).unwrap().contains("icon"), "none is written when there's none");
}

#[test]
fn a_node_turns_into_another_kind_in_place() {
    let mut s = session();
    let noise = add(&mut s, "velo.noise", 0.0);
    let blur = add(&mut s, "velo.blur", 200.0);
    let out = add(&mut s, "velo.output", 400.0);
    ok(&mut s, "edge.connect", json!({ "from": [noise, 0], "to": [blur, 0] }));
    ok(&mut s, "edge.connect", json!({ "from": [blur, 0], "to": [out, 0] }));
    ok(&mut s, "node.replace", json!({ "node": blur, "kind": "velo.kaleido", "params": { "zoom": [2.0, 0.0, 0.0, 0.0] } }));
    let scene = s.active().unwrap();
    let k = scene.node(&blur).unwrap();
    assert_eq!((k.kind.as_str(), k.name.as_str(), k.params["zoom"][0]), ("velo.kaleido", "Kaleido", 2.0), "the name said the old kind: it says the new one");
    assert_eq!(scene.edges.len(), 2, "both wires still fit");
    // a picture node into a signal node: its picture wires go, and so does what it fed
    ok(&mut s, "node.replace", json!({ "node": blur, "kind": LFO }));
    assert!(s.active().unwrap().edges.is_empty());
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.active().unwrap().edges.len(), 2, "one undo step");
    assert!(s.run("node.replace", json!({ "node": blur, "kind": "velo.nope" })).is_err());
}

#[test]
fn a_built_in_edited_as_a_shader_keeps_its_id_name_values_and_mappings() {
    let mut s = session();
    let noise = add(&mut s, "velo.noise", 0.0);
    let kaleido = add(&mut s, "velo.kaleido", 200.0);
    ok(&mut s, "edge.connect", json!({ "from": [noise, 0], "to": [kaleido, 0] }));
    ok(&mut s, "node.set_param", json!({ "node": kaleido, "param": "zoom", "value": 2.0 }));
    ok(&mut s, "mapping.add", json!({ "node": kaleido, "param": "zoom", "source": "kick" }));
    let before = s.active().unwrap().node(&kaleido).unwrap().clone();
    // what the canvas's Edit as shader sends: the built-in's own code and everything it had
    ok(&mut s, "node.replace", json!({ "node": kaleido, "kind": SHADER_FX, "params": before.params, "mappings": before.mappings, "code": "// kaleido.wgsl", "keep_name": true }));
    let scene = s.active().unwrap();
    let n = scene.node(&kaleido).unwrap();
    assert_eq!((n.kind.as_str(), n.name.as_str(), n.code.as_deref()), (SHADER_FX, "Kaleido", Some("// kaleido.wgsl")), "its name stays");
    assert_eq!((&n.params, &n.mappings), (&before.params, &before.mappings));
    assert_eq!(scene.edges.len(), 1, "its input still fits");
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.active().unwrap().node(&kaleido), Some(&before), "undo brings the built-in back");
}

#[test]
fn a_grid_that_went_out_feeds_the_output_once_it_opens() {
    // format 2: a Grid was an output. One wired and going out, alone in its scene; one beside an
    // Output that went out instead; one wired after an Output, so it went out
    let old = r#"(format: 2, scenes: [
        (id: "s_1", name: "Wall", nodes: [(id: "n_a", kind: "velo.noise", name: "Noise", pos: (0.0, 0.0)), (id: "n_g", kind: "velo.grid", name: "Grid", pos: (300.0, 0.0))], edges: [(from: ("n_a", 0), to: ("n_g", 0))]),
        (id: "s_2", name: "Plain", nodes: [(id: "n_a", kind: "velo.noise", name: "Noise", pos: (0.0, 0.0)), (id: "n_o", kind: "velo.output", name: "Output", pos: (300.0, 0.0)), (id: "n_g", kind: "velo.grid", name: "Grid", pos: (300.0, 200.0))], edges: [(from: ("n_a", 0), to: ("n_o", 0))]),
        (id: "s_3", name: "Both", nodes: [(id: "n_a", kind: "velo.noise", name: "Noise", pos: (0.0, 0.0)), (id: "n_o", kind: "velo.output", name: "Output", pos: (300.0, 0.0)), (id: "n_g", kind: "velo.grid", name: "Grid", pos: (300.0, 200.0))], edges: [(from: ("n_a", 0), to: ("n_o", 0)), (from: ("n_a", 0), to: ("n_g", 1))]),
    ])"#;
    let mut project: Project = ron::from_str(old).unwrap();
    project.migrate();
    assert_eq!(project.format, FORMAT);
    let into_output = |s: &Scene| {
        let out = s.nodes.iter().find(|n| n.kind == OUTPUT).map(|n| n.id.clone()).expect("an Output");
        s.wire_into(&out, 0).map(|e| e.from.0.clone())
    };
    let [wall, plain, both] = [&project.scenes[0], &project.scenes[1], &project.scenes[2]];
    assert_eq!((wall.nodes.len(), into_output(wall).as_deref()), (3, Some("n_g")), "an Output added, fed by the grid");
    assert_eq!(wall.nodes[2].pos, [560.0, 0.0]);
    assert_eq!((plain.nodes.len(), into_output(plain).as_deref()), (3, Some("n_a")), "the Output went out: as it was");
    assert_eq!((both.nodes.len(), into_output(both).as_deref()), (3, Some("n_g")), "the grid went out: it feeds the Output");
    // once is enough: a file of this format opens as it is
    let again = project.clone();
    project.migrate();
    assert_eq!(project, again);
}

#[test]
fn a_shader_that_read_an_input_opens_as_a_shader_fx() {
    // format 3: one Shader wired in, one whose header asks for a texture, one picture
    let old = r#"(format: 3, scenes: [(id: "s_1", name: "Fx", nodes: [
        (id: "n_a", kind: "velo.noise", name: "Noise", pos: (0.0, 0.0)),
        (id: "n_w", kind: "velo.shader", name: "Wired", pos: (300.0, 0.0), code: Some("/*{ \"name\": \"W\" }*/")),
        (id: "n_t", kind: "velo.shader", name: "Texture", pos: (300.0, 200.0), code: Some("/*{ \"inputs\": [{ \"id\": \"src\", \"type\": \"texture\" }] }*/")),
        (id: "n_p", kind: "velo.shader", name: "Picture", pos: (300.0, 400.0), code: Some("/*{ \"name\": \"P\" }*/ fn main_image() {} // \"texture\"")),
    ], edges: [(from: ("n_a", 0), to: ("n_w", 0))])])"#;
    let mut project: Project = ron::from_str(old).unwrap();
    project.migrate();
    let kinds: Vec<&str> = project.scenes[0].nodes.iter().map(|n| n.kind.as_str()).collect();
    assert_eq!(kinds, ["velo.noise", SHADER_FX, SHADER_FX, SHADER], "only the header counts, not the code below it");
    assert_eq!(project.scenes[0].edges.len(), 1, "its wire stays");
}

#[test]
fn a_duplicated_scene_is_its_own_copy_right_after_it() {
    let mut s = session();
    let noise = add(&mut s, "velo.noise", 0.0);
    let kaleido = add(&mut s, "velo.kaleido", 200.0);
    let output = add(&mut s, "velo.output", 400.0);
    let lfo = add(&mut s, LFO, 0.0);
    let shader = add(&mut s, SHADER, 600.0);
    connect(&mut s, &noise, &kaleido, 0).unwrap();
    connect(&mut s, &kaleido, &output, 0).unwrap();
    ok(&mut s, "mapping.add", json!({ "node": kaleido, "param": "zoom", "source": format!("{lfo}/0") }));
    ok(&mut s, "macro.assign", json!({ "index": 0, "node": kaleido, "param": "spin", "min": 0.0, "max": 1.0 }));
    let original = s.active().unwrap().clone();
    ok(&mut s, "scene.duplicate", json!({}));
    let p = &s.project;
    assert_eq!(p.scenes.len(), 2);
    let copy = &p.scenes[1];
    assert_eq!((s.active_scene.as_deref(), copy.name.clone()), (Some(copy.id.as_str()), format!("{} 2", original.name)), "right after it, selected, named apart");
    assert_ne!(copy.id, original.id);
    assert_eq!(copy.nodes.len(), original.nodes.len());
    assert!(copy.nodes.iter().all(|n| original.node(&n.id).is_none()), "every node is new");
    // the copy's wires, mapping and macro are among its own nodes, as they were in the original
    let id_of = |name: &str| copy.nodes.iter().find(|n| n.name == name).map(|n| n.id.clone()).unwrap();
    let (k, l) = (id_of("Kaleido"), id_of("LFO"));
    assert_eq!(copy.wire_into(&k, 0).map(|e| e.from.0.clone()), Some(id_of("Noise")));
    assert_eq!(copy.node(&k).unwrap().mappings[0].source, format!("{l}/0"));
    assert_eq!(copy.macros[0].targets[0].node, k);
    // a Shader node's code gets a file of its own; the original is untouched
    let file = |scene: &Scene, id: &str| scene.node(id).and_then(|n| n.file.clone());
    assert_ne!(file(copy, &id_of(&original.node(&shader).unwrap().name)), file(&original, &shader));
    assert_eq!(*p.scenes[0], original);
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project.scenes.len(), 1);
}

#[test]
fn an_imported_scene_joins_with_ids_and_files_of_its_own() {
    let mut s = session();
    let noise = add(&mut s, "velo.noise", 0.0);
    let output = add(&mut s, "velo.output", 200.0);
    connect(&mut s, &noise, &output, 0).unwrap();
    let a = add(&mut s, SHADER, 400.0);
    let b = add(&mut s, SHADER, 600.0);
    ok(&mut s, "node.rename", json!({ "node": a, "name": "Glow" }));
    ok(&mut s, "node.rename", json!({ "node": b, "name": "Glow" }));
    // the same scene, as another project would hand it over: every id clashes
    let other = s.active().unwrap().clone();
    ok(&mut s, "scene.import", json!({ "scene": other }));
    let p = &s.project;
    assert_eq!(p.scenes.len(), 2);
    let copy = &p.scenes[1];
    assert_eq!(s.active_scene.as_deref(), Some(copy.id.as_str()));
    assert_ne!(copy.name, other.name, "a free name");
    assert!(copy.nodes.iter().all(|n| other.node(&n.id).is_none()), "every node is new");
    assert_eq!(copy.edges.len(), 1);
    assert!(copy.node(&copy.edges[0].from.0).is_some(), "its wire between its own nodes");
    let files: Vec<_> = p.scenes.iter().flat_map(|c| &c.nodes).filter_map(|n| n.file.clone()).collect();
    assert_eq!(files.len(), 4);
    assert!(files.iter().all(|f| files.iter().filter(|g| *g == f).count() == 1), "two nodes named alike never share a file: {files:?}");
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project.scenes.len(), 1);
}

#[test]
fn a_scene_becomes_a_layer_and_leaves_the_autopilot() {
    let mut s = session();
    let id = s.active().unwrap().id.clone();
    assert_eq!((s.active().unwrap().layer, s.active().unwrap().blend, s.active().unwrap().manual), (Layer::Scene, LayerBlend::Screen, false), "a scene, at first");
    ok(&mut s, "scene.set_layer", json!({ "layer": "Top" }));
    ok(&mut s, "scene.set_layer", json!({ "scene": id, "blend": "Multiply" }));
    ok(&mut s, "scene.set_autopilot", json!({ "on": false }));
    let scene = s.active().unwrap();
    assert_eq!((scene.layer, scene.blend, scene.manual), (Layer::Top, LayerBlend::Multiply, true));
    assert!(s.run("scene.set_layer", json!({ "layer": "Sideways" })).is_err());
    // saved only when set: an older file loads as a plain scene
    let text = ron::to_string(&s.project).unwrap();
    assert!(text.contains("layer:Top") && text.contains("manual:true"), "{text}");
    let plain: Scene = ron::from_str(r#"(id: "s_a", name: "A")"#).unwrap();
    assert_eq!((plain.layer, plain.manual), (Layer::Scene, false));
    ok(&mut s, "edit.undo", json!({}));
    assert!(!s.active().unwrap().manual);
}

#[test]
fn a_canvas_past_4k_is_brought_down_its_shape_kept() {
    assert_eq!(crate::fit_canvas(3840, 2160), (3840, 2160));
    let (w, h) = crate::fit_canvas(8192, 8192);
    assert!(u64::from(w) * u64::from(h) <= crate::CANVAS_PIXELS && w == h);
    let (w, h) = crate::fit_canvas(8192, 1024);
    assert!(u64::from(w) * u64::from(h) <= crate::CANVAS_PIXELS && (w as f32 / h as f32 - 8.0).abs() < 0.05);
}

#[test]
fn a_format_5_project_opens_unchanged_and_the_shared_signals_round_trip() {
    // format 5: no shared signals. Nothing to change but the number
    let old = r#"(format: 5, scenes: [(id: "s_1", name: "Drop", nodes: [
        (id: "n_a", kind: "velo.audio", name: "Audio In", pos: (0.0, 0.0)),
        (id: "n_k", kind: "velo.kaleido", name: "Kaleido", pos: (300.0, 0.0), mappings: [(param: "zoom", source: "n_a/4", amount: 0.5, attack_ms: 5.0, release_ms: 150.0)]),
    ], edges: [])], bindings: [(control: Key("4"), target: Macro(3), behavior: Toggle)])"#;
    let mut project: Project = ron::from_str(old).unwrap();
    let before = project.clone();
    project.migrate();
    assert_eq!(project.format, FORMAT);
    assert_eq!((&project.scenes, &project.bindings), (&before.scenes, &before.bindings), "as it was");
    assert!(project.shared.bare() && project.shared.id == SHARED);
    let text = ron::ser::to_string(&project).unwrap();
    assert!(text.starts_with(&format!("(format:{FORMAT},")) && !text.contains("shared"), "an unused shared graph isn't written: {text}");
    // a shared Beat Kick a scene maps: written, and read back the same
    let mut s = Session::with_project(project);
    ok(&mut s, "node.add", json!({ "scene": SHARED, "kind": BEAT_KICK, "pos": [0, 0] }));
    let kick = s.project.shared.nodes[0].id.clone();
    ok(&mut s, "mapping.add", json!({ "node": "n_k", "param": "spin", "source": format!("shared:{kick}") }));
    let text = ron::ser::to_string_pretty(&s.project, Default::default()).unwrap();
    assert!(text.contains(&format!("source: \"shared:{kick}/0\"")) && text.contains("shared: ("), "{text}");
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
    // a hand-edited shared graph is the shared graph whatever it calls itself
    let mut edited: Project = ron::from_str(&text.replace("id: \"shared\"", "id: \"s_x\"")).unwrap();
    edited.migrate();
    assert_eq!(edited.shared.id, SHARED);
}

#[test]
fn operators_edit_the_shared_signals_and_scenes_map_them() {
    let mut s = session();
    let scene = s.active_scene.clone().unwrap();
    let kaleido = add(&mut s, "velo.kaleido", 0.0);
    let shared = |s: &mut Session, op: &str, props: Value| {
        let mut props = props;
        props["scene"] = json!(SHARED);
        s.run(op, props)
    };
    shared(&mut s, "node.add", json!({ "kind": AUDIO })).unwrap();
    shared(&mut s, "node.add", json!({ "kind": GAIN })).unwrap();
    let [audio, gain] = [0, 1].map(|i| s.project.shared.nodes[i].id.clone());
    assert!(s.project.graphs().flat_map(|g| &g.nodes).filter(|n| n.id == audio).count() == 1, "ids are unique across every graph");
    // pictures, outputs and Probes stay in scenes
    for kind in ["velo.noise", OUTPUT, PROBE, "velo.nope"] {
        assert!(shared(&mut s, "node.add", json!({ "kind": kind })).is_err(), "{kind}");
    }
    assert!(shared(&mut s, "node.replace", json!({ "node": gain, "kind": "velo.blur" })).is_err());
    shared(&mut s, "edge.connect", json!({ "from": [audio, 1], "to": [gain, 0] })).unwrap();
    shared(&mut s, "group.add", json!({ "nodes": [audio, gain], "name": "Bass" })).unwrap();
    shared(&mut s, "note.add", json!({ "pos": [0, -100], "text": "THE KICK" })).unwrap();
    shared(&mut s, "node.set_param", json!({ "node": gain, "param": "gain", "value": 4.0 })).unwrap();
    assert_eq!(s.project.shared.edges.len(), 1);
    assert_eq!(s.project.scenes[0].nodes.len(), 1, "the scene didn't change");
    // it isn't a scene: no launching, macros, renaming, moving or deleting it
    for (op, props) in [
        ("scene.rename", json!({ "name": "X" })),
        ("scene.remove", json!({})),
        ("scene.set_layer", json!({ "layer": "Top" })),
        ("scene.set_launch", json!({ "quantize": "Off" })),
        ("macro.set", json!({ "index": 0, "value": 1.0 })),
        ("scene.duplicate", json!({})),
    ] {
        assert!(shared(&mut s, op, props).is_err(), "{op}");
    }
    // selected, it's what the operators edit by default
    ok(&mut s, "scene.select", json!({ "scene": SHARED }));
    assert_eq!(s.active().map(|g| g.id.as_str()), Some(SHARED));
    ok(&mut s, "node.add", json!({ "kind": SMOOTH }));
    assert_eq!(s.project.shared.nodes.len(), 3);
    assert!(s.run("mapping.add", json!({ "node": gain, "param": "gain", "source": "kick" })).is_err(), "nothing in it takes a mapping");
    ok(&mut s, "scene.select", json!({ "scene": scene }));
    // a scene maps one of its outputs by "shared:id" (its first) or "shared:id/port"
    ok(&mut s, "mapping.add", json!({ "node": kaleido, "param": "zoom", "source": format!("shared:{gain}") }));
    ok(&mut s, "mapping.add", json!({ "node": kaleido, "param": "spin", "source": format!("shared:{audio}/4") }));
    let sources = |s: &Session| s.project.scenes[0].nodes[0].mappings.iter().map(|m| m.source.clone()).collect::<Vec<_>>();
    assert_eq!(sources(&s), [format!("shared:{gain}/0"), format!("shared:{audio}/4")]);
    assert_eq!(s.project.scenes[0].nodes.len(), 1, "no Audio In added to the scene for it");
    for bad in [format!("shared:{gain}/1"), "shared:n_nope".into(), format!("shared:{kaleido}")] {
        assert!(s.run("mapping.add", json!({ "node": kaleido, "param": "angle", "source": bad })).is_err(), "{bad}");
    }
    ok(&mut s, "mapping.set", json!({ "node": kaleido, "param": "zoom", "source": format!("shared:{gain}"), "amount": -0.25 }));
    assert_eq!(s.project.scenes[0].nodes[0].mappings[0].amount, -0.25);
    // a duplicated scene reads the same shared signals
    ok(&mut s, "scene.duplicate", json!({}));
    assert_eq!(s.project.scenes[1].nodes[0].mappings[0].source, format!("shared:{gain}/0"));
    ok(&mut s, "edit.undo", json!({}));
    // a shared node deleted: the mappings stay (they read 0) and undo brings it back
    let before = s.project.clone();
    shared(&mut s, "node.remove", json!({ "node": gain })).unwrap();
    assert!(s.project.shared.node(&gain).is_none() && s.project.shared.edges.is_empty());
    assert_eq!(sources(&s).len(), 2);
    assert_eq!(s.undo_label(), Some("Delete Node"));
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project, before);
    // turned into a kind with fewer outputs, what read the ones it lost goes
    shared(&mut s, "node.replace", json!({ "node": audio, "kind": LFO })).unwrap();
    assert_eq!(sources(&s), [format!("shared:{gain}/0")]);
}

#[test]
fn importing_scenes_brings_the_shared_signals_they_read_once() {
    // the other show: Audio In → Gain → Smooth shared, an LFO nobody reads, two scenes on the Smooth
    let mut other = session();
    let shared = |s: &mut Session, kind: &str, y: f32| {
        ok(s, "node.add", json!({ "scene": SHARED, "kind": kind, "pos": [0, y] }));
        s.project.shared.nodes.last().unwrap().id.clone()
    };
    let (audio, gain, smooth, _lfo) = (shared(&mut other, AUDIO, 0.0), shared(&mut other, GAIN, 100.0), shared(&mut other, SMOOTH, 200.0), shared(&mut other, LFO, 300.0));
    ok(&mut other, "edge.connect", json!({ "scene": SHARED, "from": [audio, 1], "to": [gain, 0] }));
    ok(&mut other, "edge.connect", json!({ "scene": SHARED, "from": [gain, 0], "to": [smooth, 0] }));
    let kaleido = add(&mut other, "velo.kaleido", 0.0);
    ok(&mut other, "mapping.add", json!({ "node": kaleido, "param": "zoom", "source": format!("shared:{smooth}") }));
    // one mapping of a node this show doesn't have: it stays as it is
    let gone = Mapping { source: "shared:n_gone/0".into(), param: "spin".into(), ..other.project.scenes[0].nodes[0].mappings[0].clone() };
    Arc::make_mut(&mut other.project.scenes[0]).nodes[0].mappings.push(gone);
    ok(&mut other, "scene.duplicate", json!({}));
    // into a show with a shared signal of its own
    let mut s = session();
    ok(&mut s, "node.add", json!({ "scene": SHARED, "kind": BEAT_KICK, "pos": [0, 500] }));
    let before = s.project.clone();
    ok(&mut s, "scene.import", json!({ "scenes": other.project.scenes, "shared": other.project.shared }));
    let g = &s.project.shared;
    let kinds: Vec<&str> = g.nodes.iter().map(|n| n.kind.as_str()).collect();
    assert_eq!(kinds, [BEAT_KICK, AUDIO, GAIN, SMOOTH], "what the scenes read and what feeds it, once; not the LFO");
    assert_eq!(g.edges.len(), 2, "wired as they were");
    assert!(g.nodes[1..].iter().all(|n| n.pos[1] >= 700.0), "under what was there");
    let new_smooth = &g.nodes[3].id;
    assert!(new_smooth != &smooth && other.project.shared.node(new_smooth).is_none());
    for scene in &s.project.scenes[1..] {
        let sources: Vec<&str> = scene.nodes[0].mappings.iter().map(|m| m.source.as_str()).collect();
        assert_eq!(sources, [format!("shared:{new_smooth}/0").as_str(), "shared:n_gone/0"], "{}", scene.name);
    }
    assert_eq!(s.project.scenes.len(), 3);
    // one undo step
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project, before);
    // without the other show's shared signals, the mappings keep their names
    ok(&mut s, "scene.import", json!({ "scene": other.project.scenes[0] }));
    assert_eq!(s.project.shared.nodes.len(), 1);
    assert_eq!(s.project.scenes[1].nodes[0].mappings[0].source, format!("shared:{smooth}/0"));
}

#[test]
fn a_scenes_signals_are_shared_whole_and_a_linked_node_stands_where_they_were() {
    // Audio In → Gain → Smooth, framed as "Bass": the Smooth moves a Kaleido and feeds a Remap
    let mut s = session();
    let [audio, gain, smooth, remap] = [AUDIO, GAIN, SMOOTH, REMAP].map(|kind| add(&mut s, kind, 0.0));
    let kaleido = add(&mut s, "velo.kaleido", 600.0);
    for (from, to) in [((&audio, 1), &gain), ((&gain, 0), &smooth), ((&smooth, 0), &remap)] {
        ok(&mut s, "edge.connect", json!({ "from": [from.0, from.1], "to": [to, 0] }));
    }
    ok(&mut s, "mapping.add", json!({ "node": kaleido, "param": "zoom", "source": format!("{smooth}/0") }));
    ok(&mut s, "group.add", json!({ "nodes": [audio, gain, smooth], "name": "Bass" }));
    ok(&mut s, "tie.add", json!({ "pos": [300, 0], "cables": [Tie::line(&kaleido, &format!("{smooth}/0"))] }));
    let before = s.project.clone();
    // not a picture node, not a node fed by one that stays
    assert!(s.run("node.share", json!({ "nodes": [kaleido] })).is_err());
    assert!(s.run("node.share", json!({ "nodes": [gain, smooth] })).unwrap_err().contains("Audio In"));
    assert_eq!(s.project, before, "refused whole");
    ok(&mut s, "node.share", json!({ "nodes": [audio, gain, smooth] }));
    let (shared, scene) = (&s.project.shared, &s.project.scenes[0]);
    assert_eq!(shared.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), [&audio, &gain, &smooth], "moved with their ids");
    assert_eq!((shared.edges.len(), shared.groups[0].name.as_str()), (2, "Bass"), "wired and framed as they were");
    // one Shared node, where the Smooth stood, named after the group it's the output of
    let link = scene.nodes.last().unwrap();
    assert_eq!((link.kind.as_str(), link.name.as_str(), link.link.clone()), (SHARED_IN, "Bass", Some(shared_key(&smooth, 0))));
    assert_eq!(scene.nodes.len(), 3, "the Remap, the Kaleido, the link");
    assert_eq!(scene.node(&kaleido).unwrap().mappings[0].source, format!("{}/0", link.id), "the mapping reads the link");
    assert_eq!(scene.edges, [Edge { from: (link.id.clone(), 0), to: (remap.clone(), 0) }], "and so does the wire");
    assert_eq!(scene.ties[0].cables, [Tie::line(&kaleido, &format!("{}/0", link.id))], "the tie holds the cable still");
    assert!(scene.groups.is_empty());
    // saved and read back the same, at this format
    let text = ron::ser::to_string_pretty(&s.project, Default::default()).unwrap();
    assert!(text.contains(&format!("link: Some(\"shared:{smooth}/0\")")), "{text}");
    assert_eq!(ron::from_str::<Project>(&text).unwrap(), s.project);
    // one undo step
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project, before);
    // nothing reads it: a link to the last node of the chain all the same
    let lfo = add(&mut s, LFO, 900.0);
    ok(&mut s, "node.share", json!({ "nodes": [lfo] }));
    assert_eq!(s.project.scenes[0].nodes.last().unwrap().link, Some(shared_key(&lfo, 0)));
    // a Shared node is added with its link, in a scene only, and nothing turns into one
    ok(&mut s, "node.add", json!({ "kind": SHARED_IN, "link": format!("shared:{lfo}") }));
    assert_eq!(s.project.scenes[0].nodes.last().unwrap().name, "LFO 2", "named after what it reads");
    for bad in
        [json!({ "kind": SHARED_IN }), json!({ "kind": SHARED_IN, "link": "shared:n_nope/0" }), json!({ "kind": SHARED_IN, "link": format!("shared:{lfo}/3") }), json!({ "kind": SHARED_IN, "link": format!("shared:{lfo}"), "scene": SHARED })]
    {
        assert!(s.run("node.add", bad.clone()).is_err(), "{bad}");
    }
    assert!(s.run("node.replace", json!({ "node": remap, "kind": SHARED_IN })).is_err());
}

#[test]
fn a_shared_node_is_made_local_and_mappings_of_shared_signals_are_shown_as_nodes() {
    // shared: Audio In → Gain; the scene: a Shared on the Gain, moving a Kaleido and feeding a Smooth
    let mut s = session();
    let shared = |s: &mut Session, kind: &str, x: f32| {
        ok(s, "node.add", json!({ "scene": SHARED, "kind": kind, "pos": [x, 50] }));
        s.project.shared.nodes.last().unwrap().id.clone()
    };
    let (audio, gain) = (shared(&mut s, AUDIO, 0.0), shared(&mut s, GAIN, 300.0));
    ok(&mut s, "edge.connect", json!({ "scene": SHARED, "from": [audio, 1], "to": [gain, 0] }));
    ok(&mut s, "node.set_param", json!({ "node": gain, "param": "gain", "value": 4.0 }));
    assert_eq!(s.project.shared.node(&gain).unwrap().params["gain"][0], 4.0, "a shared node's setting, set from the scene");
    let (kaleido, smooth) = (add(&mut s, "velo.kaleido", 900.0), add(&mut s, SMOOTH, 900.0));
    ok(&mut s, "node.add", json!({ "kind": SHARED_IN, "link": format!("shared:{gain}"), "pos": [600, 400] }));
    let link = s.project.scenes[0].nodes.last().unwrap().id.clone();
    ok(&mut s, "mapping.add", json!({ "node": kaleido, "param": "zoom", "source": format!("{link}/0") }));
    ok(&mut s, "edge.connect", json!({ "from": [link, 0], "to": [smooth, 0] }));
    let before = s.project.clone();
    assert!(s.run("node.make_local", json!({ "node": smooth })).is_err(), "only a Shared node");
    ok(&mut s, "node.make_local", json!({ "node": link }));
    let scene = &s.project.scenes[0];
    assert!(scene.node(&link).is_none() && s.project.shared == before.shared, "the link is gone, the shared signals are as they were");
    // its own Audio In and Gain, wired and set as the shared ones, the Gain where the link stood
    let copy = |kind: &str| scene.nodes.iter().find(|n| n.kind == kind && n.id != smooth).unwrap();
    let (a, g) = (copy(AUDIO), copy(GAIN));
    assert!(a.id != audio && g.id != gain, "new ids");
    assert_eq!((g.params["gain"][0], g.pos, a.pos), (4.0, [600.0, 400.0], [300.0, 400.0]));
    assert!(scene.edges.contains(&Edge { from: (a.id.clone(), 1), to: (g.id.clone(), 0) }) && scene.edges.contains(&Edge { from: (g.id.clone(), 0), to: (smooth.clone(), 0) }));
    assert_eq!(scene.node(&kaleido).unwrap().mappings[0].source, format!("{}/0", g.id));
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project, before, "one undo step");
    // mappings reading the shared signals with no cable: a Shared node each, once an output
    ok(&mut s, "mapping.add", json!({ "node": kaleido, "param": "spin", "source": format!("shared:{audio}/4") }));
    ok(&mut s, "mapping.add", json!({ "node": kaleido, "param": "angle", "source": format!("shared:{audio}/4") }));
    let k = s.project.scenes[0].nodes.iter().position(|n| n.id == kaleido).unwrap();
    let gone = Mapping { source: "shared:n_gone/0".into(), param: "segments".into(), ..s.project.scenes[0].nodes[k].mappings[0].clone() };
    Arc::make_mut(&mut s.project.scenes[0]).nodes[k].mappings.push(gone);
    let count = s.project.scenes[0].nodes.len();
    ok(&mut s, "scene.link_shared", json!({}));
    let scene = &s.project.scenes[0];
    let shown = scene.nodes.last().unwrap();
    assert_eq!(scene.nodes.len(), count + 1, "one node for the two mappings of the same output");
    assert_eq!((shown.name.as_str(), shown.link.clone()), ("Audio In kick", Some(shared_key(&audio, 4))));
    assert!(shown.pos[0] < scene.nodes.iter().filter(|n| n.id != shown.id).map(|n| n.pos[0]).fold(f32::INFINITY, f32::min), "left of the graph");
    let sources: Vec<&str> = scene.node(&kaleido).unwrap().mappings.iter().map(|m| m.source.as_str()).collect();
    assert_eq!(sources[1..], [format!("{}/0", shown.id).as_str(), format!("{}/0", shown.id).as_str(), "shared:n_gone/0"], "one that's gone is left as it is");
    // nothing left to show: nothing changes
    let after = s.project.clone();
    ok(&mut s, "scene.link_shared", json!({}));
    assert_eq!(s.project, after);
}

#[test]
fn pasted_nodes_get_ids_names_and_files_of_their_own_and_keep_only_wires_that_still_reach() {
    let mut s = session();
    let lfo = add(&mut s, LFO, -200.0);
    let noise = add(&mut s, "velo.noise", 0.0);
    let blur = add(&mut s, "velo.blur", 200.0);
    let output = add(&mut s, "velo.output", 400.0);
    let shader = add(&mut s, SHADER, 600.0);
    connect(&mut s, &noise, &blur, 0).unwrap();
    connect(&mut s, &blur, &output, 0).unwrap();
    ok(&mut s, "mapping.add", json!({ "node": blur, "param": "amount", "source": format!("{lfo}/0") }));
    let scene = s.active().unwrap().clone();
    let picked = |ids: &[&String]| scene.nodes.iter().filter(|n| ids.contains(&&n.id)).cloned().collect::<Vec<_>>();
    // Noise, Blur and the Shader, as the canvas copies them, pasted beside: the Output stays behind
    ok(&mut s, "node.paste", json!({ "nodes": picked(&[&noise, &blur, &shader]), "edges": scene.edges, "pos": [1000.0, 500.0] }));
    assert_eq!(s.undo_label(), Some("Paste Nodes"));
    let now = s.active().unwrap();
    let new = &now.nodes[scene.nodes.len()..];
    assert_eq!(new.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["Noise 2", "Blur 2", "Shader 2"]);
    assert!(new.iter().all(|n| scene.node(&n.id).is_none()), "every id is new");
    assert_eq!((new[0].pos, new[1].pos, new[2].pos), ([1000.0, 500.0], [1200.0, 500.0], [1600.0, 500.0]), "their top-left corner at pos");
    assert_ne!(new[2].file, scene.node(&shader).unwrap().file, "a shader file of its own");
    let edges: Vec<_> = now.edges[scene.edges.len()..].iter().map(|e| (e.from.0.as_str(), e.to.0.as_str())).collect();
    assert_eq!(edges, [(new[0].id.as_str(), new[1].id.as_str())], "the wire among them; the one to the Output is left out");
    assert_eq!(new[1].mappings[0].source, format!("{lfo}/0"), "the LFO is in this scene: still read");
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.active().unwrap(), &scene, "one undo step");
    // into another scene: the LFO that didn't come along isn't read; one that did is, as the copy
    ok(&mut s, "scene.add", json!({}));
    ok(&mut s, "node.paste", json!({ "nodes": picked(&[&blur]), "pos": [0.0, 0.0] }));
    assert!(s.active().unwrap().nodes[0].mappings.is_empty());
    ok(&mut s, "node.paste", json!({ "nodes": picked(&[&lfo, &blur]), "pos": [0.0, 300.0] }));
    let other = s.active().unwrap();
    assert_eq!(other.nodes[2].mappings[0].source, format!("{}/0", other.nodes[1].id));
    // the shared signals take signal nodes only
    assert!(s.run("node.paste", json!({ "nodes": picked(&[&noise]), "pos": [0.0, 0.0], "scene": SHARED })).is_err());
    ok(&mut s, "node.paste", json!({ "nodes": picked(&[&lfo]), "pos": [0.0, 0.0], "scene": SHARED }));
    assert_eq!(s.project.shared.nodes.len(), 1);
    // a Shared node whose shared output isn't in this project (copied from another) stays behind
    let stray = Node { kind: SHARED_IN.into(), link: Some("shared:n_nope/0".into()), ..picked(&[&blur])[0].clone() };
    assert!(s.run("node.paste", json!({ "nodes": [stray.clone()], "pos": [0.0, 0.0] })).is_err());
    let before = s.active().unwrap().nodes.len();
    ok(&mut s, "node.paste", json!({ "nodes": [stray, picked(&[&noise])[0].clone()], "pos": [0.0, 600.0] }));
    assert_eq!(s.active().unwrap().nodes.len(), before + 1, "only the Noise");
}

#[test]
fn a_sequence_repeats_its_run_and_starts_over() {
    let step = |scene: &str| Step { scene: scene.into(), bars: 4, ..Default::default() };
    let mut q = Sequence { steps: ["a", "b", "c", "d"].map(step).into(), repeat: Some(Repeat { from: 1, to: 2, times: 3 }), ..Default::default() };
    let played = |q: &Sequence, blocks: usize| {
        let mut at = Some((0, 1));
        let mut out = String::new();
        while let Some((i, pass)) = at.filter(|_| out.len() < blocks) {
            out += &q.steps[i].scene;
            at = q.after(i, pass);
        }
        out
    };
    assert_eq!(played(&q, 10), "abcbcbcdab");
    q.again = false;
    assert_eq!(played(&q, 99), "abcbcbcd", "and stops");
    // a block gone: the run closes up around it, wherever it was
    q.remove(0);
    assert_eq!((played(&q, 99).as_str(), q.repeat), ("bcbcbcd", Some(Repeat { from: 0, to: 1, times: 3 })));
    q.remove(1);
    assert_eq!(played(&q, 99), "bbbd");
    q.remove(0);
    assert_eq!((played(&q, 99).as_str(), q.repeat), ("d", None), "its only block: the run goes too");
    // in and out of the run
    q.steps = ["a", "b", "c"].map(step).into();
    q.set_looped(2, true);
    q.set_looped(1, true);
    assert_eq!(q.repeat, Some(Repeat { from: 1, to: 2, times: 2 }));
    q.set_looped(1, false);
    q.set_looped(0, false);
    assert_eq!(q.repeat, Some(Repeat { from: 2, to: 2, times: 2 }));
    q.set_looped(2, false);
    assert!(q.repeat.is_none() && Sequence::default().after(0, 1).is_none());
}

#[test]
fn a_sequence_is_cut_measured_and_laid_over_its_music() {
    let step = |scene: &str, bars| Step { scene: scene.into(), bars, ..Default::default() };
    let mut q = Sequence { steps: vec![step("a", 4), step("a", 8), step("b", 2)], repeat: Some(Repeat { from: 0, to: 1, times: 3 }), ..Default::default() };
    assert_eq!((q.bar_of(1), q.bar_of(9), q.played_bars()), (4, 14, 38), "the run of 12 bars twice more");
    assert_eq!((q.block_at(0.0), q.block_at(4.0), q.block_at(13.9), q.block_at(14.0)), (Some((0, 0)), Some((1, 4)), Some((2, 12)), None));
    // a glide cut a quarter in: the first half ends a quarter of the way, the run keeps both
    (q.steps[0].macros, q.steps[1].macros, q.steps[1].glide) = (Some([0.0; MACROS]), Some([1.0; MACROS]), true);
    assert!(!q.split(1, 0) && !q.split(1, 8) && !q.split(9, 1) && q.split(1, 2));
    assert_eq!(q.steps.iter().map(|s| (s.bars, s.macros.map(|m| m[0]))).collect::<Vec<_>>(), [(4, Some(0.0)), (2, Some(0.25)), (6, Some(1.0)), (2, None)]);
    assert_eq!((q.repeat, q.played_bars()), (Some(Repeat { from: 0, to: 2, times: 3 }), 38));
    q.insert(0, step("c", 1));
    assert_eq!(q.repeat, Some(Repeat { from: 1, to: 3, times: 3 }));
    // bar 1 is half a second into the file: beat 4 at 120 BPM is two seconds on
    let audio = Soundtrack { path: "song.mp3".into(), bpm: 120.0, at: 0.5 };
    assert_eq!((audio.second(4.0), audio.beat(2.5)), (2.5, 4.0));
}

#[test]
fn a_sequence_is_saved_checked_and_follows_its_scenes() {
    let mut s = Session::default();
    ok(&mut s, "scene.add", json!({}));
    ok(&mut s, "scene.add", json!({}));
    let ids: Vec<String> = s.project.scenes.iter().map(|c| c.id.clone()).collect();
    assert!(!ron::to_string(&s.project).unwrap().contains("sequence"), "left out while there's none");
    ok(&mut s, "sequence.set", json!({ "steps": [{ "scene": ids[0] }, { "scene": ids[1], "bars": 900, "macros": [2, 0, 0, 0, 0, 0, 0, 0], "glide": true }], "repeat": { "from": 0, "to": 1, "times": 1 } }));
    let q = &s.project.sequence;
    assert_eq!((q.steps[0].bars, q.steps[1].bars, q.steps[1].macros.unwrap()[0], q.repeat.unwrap().times, q.again), (8, STEP_BARS, 1.0, 2, true));
    let back: Project = ron::from_str(&ron::to_string(&s.project).unwrap()).unwrap();
    assert_eq!(back, s.project);
    for bad in [json!({}), json!({ "steps": [{ "scene": "s_nope" }] }), json!({ "steps": [{ "scene": SHARED }] }), json!({ "steps": [{ "scene": ids[0] }], "repeat": { "from": 0, "to": 1, "times": 2 } })] {
        assert!(s.run("sequence.set", bad).is_err());
    }
    // a file written by hand opens with what can play of it
    let mut hand = s.project.clone();
    let q = std::sync::Arc::make_mut(&mut hand.sequence);
    q.steps[0].scene = "s_nope".into();
    q.repeat = Some(Repeat { from: 2, to: 0, times: 2 });
    q.audio = Some(Soundtrack { path: String::new(), bpm: f32::NAN, at: 0.0 });
    hand.migrate();
    assert_eq!((hand.sequence.steps.len(), hand.sequence.repeat, &hand.sequence.audio), (1, None, &None));
    let audio = json!({ "steps": [], "audio": { "path": "/song.mp3", "bpm": 900 } });
    ok(&mut s, "sequence.set", audio);
    assert_eq!(s.project.sequence.audio, Some(Soundtrack { path: "/song.mp3".into(), bpm: 300.0, at: 0.0 }));
    ok(&mut s, "edit.undo", json!({}));
    // a scene deleted takes its blocks along; undone, both are back
    ok(&mut s, "scene.remove", json!({ "scene": ids[1] }));
    assert_eq!((s.project.sequence.steps.len(), s.project.sequence.repeat.unwrap().to), (1, 0));
    ok(&mut s, "edit.undo", json!({}));
    assert_eq!(s.project, back);
    // played macros: moved, morphed, and no undo step of their own
    let (label, revision) = (s.undo_label(), s.revision());
    s.play_macros(&ids[1], [0.5; MACROS], 16.0);
    assert_eq!((s.project.scenes[1].macros[7].value, s.morph.take(), s.undo_label()), (0.5, Some((ids[1].clone(), 16.0)), label));
    assert_ne!(s.revision(), revision, "the engine hears of it");
}

#[test]
fn a_show_has_several_timelines_and_one_is_open() {
    let mut s = Session::default();
    ok(&mut s, "scene.add", json!({}));
    ok(&mut s, "scene.add", json!({}));
    let ids: Vec<String> = s.project.scenes.iter().map(|c| c.id.clone()).collect();
    let names = |s: &Session| s.project.all_timelines().map(|q| q.name.clone()).collect::<Vec<_>>().join(" ");
    ok(&mut s, "sequence.set", json!({ "name": "a", "steps": [{ "scene": ids[0] }] }));
    ok(&mut s, "sequence.add", json!({ "name": "b", "copy": true }));
    ok(&mut s, "sequence.add", json!({ "name": "c" }));
    assert_eq!((names(&s).as_str(), s.project.timeline, s.project.sequence.steps.len()), ("a b c", 2, 0));
    // one set without its name keeps it; another than the open one by its place
    ok(&mut s, "sequence.set", json!({ "steps": [{ "scene": ids[1] }] }));
    ok(&mut s, "sequence.set", json!({ "timeline": 0, "steps": [{ "scene": ids[1] }, { "scene": ids[0] }], "goes_on": true, "again": false }));
    assert_eq!((names(&s).as_str(), s.project.timelines[0].steps.len(), s.project.sequence.steps.len()), ("a b c", 2, 1));
    ok(&mut s, "sequence.open", json!({ "timeline": 0 }));
    assert!(s.project.sequence.goes_on && s.project.sequence.steps.len() == 2);
    // moved past each other, the open one stays open
    ok(&mut s, "sequence.move", json!({ "timeline": 0, "to": 9 }));
    assert_eq!((names(&s).as_str(), s.project.timeline, s.project.sequence.name.as_str()), ("b c a", 2, "a"));
    let back: Project = ron::from_str(&ron::to_string(&s.project).unwrap()).unwrap();
    assert_eq!(back, s.project);
    // a scene deleted leaves every one of them
    ok(&mut s, "scene.remove", json!({ "scene": ids[1] }));
    assert_eq!(s.project.all_timelines().map(|q| q.steps.len()).collect::<Vec<_>>(), [1, 0, 1]);
    // one before the open one gone, then the open one, then all
    ok(&mut s, "sequence.remove", json!({ "timeline": 0 }));
    assert_eq!((names(&s).as_str(), s.project.timeline), ("c a", 1));
    ok(&mut s, "sequence.remove", json!({ "timeline": 1 }));
    assert_eq!((names(&s).as_str(), s.project.timeline), ("c", 0));
    ok(&mut s, "sequence.remove", json!({ "timeline": 0 }));
    assert_eq!((s.project.sequence.as_ref(), s.project.timelines.len()), (&Sequence::default(), 0));
    for (op, bad) in [("sequence.open", json!({ "timeline": 1 })), ("sequence.set", json!({ "timeline": 1, "steps": [] })), ("sequence.remove", json!({ "timeline": 1 }))] {
        assert!(s.run(op, bad).is_err(), "{op}");
    }
}

#[test]
fn layers_are_stacked_in_their_own_places() {
    let mut s = Session::default();
    let ids: Vec<String> = (0..5)
        .map(|_| {
            s.run("scene.add", json!({})).unwrap();
            s.project.scenes.last().unwrap().id.clone()
        })
        .collect();
    let [a, b, c, d, e] = [0, 1, 2, 3, 4].map(|i| ids[i].as_str());
    // b over d over what goes out, e under it: the engine draws the list's first nearest to it
    s.run("scene.stack", json!({ "top": [b, d], "bottom": [e] })).unwrap();
    let list = |s: &Session| s.project.scenes.iter().map(|s| (s.id.clone(), s.layer)).collect::<Vec<_>>();
    let is = |order: [(&str, Layer); 5]| order.map(|(id, l)| (id.to_string(), l)).to_vec();
    assert_eq!(list(&s), is([(a, Layer::Scene), (d, Layer::Top), (c, Layer::Scene), (b, Layer::Top), (e, Layer::Bottom)]));
    assert!(s.run("scene.stack", json!({ "top": [b], "bottom": [b] })).is_err());
    assert!(s.run("scene.stack", json!({ "top": ["s_none"] })).is_err());
    s.run("scene.set_layer", json!({ "scene": b, "opacity": 3.0 })).unwrap();
    assert_eq!(s.project.scene(b).unwrap().opacity, None, "all of it is nothing to write down");
    s.run("scene.set_layer", json!({ "scene": b, "opacity": 0.25 })).unwrap();
    assert_eq!(s.project.scene(b).unwrap().opacity, Some(0.25));
}

#[test]
fn lights_are_kept_to_what_the_wire_takes() {
    let mut s = Session::default();
    ok(&mut s, "lights.set", json!({ "lights": [{ "name": "wash", "address": 511, "channels": "D R G B W 255", "zone": [0.9, -1, 0.5, 0], "level": 7 }, {}] }));
    let l = &s.project.lights[0];
    assert_eq!((l.address, l.zone, l.level), (507, [0.5, 0.0, 0.5, 0.02], 2.0));
    assert_eq!(channels(&l.channels).unwrap()[4..], [Channel::White, Channel::Fixed(255)]);
    assert_eq!(s.project.lights[1], Light::default());
    for bad in ["", "R G X", "R 256"] {
        assert!(s.run("lights.set", json!({ "lights": [{ "channels": bad }] })).is_err(), "{bad:?}");
    }
    let back: Project = ron::from_str(&ron::to_string(&s.project).unwrap()).unwrap();
    assert_eq!(back, s.project);
    // one a hand broke in the file goes, the rest stay
    let mut hand = back;
    std::sync::Arc::make_mut(&mut hand.lights)[0].channels = "?".into();
    hand.migrate();
    assert_eq!(hand.lights.len(), 1);
}
