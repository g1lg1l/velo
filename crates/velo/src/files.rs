//! Project files, autosave and crash recovery. From Ravune (bd10814), trimmed for Velo.
//! A project is one file (docs/project-format.md §2): `Show.velo`, a zip of `project.ron` and each
//! Shader node's code in `shaders/`; exported to share, the files its nodes show too, in `media/`.
//! A bundle, the same as a folder `Show.velo/`, still opens and saves as one, and so does a plain
//! RON file with the code inline (older projects, the autosave).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use eframe::egui::{self, RichText};
use serde_json::json;
use velo_core::{FORMAT, Node, Project, Session, is_shader};

use crate::shell::Tone;
use crate::{App, kit};

pub const EXTENSION: &str = "velo";
/// In a bundle: the document, and the folder of shader files.
const PROJECT: &str = "project.ron";
const SHADERS: &str = "shaders";
/// In a project exported to share: the files its nodes show (pictures, movies, fonts).
pub const MEDIA: &str = "media";
/// A scene's picture in its file, among My scenes.
pub const COVER: &str = "cover.png";
const AUTOSAVE_SECONDS: f64 = 60.0;
/// Unsaved work from a session that didn't close cleanly, waiting for "restore?": set aside, so
/// no session's autosave writes over it.
const RECOVER: &str = "recover.velo";

/// Shader files being watched for an outside editor's saves.
#[derive(Default)]
pub struct Watch {
    /// Each file's modification time when last looked at; cleared on open and save.
    pub seen: HashMap<String, SystemTime>,
    last: f64,
}

/// Opens `path` in the outside editor: `editor` (an app's name on macOS, a command elsewhere)
/// or the system's app for it. On macOS a type with no app falls back to the text editor.
pub fn launch(editor: &str, path: &Path) -> Result<(), String> {
    use std::process::Command;
    let editor = editor.trim();
    let mut command = if cfg!(target_os = "macos") {
        let mut c = Command::new("open");
        if !editor.is_empty() {
            c.args(["-a", editor]);
        }
        c
    } else if !editor.is_empty() {
        let mut words = editor.split_whitespace();
        let mut c = Command::new(words.next().unwrap_or(editor));
        c.args(words);
        c
    } else if cfg!(windows) {
        let mut c = Command::new("cmd");
        c.args(["/C", "start", ""]);
        c
    } else {
        Command::new("xdg-open")
    };
    let mut child = command.arg(path).spawn().map_err(|e| e.to_string())?;
    if cfg!(target_os = "macos") && editor.is_empty() {
        let path = path.to_path_buf();
        std::thread::spawn(move || {
            if !child.wait().is_ok_and(|s| s.success()) {
                let _ = Command::new("open").arg("-t").arg(path).status();
            }
        });
    }
    Ok(())
}

/// An action waiting for "save changes?" confirmation.
pub enum Pending {
    New,
    Open(PathBuf),
    /// Close and open the updated Velo (Preferences → Updates).
    Restart,
    /// The demo: the Velo template, live (docs/product.md's first five minutes).
    Demo,
    /// The window's close button, with work unsaved; the project menu's Quit.
    Quit,
    /// Out of the project, back to the start screen's list.
    Start,
}

/// Where Velo keeps its settings, autosave and crash lock: `VELO_DATA` when set (a
/// separate profile, e.g. a second copy for testing), else the OS app-data folder.
pub fn data_dir() -> Option<PathBuf> {
    std::env::var_os("VELO_DATA").map(PathBuf::from).or_else(|| eframe::storage_dir("Velo"))
}

/// In Velo's data folder: what each panic said, the newest last.
pub const CRASH_LOG: &str = "crash.log";
/// The crash log's newest bytes kept: a few dozen reports, backtraces and all.
const CRASH_LOG_KEEP: usize = 256 * 1024;

/// From now on a panic, on any thread, is added to the crash log (when, which Velo on which
/// system, the thread, the message and where, a backtrace) before the usual hook runs. The path
/// is found here, once: nothing is done on the render or audio threads until one panics.
pub fn log_crashes() {
    let Some(path) = data_file(CRASH_LOG) else { return };
    let previous = std::panic::take_hook();
    // two threads panicking at once write one after the other
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed");
        // the compile worker catches a build's panic and goes on (that scene's error): a line, not a crash
        let trace = if name == "velo compile" { "(caught: the scene's build failed, Velo went on)".to_string() } else { std::backtrace::Backtrace::force_capture().to_string() };
        let report = format!("--- {} · Velo {} · {} {}\nthread '{name}' {info}\n{trace}\n", crate::stamp(), env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);
        {
            let _writing = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let _ = std::fs::write(&path, appended(std::fs::read(&path).unwrap_or_default(), report.as_bytes(), CRASH_LOG_KEEP));
        }
        previous(info);
    }));
}

/// `log` with `report` added, its oldest lines dropped to keep it to `keep` bytes.
fn appended(mut log: Vec<u8>, report: &[u8], keep: usize) -> Vec<u8> {
    log.extend_from_slice(report);
    let over = log.len().saturating_sub(keep);
    if over > 0 {
        // from the start of a line: just after the first line end at or past `over - 1`
        let cut = log[over - 1..].iter().position(|&b| b == b'\n').map_or(log.len(), |i| over + i);
        log.drain(..cut);
    }
    log
}

/// `VELO_CAPTURE_TO=shot.png`: once the window has settled (5 s, past the "Opened…"
/// notice), saves what it shows as a PNG and closes. Docs screenshots, with no
/// screen-recording permission needed.
pub fn capture_to_file(ctx: &egui::Context) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ASKED: AtomicBool = AtomicBool::new(false);
    let Some(path) = std::env::var_os("VELO_CAPTURE_TO") else { return };
    // VELO_CAPTURE_AT=seconds: later than 5 s (an AI reply to wait for)
    let at = std::env::var("VELO_CAPTURE_AT").ok().and_then(|s| s.parse().ok()).unwrap_or(5.0);
    if ctx.input(|i| i.time) > at && !ASKED.swap(true, Ordering::Relaxed) {
        let done = ctx.clone();
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |image| {
            if let Err(e) = save_png(Path::new(&path), &image) {
                eprintln!("velo: couldn't save the capture: {e}");
            }
            done.send_viewport_cmd(egui::ViewportCommand::Close);
            done.request_repaint();
        })));
    }
    ctx.request_repaint();
}

fn save_png(path: &Path, image: &egui::ColorImage) -> std::io::Result<()> {
    let mut png = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(path)?), image.size[0] as u32, image.size[1] as u32);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header().map_err(std::io::Error::other)?.write_image_data(image.as_raw()).map_err(std::io::Error::other)
}

fn data_file(name: &str) -> Option<PathBuf> {
    let dir = data_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join(name))
}

/// The bundle `path` names: the folder itself, or its `project.ron` (what an open dialog that
/// can't pick folders returns).
pub fn bundle(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        return Some(path.to_path_buf());
    }
    let dir = path.parent().filter(|_| path.file_name().is_some_and(|f| f == PROJECT))?;
    dir.extension().is_some_and(|e| e == EXTENSION).then(|| dir.to_path_buf())
}

