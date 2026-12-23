//! The show check (docs/control.md §9): what would go wrong tonight, looked at before the doors
//! open, each thing with the button that sees to it.

use crate::*;
use crate::{files::missing_media, host::Target, live::Hearing, music::State, shell::silence_words};
use serde_json::{Value, json};
use std::path::Path;
use velo_core::Control;

/// How long what was found stands: the files are looked for on the disk.
const EVERY: Duration = Duration::from_millis(700);

/// The dialog, open or not.
#[derive(Default)]
pub struct Check {
    pub open: bool,
    /// Every scene is being tried: the dialog comes back after it.
    pub back: bool,
    found: Option<(Instant, Vec<Row>)>,
}

/// How a thing looked at stands; the worst come first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum How {
    /// It won't work tonight.
    Broken,
    /// Worth a look.
    Look,
    Fine,
}

/// What a row's button does.
#[derive(Clone, Debug, PartialEq)]
enum Fix {
    Command(&'static str),
    Files,
    /// That scene in the Studio.
    Scene(String),
    Timeline,
    Output(Target),
    Ffmpeg,
}

#[derive(Clone, Debug)]
struct Row {
    how: How,
    what: String,
    why: String,
    fix: Option<(String, Fix)>,
}

impl App {
    fn look_over(&self) -> Vec<Row> {
        let project = &self.session.project;
        let mut rows = Vec::new();
        let mut row = |how, what: String, why: String, fix: Option<(&str, Fix)>| rows.push(Row { how, what, why, fix: fix.map(|(label, fix)| (label.to_string(), fix)) });
        // the files
        let missing = missing_media(project);
        match missing.len() {
            0 => row(How::Fine, tr!("Every file is there").into(), String::new(), None),
            n => row(How::Broken, tr!("Files missing: {}", n), names(missing.iter().map(|m| file_name(m))), Some((tr!("Find them…"), Fix::Files))),
        }
        if let Some(music::Music { path, state: State::Failed(e), .. }) = &self.music
            && !missing.contains(path)
        {
            row(How::Broken, tr!("The timeline's music doesn't play: {}", file_name(path)), e.clone(), Some((tr!("Open"), Fix::Timeline)));
        }
        // the scenes: they build, and this computer keeps up with them
        if let Some(live) = &self.live {
            let broken = |s: &Scene| s.nodes.iter().any(|n| live.errors.contains_key(&n.id));
            for s in project.scenes.iter().filter(|s| broken(s)) {
                row(How::Broken, tr!("A shader of {} doesn't build", s.name), tr!("Its node shows black.").into(), Some((tr!("Open"), Fix::Scene(s.id.clone()))));
            }
        }
        let (costs, hz) = (&self.settings.scene_costs, self.output_hz());
        let untried = project.scenes.iter().filter(|s| !costs.contains_key(&s.id)).count();
        if untried > 0 {
            row(How::Look, tr!("Scenes never tried on this computer: {}", untried), tr!("Trying them builds each one and times it.").into(), Some((tr!("Try them all"), Fix::Command("app.measure"))));
        }
        let mut slow: Vec<&Arc<Scene>> = project.scenes.iter().filter(|s| costs.get(&s.id).is_some_and(|&ms| heavy(ms, hz))).collect();
        slow.sort_by(|a, b| costs[&b.id].total_cmp(&costs[&a.id]));
        if let Some(worst) = slow.first() {
            let why = tr!("{} takes {} ms a frame, of the {} there are at {} Hz.", worst.name, format!("{:.1}", costs[&worst.id]), format!("{:.1}", 1000.0 / hz), hz.round());
            row(How::Look, tr!("Heavy for this computer: {}", names(slow.iter().map(|s| s.name.clone()))), why, Some((tr!("Open"), Fix::Scene(worst.id.clone()))));
        } else if untried == 0 && !project.scenes.is_empty() {
            row(How::Fine, tr!("Every scene runs smoothly here").into(), String::new(), None);
        }
        // what it hears
        if let Some(live) = &self.live {
            let heard = live.audio.state().unwrap_or_default();
            match &heard.hearing {
                Hearing::Live => row(How::Fine, tr!("It hears {}", heard.name), String::new(), None),
                hearing => {
                    let [what, why] = silence_words(hearing);
                    let how = if matches!(hearing, Hearing::Failed(_)) { How::Broken } else { How::Look };
                    row(how, what.into(), why.into(), None);
                }
            }
            // where it goes
            let shared = live.shared.borrow();
            if shared.outputs.is_empty() {
                // (the last display is the projector: the first one is the computer's own)
                let fix = shared.displays.iter().skip(1).last().map(|d| (tr!("Open it"), Fix::Output(Target::Display(d.name.clone()))));
                let why = if fix.is_some() { tr!("The other display is free.") } else { tr!("No other display is connected.") };
                row(How::Look, tr!("The picture goes nowhere yet").into(), why.into(), fix);
            } else {
                row(How::Fine, tr!("Outputs open: {}", shared.outputs.len()), String::new(), None);
            }
            if live.blackout {
                row(How::Broken, tr!("The output is black").into(), tr!("Blackout is on.").into(), Some((tr!("Turn it off"), Fix::Command("stage.blackout"))));
            }
            if live.frozen {
                row(How::Broken, tr!("The output is frozen").into(), tr!("Freeze is on.").into(), Some((tr!("Turn it off"), Fix::Command("stage.freeze"))));
            }
        }
        // what it's played with
        let here = self.midi.ports();
        let mut ports: Vec<(&str, usize)> = Vec::new();
        for b in &project.bindings {
            if let Control::Midi { port: Some(port), .. } = &b.control {
                match ports.iter_mut().find(|p| p.0 == port) {
                    Some(p) => p.1 += 1,
                    None => ports.push((port, 1)),
                }
            }
        }
        for (port, count) in ports {
            match here.iter().any(|p| p == port) {
                true => row(How::Fine, tr!("{} is connected", port), String::new(), None),
                false => row(How::Broken, tr!("{} isn't connected", port), tr!("Controls that wait for it: {}", count), None),
            }
        }
        if !self.settings.osc.enabled && project.bindings.iter().any(|b| matches!(b.control, Control::Osc(_))) {
            row(How::Broken, tr!("OSC is off").into(), tr!("Controls of this show come over OSC.").into(), Some((tr!("Preferences"), Fix::Command("app.preferences"))));
        }
        if !project.lights.is_empty() {
            let open = Some((tr!("Open"), Fix::Command("stage.lights")));
            match self.lights_trouble() {
                _ if !self.settings.lights.send => row(How::Look, tr!("The lights are off").into(), tr!("The show has some, and Velo isn't sending to them.").into(), open),
                Some(why) => row(How::Broken, tr!("The lights aren't reached").into(), why, open),
                None => row(How::Fine, tr!("Lights: {}", project.lights.len()), String::new(), None),
            }
        }
        if velo_engine::record::ffmpeg().is_none() {
            row(How::Look, tr!("ffmpeg isn't here").into(), tr!("Without it there's no recording, no movie of the timeline.").into(), Some((tr!("Get it"), Fix::Ffmpeg)));
        }
        if self.dirty() {
            row(How::Look, tr!("The show isn't saved").into(), String::new(), Some((tr!("Save"), Fix::Command("app.save"))));
        }
        if crate::usage::on_battery() == Some(true) {
            row(How::Look, tr!("This computer runs on its battery").into(), tr!("Many slow their GPU down then, and it may not last the night: plug it in.").into(), None);
        }
        rows.sort_by_key(|r| r.how);
        rows
    }