/// A shader file name a project may use: a plain `.wgsl` name inside `shaders/`. A project
/// can come from anyone: "../../somewhere" must never be read or written.
fn plain(file: &str) -> bool {
    Path::new(file).file_name().is_some_and(|f| f == file) && (file.ends_with(".wgsl") || file.ends_with(".fs")) && !file.starts_with('.')
}

/// Where a Shader node's code goes in `shaders/`: its file, or one named after its id (nodes
/// from single-file projects, names a project shouldn't have).
fn file_of(node: &Node) -> String {
    node.file.clone().filter(|f| plain(f)).unwrap_or_else(|| format!("{}.wgsl", node.id))
}

/// Writes a node's code to `shaders/` if the file doesn't hold it already; returns the file.
fn store(dir: &Path, node: &Node, code: &str) -> Result<PathBuf, String> {
    let path = dir.join(SHADERS).join(file_of(node));
    if std::fs::read_to_string(&path).ok().as_deref() != Some(code) {
        write_file(&path, code.as_bytes())?;
    }
    Ok(path)
}

/// Whether `path` is a one-file project: a zip.
pub fn is_package(path: &Path) -> bool {
    let mut magic = [0u8; 4];
    path.is_file() && std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut magic)).is_ok() && magic == *b"PK\x03\x04"
}

/// A project: one file, a bundle (their shader files read into the nodes; a missing one is
/// listed, the node keeps no code) or a RON file. Returns it and the shader files that weren't there.
pub fn read(path: &Path) -> Result<(Project, Vec<String>), String> {
    if is_package(path) {
        return read_package(path, package_dir(MEDIA, path).as_deref());
    }
    let Some(dir) = bundle(path) else { return Ok((read_ron(path)?, Vec::new())) };
    let mut project = read_ron(&dir.join(PROJECT))?;
    let mut missing = Vec::new();
    for node in project.scenes.iter_mut().flat_map(|s| &mut Arc::make_mut(s).nodes) {
        let Some(file) = node.file.clone() else { continue };
        match plain(&file).then(|| std::fs::read_to_string(dir.join(SHADERS).join(&file)).ok()).flatten() {
            Some(code) => node.code = Some(code),
            None => missing.push(file),
        }
    }
    Ok((project, missing))
}

fn read_ron(path: &Path) -> Result<Project, String> {
    parse(&std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?, path)
}

fn parse(text: &str, path: &Path) -> Result<Project, String> {
    let mut project: Project = ron::from_str(text).map_err(|e| tr!("{} is not a valid project: {}", path.display(), e))?;
    // saving it here would drop whatever the newer version added
    if project.format > FORMAT {
        return Err(tr!("{} was saved by a newer Velo: update to open it", path.display()));
    }
    project.migrate();
    Ok(project)
}

/// Where a one-file project's own folders go in Velo's data folder (its media, its shaders being
/// edited outside): named after it and where it is.
fn package_dir(kind: &str, path: &Path) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).hash(&mut hash);
    let stem = path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    Some(data_dir()?.join(kind).join(format!("{stem}-{:08x}", hash.finish() as u32)))
}

/// A one-file project: `project.ron`, the shaders' code from `shaders/`, and what `media/` holds
/// written out under `media` (its own folder in Velo's data folder), its nodes pointed there.
pub fn read_package(path: &Path, media: Option<&Path>) -> Result<(Project, Vec<String>), String> {
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).map_err(|e| err(&e))?).map_err(|e| err(&e))?;
    let text = |zip: &mut zip::ZipArchive<std::fs::File>, name: &str| {
        let mut text = String::new();
        zip.by_name(name).ok()?.read_to_string(&mut text).ok().map(|_| text)
    };
    let mut project = parse(&text(&mut zip, PROJECT).ok_or_else(|| tr!("{} is not a valid project: {}", path.display(), PROJECT))?, path)?;
    let mut missing = Vec::new();
    for node in project.scenes.iter_mut().flat_map(|s| &mut Arc::make_mut(s).nodes) {
        let Some(file) = node.file.clone() else { continue };
        match plain(&file).then(|| text(&mut zip, &format!("{SHADERS}/{file}"))).flatten() {
            Some(code) => node.code = Some(code),
            None => missing.push(file),
        }
    }
    let Some(media) = media.filter(|_| zip.file_names().any(|n| n.is_ok_and(|n| n.starts_with(MEDIA)))) else { return Ok((project, missing)) };
    // nothing from outside the zip's own media folder, and nowhere outside ours
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| err(&e))?;
        let Some(name) = entry.enclosed_name().filter(|n| n.starts_with(MEDIA) && !entry.is_dir()) else { continue };
        let to = media.join(&name);
        let written = to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::File::create(&to)).and_then(|mut out| std::io::copy(&mut entry, &mut out));
        written.map_err(|e| format!("{}: {e}", to.display()))?;
    }
    for paths in media_paths(&mut project) {
        *paths = each_line(paths, |path| {
            let own = Path::new(path);
            let ours = own.starts_with(MEDIA) && own.components().all(|c| matches!(c, std::path::Component::Normal(_)));
            Ok(ours.then(|| media.join(own).to_string_lossy().into_owned()))
        })?;
    }
    Ok((project, missing))
}

/// The files a project shows and plays: its nodes', and its timelines' music.
fn media_paths(project: &mut Project) -> impl Iterator<Item = &mut String> {
    let nodes = project.scenes.iter_mut().flat_map(|s| &mut Arc::make_mut(s).nodes).filter_map(|n| n.media.as_mut());
    let timelines = project.timelines.iter_mut().chain([&mut project.sequence]).filter(|q| q.audio.is_some());
    nodes.chain(timelines.filter_map(|q| Arc::make_mut(q).audio.as_mut().map(|a| &mut a.path)))
}

/// `paths` (a file, or a Media List's, one a line) with each that `change` gives another for put
/// in its place.
fn each_line(paths: &str, mut change: impl FnMut(&str) -> Result<Option<String>, String>) -> Result<String, String> {
    let lines: Result<Vec<String>, String> = paths.lines().map(|line| Ok(change(line.trim())?.unwrap_or_else(|| line.to_string()))).collect();
    Ok(lines?.join("\n"))
}

/// Writes a one-file project: a zip of `project.ron` and each Shader node's code in `shaders/`.
/// With `media`, the files its nodes show go in `media/` too, their paths made its own: it opens
/// on any computer. `cover`: its picture, a PNG.
pub fn write_package(path: &Path, project: &Project, media: bool, cover: Option<&[u8]>) -> Result<(), String> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let written = pack(&tmp, &err, project, media, cover).and_then(|()| std::fs::rename(&tmp, path).map_err(|e| err(&e)));
    if written.is_err() {
        // (half a copy of gigabytes, on a disk that is full)
        let _ = std::fs::remove_file(&tmp);
    }
    written
}

fn pack(tmp: &Path, err: &dyn Fn(&dyn std::fmt::Display) -> String, project: &Project, media: bool, cover: Option<&[u8]>) -> Result<(), String> {
    use zip::write::SimpleFileOptions;
    let mut zip = zip::ZipWriter::new(std::fs::File::create(tmp).map_err(|e| err(&e))?);
    let text = SimpleFileOptions::default();
    let stored_as_is = text.compression_method(zip::CompressionMethod::Stored);
    let mut stored = project.clone();
    let mut written = std::collections::HashSet::new();
    for node in stored.scenes.iter_mut().flat_map(|s| &mut Arc::make_mut(s).nodes) {
        let Some(code) = node.code.take() else { continue };
        let file = file_of(node);
        if written.insert(file.clone()) {
            zip.start_file(format!("{SHADERS}/{file}"), text).map_err(|e| err(&e))?;
            zip.write_all(code.as_bytes()).map_err(|e| err(&e))?;
        }
        node.file = Some(file);
    }
    if media {
        // each file (or folder of frames) once, under a name of its own; pictures and movies are
        // packed already, so they go in as they are
        let mut names: HashMap<PathBuf, String> = HashMap::new();
        for paths in media_paths(&mut stored) {
            *paths = each_line(paths, |path| {
                let from = PathBuf::from(path);
                if !from.exists() {
                    return Ok(None);
                }
                if let Some(name) = names.get(&from) {
                    return Ok(Some(name.clone()));
                }
                let file = from.file_name().map_or_else(|| "media".to_string(), |f| f.to_string_lossy().into_owned());
                let (stem, ext) = file.rsplit_once('.').filter(|_| from.is_file()).map_or((file.as_str(), String::new()), |(s, e)| (s, format!(".{e}")));
                let taken = |n: &String| names.values().any(|v| v == n);
                let name = std::iter::once(format!("{MEDIA}/{stem}{ext}")).chain((2..).map(|k| format!("{MEDIA}/{stem}-{k}{ext}"))).find(|n| !taken(n)).expect("a free name");
                for file in if from.is_dir() { walk(&from) } else { vec![from.clone()] } {
                    // a folder's files under its name, as they sit in it
                    let at = match file.strip_prefix(&from) {
                        Ok(rest) if !rest.as_os_str().is_empty() => format!("{name}/{}", rest.to_string_lossy().replace('\\', "/")),
                        _ => name.clone(),
                    };
                    let size = std::fs::metadata(&file).map_or(0, |m| m.len());
                    zip.start_file(at, stored_as_is.large_file(size >= u64::from(u32::MAX))).map_err(|e| err(&e))?;
                    std::io::copy(&mut std::fs::File::open(&file).map_err(|e| format!("{}: {e}", file.display()))?, &mut zip).map_err(|e| err(&e))?;
                }
                names.insert(from, name.clone());
                Ok(Some(name))
            })?;
        }
    }
    if let Some(png) = cover {
        zip.start_file(COVER, stored_as_is).map_err(|e| err(&e))?;
        zip.write_all(png).map_err(|e| err(&e))?;
    }
    let ron = ron::ser::to_string_pretty(&stored, ron::ser::PrettyConfig::default().compact_arrays(true)).map_err(|e| e.to_string())?;
    zip.start_file(PROJECT, text).map_err(|e| err(&e))?;
    zip.write_all(ron.as_bytes()).map_err(|e| err(&e))?;
    let file = zip.finish().map_err(|e| err(&e))?;
    file.sync_all().map_err(|e| err(&e))
}

/// Every file under `dir`, in its folders too.
fn walk(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).flat_map(|p| if p.is_dir() { walk(&p) } else { vec![p] }).collect();
    files.sort();
    files
}

/// The entries a search for missing files looks at, at most: a whole disk would take minutes.
const SEARCH_ENTRIES: usize = 50_000;

/// A path to a file that isn't there. What a node shows by name ("shape:torus", "ndi:…") isn't one.
fn gone(path: &str) -> bool {
    let path = Path::new(path);
    path.is_absolute() && !path.exists()
}

/// The files the project's nodes show, and its timelines' music, that aren't there (a list's one
/// by one), each once.
pub fn missing_media(project: &Project) -> Vec<String> {
    let mut missing: Vec<String> = Vec::new();
    let music = project.all_timelines().filter_map(|q| Some(q.audio.as_ref()?.path.as_str()));
    for media in project.graphs().flat_map(|g| &g.nodes).filter_map(|n| n.media.as_deref()).chain(music) {
        for path in media.lines().map(str::trim).filter(|p| gone(p)) {
            if !missing.iter().any(|m| m == path) {
                missing.push(path.to_string());
            }
        }
    }
    missing
}

/// A file or folder named as each of `names` under `dir`, the nearest first: its folders too,
/// hidden ones left out, [`SEARCH_ENTRIES`] entries at most.
fn find_by_name(dir: &Path, names: &[&str]) -> HashMap<String, PathBuf> {
    let mut found = HashMap::new();
    let mut folders = std::collections::VecDeque::from([dir.to_path_buf()]);
    let mut seen = 0;
    while let Some(folder) = folders.pop_front() {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            seen += 1;
            if seen > SEARCH_ENTRIES {
                return found;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            // (a link to a folder isn't followed: it could lead back up)
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                folders.push_back(entry.path());
            }
            if names.contains(&name.as_str()) {
                found.entry(name).or_insert_with(|| entry.path());
            }
        }
    }
    found
}

/// `media` with each missing file `found` has by its name pointed there (a list's lines one by one).
// shortcut: two missing files of one name in different folders get the same one; match their folders too if that bites
fn relinked(media: &str, found: &HashMap<String, PathBuf>) -> String {
    let line = |line: &str| {
        let name = Path::new(line.trim()).file_name().and_then(|n| n.to_str());
        match name.and_then(|n| found.get(n)).filter(|_| gone(line.trim())) {
            Some(path) => path.to_string_lossy().into_owned(),
            None => line.to_string(),
        }
    };
    media.lines().map(line).collect::<Vec<_>>().join("\n")
}

/// Writes a bundle: each Shader node's code to `shaders/` (only files that changed, so an
/// outside editor isn't told about the others), then `project.ron` without the code.
pub fn write_bundle(dir: &Path, project: &Project) -> Result<(), String> {
    let shaders = dir.join(SHADERS);
    std::fs::create_dir_all(&shaders).map_err(|e| format!("{}: {e}", shaders.display()))?;
    let mut stored = project.clone();
    for node in stored.scenes.iter_mut().flat_map(|s| &mut Arc::make_mut(s).nodes) {
        let Some(code) = node.code.take() else { continue };
        store(dir, node, &code)?;
        node.file = Some(file_of(node));
    }
    write_ron(&dir.join(PROJECT), &stored)
}

/// Writes a single-file project (the autosave; a project opened from one).
pub fn write_ron(path: &Path, project: &Project) -> Result<(), String> {
    write_file(path, to_ron(project)?.as_bytes())
}

fn to_ron(project: &Project) -> Result<String, String> {
    ron::ser::to_string_pretty(project, ron::ser::PrettyConfig::default().compact_arrays(true)).map_err(|e| e.to_string())
}