    /// The check as an agent reads it.
    pub fn check_json(&self) -> Value {
        json!(self.look_over().iter().map(|r| json!({ "status": match r.how { How::Broken => "broken", How::Look => "look", How::Fine => "fine" }, "what": r.what, "why": r.why })).collect::<Vec<_>>())
    }

    /// The dialog, while it's open.
    pub fn check_dialog(&mut self, ctx: &egui::Context) {
        if !self.check.open {
            self.check.found = None;
            return;
        }
        let rows = match self.check.found.take() {
            Some((at, rows)) if at.elapsed() < EVERY => (at, rows),
            _ => (Instant::now(), self.look_over()),
        };
        ctx.request_repaint_after(EVERY);
        let t = self.theme.clone();
        let left = rows.1.iter().filter(|r| r.how != How::Fine).count();
        let title = if left == 0 { tr!("The show is ready").to_string() } else { tr!("Before the show: {} to look at", left) };
        let tall = ctx.content_rect().height() - 160.0;
        let mut fix = None;
        let ((), close) = kit::modal_flush(ctx, &t, "check", &title, 480.0, |ui| {
            egui::ScrollArea::vertical().max_height(tall).min_scrolled_height(tall).auto_shrink([false, true]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, row) in rows.1.iter().enumerate() {
                    if i > 0 {
                        kit::menu_line(ui, &t);
                    }
                    let (icon, color) = match row.how {
                        How::Broken => (icons::WARNING, t.error),
                        How::Look => (icons::WARNING, t.warn),
                        How::Fine => (icons::CHECK_CIRCLE, t.accent),
                    };
                    let margin = egui::Margin { left: 40, right: t.pad as i8 + 4, top: t.gap as i8 * 2, bottom: 0 };
                    let r = Frame::new().inner_margin(margin).show(ui, |ui| {
                        kit::setting(ui, &t, &row.what, &row.why, |ui| {
                            if let Some((label, does)) = &row.fix
                                && kit::action(ui, &t, kit::Variant::Secondary, None, label).clicked()
                            {
                                fix = Some(does.clone());
                            }
                        });
                    });
                    let r = r.response.rect;
                    kit::icon_at(ui.painter(), egui::pos2(r.left() + 20.0, r.top() + t.gap * 2.0 + t.control_h / 2.0), icon, 17.0, color);
                }
            });
        });
        self.check.found = Some(rows);
        self.check.open = !close;
        if let Some(fix) = fix {
            self.check.found = None;
            match fix {
                Fix::Command("app.save") => self.command("app.save"),
                Fix::Files => self.find_missing_dialog(),
                Fix::Output(to) => {
                    if let Some(live) = &self.live {
                        live.shared.borrow_mut().requests.push(host::Request::Open(to));
                    }
                }
                Fix::Command(id @ ("stage.blackout" | "stage.freeze")) => self.command(id),
                Fix::Command(id) => {
                    (self.check.open, self.check.back) = (false, id == "app.measure");
                    self.command(id);
                }
                Fix::Scene(id) => {
                    self.check.open = false;
                    self.workspace = Workspace::Studio;
                    self.run("scene.select", json!({ "scene": id }));
                }
                Fix::Timeline => (self.check.open, self.workspace) = (false, Workspace::Timeline),
                Fix::Ffmpeg => {
                    self.check.open = false;
                    self.offer_ffmpeg(|app| app.check.open = true);
                }
            }
        }
    }
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// The first few of them, and how many more there are.
fn names(all: impl Iterator<Item = String>) -> String {
    let all: Vec<String> = all.collect();
    let said = all[..all.len().min(3)].join(", ");
    if all.len() > 3 { format!("{said} +{}", all.len() - 3) } else { said }
}