/// Runs `job` on Velo's one writing thread, after the jobs given before it: files written there
/// never stall a frame, and never pass each other.
pub fn background(job: impl FnOnce() + Send + 'static) {
    type Job = Box<dyn FnOnce() + Send>;
    static WRITER: std::sync::LazyLock<std::sync::mpsc::Sender<Job>> = std::sync::LazyLock::new(|| {
        let (tx, jobs) = std::sync::mpsc::channel::<Job>();
        let _ = std::thread::Builder::new().name("velo writer".into()).spawn(move || jobs.into_iter().for_each(|job| job()));
        tx
    });
    let _ = WRITER.send(Box::new(job));
}

/// Waits for what was given to [`background`] so far (quitting).
pub fn written() {
    let (tx, done) = std::sync::mpsc::channel();
    background(move || {
        let _ = tx.send(());
    });
    let _ = done.recv();
}

/// Writes to a temp file first and syncs it, so a crash mid-save never corrupts a file.
pub fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let written = std::fs::File::create(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    written.and_then(|_| std::fs::rename(&tmp, path)).map_err(|e| format!("{}: {e}", path.display()))
}

/// Shader files an outside editor changed since they were last seen, as (scene, node, code).
/// `seen` holds each file's modification time; a file not seen before counts as unchanged.
pub fn changed_shaders(dir: &Path, project: &Project, seen: &mut HashMap<String, SystemTime>) -> Vec<(String, String, String)> {
    let mut changed = Vec::new();
    for scene in &project.scenes {
        for node in &scene.nodes {
            if !is_shader(&node.kind) {
                continue;
            }
            let file = file_of(node);
            let path = dir.join(SHADERS).join(&file);
            let Ok(time) = std::fs::metadata(&path).and_then(|m| m.modified()) else { continue };
            if seen.insert(file, time).is_some_and(|before| before != time)
                && let Ok(code) = std::fs::read_to_string(&path)
                && node.code.as_deref() != Some(code.as_str())
            {
                changed.push((scene.id.clone(), node.id.clone(), code));
            }
        }
    }
    changed
}

/// This session's lock, `session-<pid>.lock`, held (an OS file lock) while Velo runs, and its
/// snapshot of unsaved work, `autosave-<pid>.velo`: each running Velo has its own pair, and a
/// lock nobody holds is a session that crashed or closed with work unsaved.
fn own_lock() -> String {
    format!("session-{}.lock", std::process::id())
}

fn own_autosave() -> String {
    format!("autosave-{}.velo", std::process::id())
}

static HELD: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();

/// Unsaved work from a session that crashed or closed with changes, if any (the newest).
/// Also marks this session as running.
pub fn take_recovery() -> Option<Project> {
    let dir = data_dir()?;
    std::fs::create_dir_all(&dir).ok()?;
    let recovered = recover_in(&dir);
    if let Ok(lock) = std::fs::File::create(dir.join(own_lock()))
        && lock.try_lock().is_ok()
    {
        let _ = HELD.set(lock);
    }
    recovered
}

/// Sets aside the snapshot of every session in `dir` that ended without cleaning up (its lock
/// held by nobody; `session.lock` is an older Velo's), and reads what waits for "restore?".
fn recover_in(dir: &Path) -> Option<Project> {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.strip_prefix("session").and_then(|n| n.strip_suffix(".lock")) else { continue };
        // a running Velo holds its own
        if std::fs::File::open(entry.path()).is_ok_and(|f| f.try_lock().is_err()) {
            continue;
        }
        let snapshot = dir.join(format!("autosave{pid}.velo"));
        if snapshot.exists() {
            // the newest is the one offered; one still unanswered stays beside it, not lost
            let recover = dir.join(RECOVER);
            if recover.exists() {
                let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let _ = std::fs::rename(&recover, dir.join(format!("recover-{secs}.velo")));
            }
            let _ = std::fs::rename(&snapshot, &recover);
        }
        let _ = std::fs::remove_file(entry.path());
    }
    read_ron(&dir.join(RECOVER)).ok()
}

impl App {
    pub fn dirty(&self) -> bool {
        self.session.project != self.saved
    }

    pub fn file_name(&self) -> String {
        self.file.as_deref().and_then(Path::file_stem).map_or(tr!("Untitled").into(), |s| s.to_string_lossy().into_owned())
    }

    /// The work Velo closed with unsaved last time, open again (the start screen's Restore):
    /// its snapshot becomes this session's, so a crash now still has it.
    pub fn restore_recovery(&mut self) {
        if let Some(project) = self.recovery.take() {
            if let (Some(from), Some(to)) = (data_file(RECOVER), data_file(&own_autosave())) {
                let _ = std::fs::rename(from, to);
            }
            self.autosaved = project.clone();
            self.load_project(project, None, Project::default());
        }
    }

    /// The work Velo closed with unsaved last time, thrown away (held to discard).
    pub fn discard_recovery(&mut self) {
        self.recovery = None;
        if let Some(file) = data_file(RECOVER) {
            let _ = std::fs::remove_file(file);
        }
    }

    fn load_project(&mut self, project: Project, file: Option<PathBuf>, saved: Project) {
        self.remember_layout();
        self.restore_layout(file.as_deref());
        // a project is open: the start screen has done its part
        self.start = false;
        self.switch_workspace(self.settings.project_view);
        self.session = Session::with_project(project);
        if self.export.is_some() {
            self.end_export();
        }
        // (what was read or played for the one before isn't this one's)
        self.settings.autopilot.on &= !self.settings.autopilot.sequence;
        (self.music, self.music_ahead) = (None, None);
        self.enter_timeline();
        if let Some(live) = &mut self.live {
            live.restart();
        }
        // the loading screen again while this project's scenes are built and pictured (not for
        // a new or a one-scene project, ready at once; not in a screenshot run)
        if self.session.project.scenes.len() > 1 && std::env::var_os("VELO_CAPTURE_TO").is_none() {
            (self.splash, self.splash_from) = (Some(None), None);
        }
        self.saved = saved;
        self.file = file;
        self.watch.seen.clear();
        self.missing = missing_media(&self.session.project).len();
    }

    /// File → Find missing files…: a folder picked is searched for files named as the missing
    /// ones; each found is relinked (one undo step), and Velo says how many were.
    pub fn find_missing_dialog(&mut self) {
        let missing = missing_media(&self.session.project);
        if missing.is_empty() {
            self.missing = 0;
            return self.say(Tone::Done, tr!("No file is missing"));
        }
        let Some(dir) = self.project_dialog().pick_folder() else { return };
        let names: Vec<&str> = missing.iter().filter_map(|m| Path::new(m).file_name()?.to_str()).collect();
        let found = find_by_name(&dir, &names);
        let mut edits = Vec::new();
        for graph in self.session.project.graphs() {
            for n in &graph.nodes {
                let Some(media) = n.media.as_deref() else { continue };
                let new = relinked(media, &found);
                if new != media {
                    edits.push(json!({ "scene": graph.id, "node": n.id, "media": new }));
                }
            }
        }
        for props in edits {
            self.run_merge("node.set_media", props, "relink");
        }
        let timelines: Vec<_> = self.session.project.all_timelines().cloned().collect();
        for (i, q) in timelines.iter().enumerate() {
            let Some(audio) = &q.audio else { continue };
            let new = relinked(&audio.path, &found);
            if new != audio.path {
                let mut props = json!(q);
                (props["timeline"], props["audio"]["path"]) = (json!(i), json!(new));
                self.run_merge("sequence.set", props, "relink");
            }
        }
        self.session.close_merge();
        self.missing = missing_media(&self.session.project).len();
        match missing.len() - self.missing {
            0 => self.say(Tone::Error, tr!("None of the {} missing files is in {}", missing.len(), dir.display())),
            n => self.say(Tone::Done, tr!("Found {} of the {} missing files", n, missing.len())),
        }
    }

    /// New/Open: asks first if there are unsaved changes; Quit too while an output shows.
    pub fn request(&mut self, action: Pending) {
        if self.dirty() || matches!(action, Pending::Quit) && !self.live_outputs().is_empty() {
            self.pending = Some(action);
        } else {
            self.perform(action);
        }
    }

    fn perform(&mut self, action: Pending) {
        match action {
            Pending::New => self.load_project(Project::default(), None, Project::default()),
            Pending::Open(path) => match read(&path) {
                Ok((project, missing)) => {
                    let path = bundle(&path).unwrap_or(path);
                    self.remember(&path);
                    self.load_project(project.clone(), Some(path), project);
                    match missing.is_empty() {
                        true if self.missing > 0 => {
                            let said = tr!("Opened {}. Files missing: {}, their nodes show black", self.file_name(), self.missing);
                            self.toast = Some(crate::shell::Toast::new(Tone::Action, said).with_action(tr!("Find them…"), "missing"));
                        }
                        true => self.say(Tone::Done, tr!("Opened {}", self.file_name())),
                        false => self.say(Tone::Error, tr!("Opened {}, but these shader files are missing: {}", self.file_name(), missing.join(", "))),
                    }
                }
                Err(e) => self.say(Tone::Error, e),
            },
            Pending::Restart => self.updates.restart = true,
            Pending::Quit => self.quitting = Some(false),
            Pending::Start => {
                self.load_project(Project::default(), None, Project::default());
                self.switch_workspace(crate::Workspace::Studio);
                self.start = true;
            }
            Pending::Demo => {
                let demo = crate::templates::demo();
                self.load_project(demo.clone(), None, demo);
                // the first five minutes' one guide: long enough to read (screenshots go without it)
                self.toast = std::env::var_os("VELO_CAPTURE_TO")
                    .is_none()
                    .then(|| crate::shell::Toast::new(Tone::Action, tr!("The demo: play some music. The knobs below are its macros; the scenes' + starts more from a template.").into()).lasting(20.0));
            }
        }
    }

    /// The latest of the recent projects (ten kept).
    fn remember(&mut self, path: &Path) {
        let recent = &mut self.settings.recent;
        recent.retain(|p| p != path);
        recent.insert(0, path.to_path_buf());
        recent.truncate(10);
    }

    /// Where the project dialogs start: the open project's folder, else the last project's (the
    /// system's own memory is the last folder any dialog of the app saw, pictures included).
    fn projects_dir(&self) -> Option<PathBuf> {
        self.file.iter().chain(&self.settings.recent).find_map(|p| p.parent().filter(|d| d.is_dir())).map(Path::to_path_buf)
    }

    fn project_dialog(&self) -> rfd::FileDialog {
        let dialog = rfd::FileDialog::new();
        match self.projects_dir() {
            Some(dir) => dialog.set_directory(dir),
            None => dialog,
        }
    }

    pub fn open_dialog(&mut self) {
        // a bundle is a folder: dialogs that can't pick one take its project.ron
        if let Some(path) = self.project_dialog().add_filter(tr!("Velo project"), &[EXTENSION, "ron"]).pick_file() {
            self.request(Pending::Open(path));
        }
    }

    pub fn save(&mut self) -> bool {
        match self.file.clone() {
            Some(path) => self.save_to(path),
            None => self.save_as(),
        }
    }

    pub fn save_as(&mut self) -> bool {
        let dialog = self.project_dialog().add_filter(tr!("Velo project"), &[EXTENSION]).set_file_name(format!("{}.{EXTENSION}", self.file_name()));
        match dialog.save_file() {
            Some(path) => self.save_to(path.with_extension(EXTENSION)),
            None => false,
        }
    }

    /// Saves as one file, unless `path` is a bundle or a RON file already (it stays one until
    /// Save As).
    fn save_to(&mut self, path: PathBuf) -> bool {
        let project = &self.session.project;
        let written = if path.is_dir() {
            write_bundle(&path, project)
        } else if path.is_file() && !is_package(&path) {
            write_ron(&path, project)
        } else {
            write_package(&path, project, false, None)
        };
        match written {
            Ok(()) => {
                self.saved = self.session.project.clone();
                // nothing unsaved now: a crash from here offers nothing older than this
                self.autosave_wait();
                if let Some(snapshot) = data_file(&own_autosave()) {
                    let _ = std::fs::remove_file(snapshot);
                }
                self.autosaved = self.saved.clone();
                self.remember(&path);
                if self.file.is_some() && self.file.as_ref() != Some(&path) {
                    self.remember_layout();
                }
                self.file = Some(path);
                self.remember_layout();
                self.watch.seen.clear();
                self.toast = Some(crate::shell::Toast::file(tr!("Saved {}", self.file_name()), self.file.as_deref().unwrap()));
                true
            }
            Err(e) => {
                self.say(Tone::Error, e);
                false
            }
        }
    }

    /// Adds the scenes of another project (one file, a bundle or a RON file) to this one, as one
    /// undoable step.
    pub fn import_dialog(&mut self) {
        let Some(path) = self.project_dialog().add_filter(tr!("Velo project"), &[EXTENSION, "ron"]).pick_file() else { return };
        self.import_scenes(&path, false);
    }

    /// That scene alone, as a project.
    pub fn one_scene(&self, id: &str) -> Project {
        let mut project = self.session.project.clone();
        project.scenes.retain(|s| s.id == id);
        // what controllers do belongs to the show it came from
        project.bindings.clear();
        (project.sequence, project.lights) = Default::default();
        project.timelines.clear();
        project.timeline = 0;
        project.name = project.scenes.first().map_or_else(String::new, |s| s.name.clone());
        project
    }

    /// Writes the project, or one scene of it as a project of its own, to one file with the
    /// files its nodes show: what to hand to someone else.
    pub fn export_dialog(&mut self, scene: Option<&str>) {
        let project = scene.map_or_else(|| self.session.project.clone(), |id| self.one_scene(id));
        let name = if scene.is_some() { project.name.clone() } else { self.file_name() };
        let Some(path) = self.project_dialog().add_filter(tr!("Velo project"), &[EXTENSION]).set_file_name(format!("{name}.{EXTENSION}")).save_file() else { return };
        let path = path.with_extension(EXTENSION);
        match write_package(&path, &project, true, None) {
            Ok(()) => self.toast = Some(crate::shell::Toast::file(tr!("Exported {}: one file with its media, ready to share", path.file_name().unwrap_or_default().to_string_lossy()), &path)),
            Err(e) => self.say(Tone::Error, e),
        }
    }

    /// Twice a second, in a bundle or a one-file project: what an outside editor saved comes
    /// into its node, each save one undoable step.
    pub fn watch_shaders(&mut self, now: f64) {
        if now - self.watch.last < 0.5 {
            return;
        }
        self.watch.last = now;
        let Some(dir) = self.shader_dir() else { return };
        for (scene, node, code) in changed_shaders(&dir, &self.session.project, &mut self.watch.seen) {
            self.run("node.set_code", json!({ "scene": scene, "node": node, "code": code }));
        }
    }

    /// Where the Shader nodes' files are for an outside editor: the bundle itself, or for a
    /// one-file project a folder of its own in Velo's data folder.
    fn shader_dir(&self) -> Option<PathBuf> {
        let file = self.file.as_deref()?;
        if file.is_dir() {
            return Some(file.to_path_buf());
        }
        package_dir("editing", file).filter(|_| is_package(file))
    }

    /// Opens a Shader node's file in the outside editor (Preferences → Code), saving the
    /// project first if it never was; Velo then picks up every save made there.
    pub fn edit_outside(&mut self, node: &str) {
        if self.shader_dir().is_none() && !self.save_as() {
            return;
        }
        let Some(dir) = self.shader_dir() else { return };
        let Some(n) = self.session.project.graphs().flat_map(|s| &s.nodes).find(|n| n.id == node) else { return };
        let opened = std::fs::create_dir_all(dir.join(SHADERS)).map_err(|e| e.to_string()).and_then(|_| store(&dir, n, n.code.as_deref().unwrap_or_default())).and_then(|path| launch(&self.settings.editor, &path).map(|_| path));
        match opened {
            Ok(path) => self.say(Tone::Action, tr!("Editing {} outside Velo: every save shows here", path.file_name().unwrap_or_default().to_string_lossy())),
            Err(e) => self.say(Tone::Error, tr!("Couldn't open the code editor: {}", e)),
        }
    }

    /// Every 60 s, snapshot unsaved work for crash recovery (nothing unsaved, nothing to snapshot).
    /// Work still waiting for "restore?" has a file of its own, so this never waits for the answer.
    /// Put in text, written and synced on a thread of its own, one at a time: neither a big project
    /// nor a slow disk stalls a frame.
    pub fn autosave(&mut self, now: f64) {
        if let Some(Ok(written)) = self.autosaving.as_ref().map(std::sync::mpsc::Receiver::try_recv) {
            self.autosaving = None;
            self.autosaved_with(written);
        }
        if now - self.last_autosave < AUTOSAVE_SECONDS || self.autosaving.is_some() {
            return;
        }
        self.last_autosave = now;
        if self.dirty() && self.session.project != self.autosaved {
            let project = self.session.project.clone();
            match data_file(&own_autosave()).ok_or_else(|| tr!("no folder for Velo's data").to_string()) {
                Ok(path) => {
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let written = write_ron(&path, &project);
                        let _ = tx.send((project, written));
                    });
                    self.autosaving = Some(rx);
                }
                Err(e) => self.autosaved_with((project, Err(e))),
            }
        }
    }

    fn autosaved_with(&mut self, (project, written): (Project, Result<(), String>)) {
        match written {
            Ok(()) => self.autosaved = project,
            Err(e) => self.say(Tone::Error, tr!("Couldn't keep a copy of your unsaved work: {}", e)),
        }
    }

    /// The autosave being written, done: nothing else may write or remove its file meanwhile.
    fn autosave_wait(&mut self) {
        if let Some(written) = self.autosaving.take().and_then(|rx| rx.recv().ok()) {
            self.autosaved_with(written);
        }
    }

    /// On a clean exit with nothing unsaved, drop the lock; otherwise keep the work for next time.
    /// Work still waiting for "restore?" stays in its own file and is offered again.
    pub fn exit_cleanup(&mut self) {
        self.autosave_wait();
        written(); // the chats, the cards' pictures
        if self.dirty() {
            if let Some(path) = data_file(&own_autosave()) {
                let _ = write_ron(&path, &self.session.project);
            }
        } else {
            for name in [own_lock(), own_autosave()] {
                if let Some(path) = data_file(&name) {
                    let _ = std::fs::remove_file(path); // nothing to recover next time
                }
            }
        }
    }

    /// "Save changes?" (before New, Open, the demo, an update's restart, and the window's close
    /// button), "quit while the outputs show?" and "restore unsaved work?" dialogs.
    pub fn file_modals(&mut self, ctx: &egui::Context) {
        // the close button: unsaved work, or an output showing, asks first; otherwise, or with an
        // answer given, it just goes (a film's run ends by itself, with what it built unsaved:
        // nobody's there to answer)
        if ctx.input(|i| i.viewport().close_requested()) && self.quitting.is_none() && (self.dirty() || !self.live_outputs().is_empty()) && self.reel.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            // over an output on the same display, the question would be hidden
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            self.pending.get_or_insert(Pending::Quit);
        }
        if self.quitting == Some(false) {
            self.quitting = Some(true);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        let t = self.theme.clone();
        if let Some(action) = self.pending.take() {
            let quit = matches!(action, Pending::Quit);
            let title = if quit { tr!("Quit Velo") } else { tr!("Unsaved changes") };
            let name = self.file_name();
            // quitting with the work saved but an output showing: only that is asked
            let (dirty, showing) = (self.dirty(), quit && !self.live_outputs().is_empty());
            let (choice, closed) = kit::modal(ctx, &t, "unsaved", title, 380.0, |ui| {
                if !dirty {
                    ui.label(RichText::new(tr!("Quit while the outputs show?")).strong().color(t.fg_text));
                    ui.add(egui::Label::new(RichText::new(tr!("Their screens go dark.")).color(t.fg_muted)).wrap());
                    ui.add_space(t.gap);
                    let shown = kit::actions(ui, &t, &[(kit::Variant::Ghost, Some(crate::icons::X), tr!("Cancel")), (kit::Variant::Destructive, Some(crate::icons::POWER), tr!("Quit"))]);
                    // (1 quits, 2 cancels, as below)
                    return shown.iter().position(egui::Response::clicked).map(|i| 2 - i);
                }
                ui.label(RichText::new(tr!("Save changes to {}?", name)).strong().color(t.fg_text));
                ui.label(RichText::new(tr!("Your changes will be lost if you don't save them.")).color(t.fg_muted));
                // one question for both: the outputs going dark is said here too
                if showing {
                    ui.add(egui::Label::new(RichText::new(tr!("The outputs showing go dark too.")).color(t.fg_muted)).wrap());
                }
                ui.add_space(t.gap);
                // the way out on the left, what's asked for on the right, as the system's own dialogs
                let shown = kit::actions(
                    ui,
                    &t,
                    &[(kit::Variant::Ghost, Some(crate::icons::X), tr!("Cancel")), (kit::Variant::Secondary, Some(crate::icons::TRASH), tr!("Don't Save")), (kit::Variant::Primary, Some(crate::icons::FLOPPY_DISK), tr!("Save"))],
                );
                // (0 saves, 1 doesn't, 2 cancels)
                shown.iter().position(egui::Response::clicked).map(|i| 2 - i)
            });
            match if closed { Some(2) } else { choice } {
                Some(0) if self.save() => self.perform(action),
                Some(1) => {
                    // quitting without saving: nothing to offer back next time
                    if quit {
                        self.saved = self.session.project.clone();
                    }
                    self.perform(action);
                }
                Some(2) => {}
                _ => self.pending = Some(action), // still open (or save was cancelled)
            }
        }
        // (the start screen offers it itself, as one of the things to open)
        if !self.start
            && let Some(project) = self.recovery.take()
        {
            let (choice, closed) = kit::modal(ctx, &t, "recover", tr!("Restore unsaved work?"), 380.0, |ui| {
                ui.add(egui::Label::new(RichText::new(tr!("Velo closed with unsaved changes last time. You can pick up where you left off.")).color(t.fg_muted)).wrap());
                ui.add_space(t.gap);
                // side by side, Restore on the right; throwing the work away can't be undone: held, not clicked
                let (discard, restore) = ui.columns(2, |c| {
                    let discard = kit::hold_button(&mut c[0], &t, Some(crate::icons::TRASH), tr!("Hold to discard"), tr!("Discarded"), 1.0);
                    let w = c[1].available_width();
                    (discard, kit::action_sized(&mut c[1], &t, kit::Variant::Primary, Some(crate::icons::CLOCK_COUNTER_CLOCKWISE), tr!("Restore"), Some(w)).clicked())
                });
                if restore { Some(0) } else { discard.then_some(1) }
            });
            self.recovery = Some(project);
            match choice {
                Some(0) => self.restore_recovery(),
                Some(_) => self.discard_recovery(),
                // closed: its file stays, asked again next time
                None if closed => self.recovery = None,
                None => {}
            }
        }
    }
}

pub fn reveal(path: &std::path::Path) -> std::io::Result<()> {
    use std::process::Command;
    let path = std::path::absolute(path)?;
    #[cfg(target_os = "macos")]
    let mut child = Command::new("open").arg("-R").arg(path).spawn()?;
    #[cfg(target_os = "windows")]
    let mut child = Command::new("explorer.exe").arg("/select,").arg(path).spawn()?;
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let mut child = Command::new("xdg-open").arg(path.parent().unwrap_or(&path)).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crash_log_keeps_its_newest_lines() {
        assert_eq!(appended(b"one\n".to_vec(), b"two\n", 100), b"one\ntwo\n", "room for both");
        // 19 bytes, 10 kept: the oldest whole lines go
        assert_eq!(appended(b"first\nsecond\n".to_vec(), b"third\n", 10), b"third\n");
        assert_eq!(appended(b"a\nb\n".to_vec(), b"c\n", 4), b"b\nc\n", "cut where a line starts");
        assert!(appended(Vec::new(), &[b'x'; 50], 10).is_empty(), "a line longer than all it may keep: nothing half");
    }

    #[test]
    fn the_writing_thread_keeps_the_order_and_quitting_waits_for_it() {
        let done = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        for i in 0..20 {
            let done = done.clone();
            background(move || done.lock().unwrap().push(i));
        }
        written();
        assert_eq!(*done.lock().unwrap(), (0..20).collect::<Vec<_>>());
    }

    #[test]
    fn a_crashed_sessions_work_is_set_aside_and_a_running_ones_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("velo-recover-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut session = Session::default();
        session.run("scene.add", serde_json::json!({ "name": "Crashed" })).unwrap();
        // a session that crashed: its lock left, held by nobody
        std::fs::write(dir.join("session-1.lock"), b"").unwrap();
        write_ron(&dir.join("autosave-1.velo"), &session.project).unwrap();
        // one still running: its lock held
        let running = std::fs::File::create(dir.join("session-2.lock")).unwrap();
        running.try_lock().unwrap();
        write_ron(&dir.join("autosave-2.velo"), &Project::default()).unwrap();
        assert_eq!(recover_in(&dir), Some(session.project.clone()));
        assert!(!dir.join("session-1.lock").exists() && !dir.join("autosave-1.velo").exists());
        assert!(dir.join("session-2.lock").exists() && dir.join("autosave-2.velo").exists(), "a running Velo's files aren't touched");
        // not answered: offered again next time
        assert_eq!(recover_in(&dir), Some(session.project));
        drop(running);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_files_are_found_by_name_in_a_folder_and_relinked() {
        let dir = std::env::temp_dir().join(format!("velo-missing-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for folder in ["one", "two/deeper/frames", ".hidden"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        for file in ["one/clip.mov", "two/deeper/frames/0001.png", ".hidden/logo.png", "two/deeper/clip.mov"] {
            std::fs::write(dir.join(file), b"").unwrap();
        }
        let gone = |name: &str| format!("{}/{name}", if cfg!(windows) { "C:/gone" } else { "/gone" });
        let mut session = Session::default();
        session.run("scene.add", json!({})).unwrap();
        let here = dir.join("one").join("clip.mov").to_string_lossy().into_owned();
        for (kind, media) in [("velo.video", gone("clip.mov")), ("velo.image", gone("frames")), ("velo.medialist", format!("{}\n{here}\n{}", gone("logo.png"), gone("clip.mov"))), ("velo.mesh", "shape:torus".into())] {
            session.run("node.add", json!({ "kind": kind, "pos": [0, 0], "media": media })).unwrap();
        }
        // a name, a list's line, each once; what's there and a shape made in Velo aren't missing
        assert_eq!(missing_media(&session.project), [gone("clip.mov"), gone("frames"), gone("logo.png")]);
        // the nearest of each name, a folder of frames too, nothing hidden
        let found = find_by_name(&dir, &["clip.mov", "frames", "logo.png"]);
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found["clip.mov"], dir.join("one").join("clip.mov"));
        assert_eq!(found["frames"], dir.join("two").join("deeper").join("frames"));
        // a list's missing lines pointed there, the rest as they were
        let list = format!("{}\n{here}\n{}", gone("logo.png"), gone("clip.mov"));
        assert_eq!(relinked(&list, &found), format!("{}\n{here}\n{here}", gone("logo.png")));
        assert_eq!(relinked("shape:torus", &found), "shape:torus");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn projects_round_trip_through_ron_files() {
        let dir = std::env::temp_dir().join("velo-files-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("show.velo");
        let mut session = Session::default();
        session.run("scene.add", serde_json::json!({ "name": "Drop" })).unwrap();
        session.run("project.set_canvas", serde_json::json!({ "width": 1280, "height": 720 })).unwrap();
        write_ron(&path, &session.project).unwrap();
        assert_eq!(read(&path).unwrap(), (session.project, Vec::new()));
        assert!(!dir.join("show.velo.tmp").exists(), "temp file renamed away");
        std::fs::write(&path, "not ron").unwrap();
        assert!(read(&path).is_err());
        std::fs::write(&path, format!("(format: {})", FORMAT + 1)).unwrap();
        assert!(read(&path).unwrap_err().contains("newer"), "a newer file isn't opened (saving it would lose data)");
    }

    #[test]
    fn one_file_projects_carry_their_shaders_and_when_exported_their_media() {
        let dir = std::env::temp_dir().join(format!("velo-package-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("frames")).unwrap();
        // a picture, and a folder of frames, somewhere on this computer
        let (picture, frames) = (dir.join("logo.png"), dir.join("frames"));
        std::fs::write(&picture, b"png bytes").unwrap();
        std::fs::write(frames.join("0001.png"), b"frame one").unwrap();
        let mut session = Session::default();
        session.run("scene.add", json!({})).unwrap();
        session.run("node.add", json!({ "kind": velo_core::SHADER, "name": "Tunnel", "code": velo_engine::TEMPLATE })).unwrap();
        for media in [&picture, &picture, &frames] {
            session.run("node.add", json!({ "kind": velo_core::IMAGE })).unwrap();
            Arc::make_mut(&mut session.project.scenes[0]).nodes.last_mut().unwrap().media = Some(media.to_string_lossy().into_owned());
        }
        // a Media List: a file a line, one of them gone
        let clip = dir.join("clip.mp4");
        std::fs::write(&clip, b"a clip").unwrap();
        session.run("node.add", json!({ "kind": velo_core::IMAGE })).unwrap();
        Arc::make_mut(&mut session.project.scenes[0]).nodes.last_mut().unwrap().media = Some(format!("{}\n/gone/away.png\n{}", clip.display(), picture.display()));
        let song = dir.join("song.mp3");
        std::fs::write(&song, b"a song").unwrap();
        session.run("sequence.set", json!({ "steps": [], "audio": { "path": song, "bpm": 128.0 } })).unwrap();
        let project = session.project.clone();
        // saved: one file, the code in it, the media where they are
        let path = dir.join("Show.velo");
        write_package(&path, &project, false, None).unwrap();
        assert!(is_package(&path) && !dir.join("Show.velo.tmp").exists());
        assert_eq!(read_package(&path, None).unwrap(), (project.clone(), Vec::new()));
        // exported: the media go in too, each once, and come out somewhere else
        let shared = dir.join("Shared.velo");
        write_package(&shared, &project, true, None).unwrap();
        std::fs::remove_file(&picture).unwrap();
        let (opened, missing) = read_package(&shared, Some(&dir.join("out"))).unwrap();
        assert!(missing.is_empty());
        let shown: Vec<PathBuf> = opened.scenes[0].nodes.iter().filter_map(|n| n.media.as_deref().map(PathBuf::from)).collect();
        assert_eq!(shown.len(), 4);
        let list: Vec<PathBuf> = opened.scenes[0].nodes.last().unwrap().media.as_ref().unwrap().lines().map(PathBuf::from).collect();
        assert_eq!((std::fs::read(&list[0]).unwrap(), &list[1], &list[2]), (b"a clip".to_vec(), &PathBuf::from("/gone/away.png"), &shown[0]));
        assert!(shown.iter().all(|m| m.starts_with(dir.join("out"))), "{shown:?}");
        assert_eq!(shown[0], shown[1], "one file for the two nodes that show it");
        assert_eq!(std::fs::read(&shown[0]).unwrap(), b"png bytes");
        assert_eq!(std::fs::read(shown[2].join("0001.png")).unwrap(), b"frame one", "a folder of frames whole");
        assert_eq!(opened.scenes[0].nodes[0].code, project.scenes[0].nodes[0].code);
        assert_eq!(std::fs::read(&opened.sequence.audio.as_ref().unwrap().path).unwrap(), b"a song");
        // and a RON file is no zip
        write_ron(&dir.join("Old.velo"), &project).unwrap();
        assert!(!is_package(&dir.join("Old.velo")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundles_keep_shaders_as_files_and_see_outside_saves() {
        let dir = std::env::temp_dir().join(format!("velo-bundle-test-{}", std::process::id())).join("Show.velo");
        let _ = std::fs::remove_dir_all(&dir);
        let mut session = Session::default();
        session.run("scene.add", json!({})).unwrap();
        session.run("node.add", json!({ "kind": velo_core::SHADER, "name": "Tunnel", "code": velo_engine::TEMPLATE })).unwrap();
        session.run("node.add", json!({ "kind": "velo.noise" })).unwrap();
        // a node from a single-file project: code, no file
        let scene = session.project.scenes[0].id.clone();
        let mut project = session.project.clone();
        Arc::make_mut(&mut project.scenes[0]).nodes.push(Node { code: Some("old".into()), ..crate::test_node("n_old", velo_core::SHADER, "Old") });
        write_bundle(&dir, &project).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("shaders/tunnel.wgsl")).unwrap(), velo_engine::TEMPLATE);
        assert_eq!(std::fs::read_to_string(dir.join("shaders/n_old.wgsl")).unwrap(), "old");
        let ron = std::fs::read_to_string(dir.join(PROJECT)).unwrap();
        assert!(!ron.contains("main_image"), "the code lives in shaders/, not project.ron");
        // read back, through the folder or its project.ron
        let (back, missing) = read(&dir).unwrap();
        assert!(missing.is_empty());
        assert_eq!(back.scenes[0].nodes[0].code.as_deref(), Some(velo_engine::TEMPLATE));
        assert_eq!(back.scenes[0].nodes[2].file.as_deref(), Some("n_old.wgsl"));
        assert_eq!(bundle(&dir.join(PROJECT)), Some(dir.clone()));
        // an unchanged file isn't rewritten (an outside editor would think it changed)
        let time = |f: &str| std::fs::metadata(dir.join(SHADERS).join(f)).unwrap().modified().unwrap();
        let before = time("tunnel.wgsl");
        std::thread::sleep(std::time::Duration::from_millis(20));
        write_bundle(&dir, &back).unwrap();
        assert_eq!(time("tunnel.wgsl"), before);
        // an outside save: seen once, then changed
        let mut seen = HashMap::new();
        assert!(changed_shaders(&dir, &back, &mut seen).is_empty(), "the first look is the baseline");
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(dir.join("shaders/tunnel.wgsl"), "edited").unwrap();
        let changed = changed_shaders(&dir, &back, &mut seen);
        assert_eq!(changed, [(scene, back.scenes[0].nodes[0].id.clone(), "edited".to_string())]);
        assert!(changed_shaders(&dir, &back, &mut seen).is_empty(), "once");
        // a missing file is reported; a name leaving shaders/ is never read
        std::fs::remove_file(dir.join("shaders/n_old.wgsl")).unwrap();
        let mut evil = back.clone();
        let node = &mut Arc::make_mut(&mut evil.scenes[0]).nodes[0];
        (node.file, node.code) = (Some("../project.ron".into()), None);
        write_ron(&dir.join(PROJECT), &evil).unwrap();
        let (opened, missing) = read(&dir).unwrap();
        assert_eq!(missing, ["../project.ron", "n_old.wgsl"]);
        assert_eq!(opened.scenes[0].nodes[0].code, None);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}
