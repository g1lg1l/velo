//! A workspace is a tree of splits. Hidden leaves stay in the tree so that
//! toggling panels or focus mode always restores the same neighbors and sizes.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use eframe::egui::{self, CursorIcon, DragAndDrop, Id, LayerId, Order, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, vec2};
use serde::{Deserialize, Serialize};

use crate::{App, MACROS_H, Panels, Split, Theme, Workspace, icons, kit};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dock {
    Left,
    Right,
    Bottom,
    Top,
}

/// A position relative to the canvas in Studio, and to the output in Chat.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatDocks {
    pub studio: Dock,
    pub chat: Dock,
}

impl Default for ChatDocks {
    fn default() -> Self {
        Self { studio: Dock::Right, chat: Dock::Left }
    }
}

impl Dock {
    pub(crate) fn angle(self) -> f32 {
        match self {
            Self::Left => 0.0,
            Self::Right => std::f32::consts::PI,
            Self::Top => std::f32::consts::FRAC_PI_2,
            Self::Bottom => -std::f32::consts::FRAC_PI_2,
        }
    }

    pub(crate) fn picker(self, ui: &mut Ui, t: &Theme) -> Option<Self> {
        let mut choice = None;
        let r = kit::icon_button_turned(ui, t, icons::SIDEBAR_SIMPLE, self.angle(), tr!("Chat position"), false);
        kit::menu(t, &r).show(|ui| {
            ui.visuals_mut().selection.bg_fill = Theme::mix(t.bg_card, t.fg_text, 0.12);
            kit::menu_title(ui, t, tr!("Chat position"));
            for (dock, name) in [(Self::Left, tr!("Left")), (Self::Right, tr!("Right")), (Self::Top, tr!("Top")), (Self::Bottom, tr!("Bottom"))] {
                if kit::menu_icon_row(ui, icons::SIDEBAR_SIMPLE, dock.angle(), name, self == dock).clicked() {
                    choice = Some(dock);
                    ui.close();
                }
            }
        });
        choice
    }
}

impl Dock {
    fn side(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Top => Self::Bottom,
            Self::Bottom => Self::Top,
        }
    }

    pub(crate) fn caret(self) -> &'static str {
        match self {
            Self::Left => icons::CARET_LEFT,
            Self::Right => icons::CARET_RIGHT,
            Self::Top => icons::CARET_UP,
            Self::Bottom => icons::CARET_DOWN,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) enum Pane {
    Canvas,
    Scenes,
    Inspector,
    Deck,
    Chat,
    Output,
}

impl Pane {
    pub(crate) fn handle(self, ui: &Ui, rect: Rect) {
        let handle = ui.interact(rect, ui.scope_id().with(("dock handle", self)), Sense::click_and_drag());
        handle.dnd_set_drag_payload(self);
        handle.on_hover_cursor(CursorIcon::Grab);
    }

    fn minimum(self) -> Vec2 {
        match self {
            Self::Canvas => vec2(192.0, 164.0),
            Self::Scenes => vec2(190.0, 126.0),
            Self::Inspector => vec2(228.0, 180.0),
            Self::Deck => vec2(266.0, 140.0),
            Self::Chat => vec2(280.0, 204.0),
            Self::Output => vec2(228.0, 156.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Tree {
    Leaf(Pane),
    Split { edge: Dock, points: f32, branch: Box<Tree>, rest: Box<Tree> },
}

use Tree::{Leaf, Split as Fork};

#[derive(Clone, Copy, Debug)]
enum Target {
    Edge(Dock),
    Beside(Pane, Dock),
    Swap(Pane),
}

impl Tree {
    fn with(self, panel: Pane, edge: Dock, points: f32) -> Self {
        Fork { edge, points, branch: Box::new(Leaf(panel)), rest: Box::new(self) }
    }

    fn standard(chat: bool, side: Dock) -> Self {
        if chat {
            let pair = if side.side() { Leaf(Pane::Chat).with(Pane::Output, side.opposite(), 0.0) } else { Leaf(Pane::Output).with(Pane::Chat, side, 0.0) };
            pair.with(Pane::Scenes, Dock::Left, 0.0)
        } else {
            let center = Leaf(Pane::Canvas).with(Pane::Inspector, Dock::Right, 0.0).with(Pane::Scenes, Dock::Left, 0.0);
            if side.side() { center.with(Pane::Chat, side, 0.0).with(Pane::Deck, Dock::Bottom, 0.0) } else { center.with(Pane::Deck, Dock::Bottom, 0.0).with(Pane::Chat, side, 0.0) }
        }
    }

    fn position(&self, pane: Pane) -> Option<Dock> {
        match self {
            Leaf(_) => None,
            Fork { edge, branch, rest, .. } => {
                if **branch == Leaf(pane) {
                    Some(*edge)
                } else if **rest == Leaf(pane) {
                    Some(edge.opposite())
                } else {
                    branch.position(pane).or_else(|| rest.position(pane))
                }
            }
        }
    }

    fn contains(&self, pane: Pane) -> bool {
        match self {
            Leaf(p) => *p == pane,
            Fork { branch, rest, .. } => branch.contains(pane) || rest.contains(pane),
        }
    }

    /// The Chat position control describes the split with the monitor even
    /// when the scenes share one side of it.
    fn chat_side(&self) -> Dock {
        if let Fork { edge, branch, rest, .. } = self {
            return match (branch.contains(Pane::Chat), branch.contains(Pane::Output)) {
                (true, false) => *edge,
                (false, true) => edge.opposite(),
                (true, true) => branch.chat_side(),
                (false, false) => rest.chat_side(),
            };
        }
        Dock::Left
    }

    fn remove(&mut self, pane: Pane) {
        if let Fork { branch, rest, .. } = self {
            if **branch == Leaf(pane) {
                *self = (**rest).clone();
            } else if **rest == Leaf(pane) {
                *self = (**branch).clone();
            } else {
                branch.remove(pane);
                rest.remove(pane);
            }
        }
    }

    fn insert(&mut self, pane: Pane, target: Target) {
        match (self, target) {
            (tree, Target::Edge(edge)) => *tree = tree.clone().with(pane, edge, 0.0),
            (Leaf(p), Target::Swap(other)) => {
                if *p == pane {
                    *p = other;
                } else if *p == other {
                    *p = pane;
                }
            }
            (tree @ Leaf(_), Target::Beside(other, edge)) if *tree == Leaf(other) => *tree = Leaf(other).with(pane, edge, 0.0),
            (Fork { branch, rest, .. }, _) => {
                branch.insert(pane, target);
                rest.insert(pane, target);
            }
            _ => {}
        }
    }

    fn moved(&self, pane: Pane, target: Target) -> Self {
        let mut tree = self.clone();
        if !matches!(target, Target::Swap(_)) {
            tree.remove(pane);
        }
        tree.insert(pane, target);
        tree
    }

    fn minimum(&self, visible: &Visibility) -> Vec2 {
        match self {
            Leaf(p) => {
                if visible.has(*p) {
                    p.minimum()
                } else {
                    Vec2::ZERO
                }
            }
            Fork { branch, rest, edge, .. } => {
                let (a, b) = (branch.minimum(visible), rest.minimum(visible));
                let mut min = a.max(b);
                let axis = usize::from(!edge.side());
                min[axis] = a[axis] + b[axis];
                min
            }
        }
    }

    fn place(&self, rect: Rect, view: &Visibility, plan: &mut Plan, key: u8) {
        let Fork { branch, rest, edge, points } = self else {
            if let Leaf(p) = self
                && view.has(*p)
            {
                plan.panes.push((*p, rect));
            }
            return;
        };
        let axis = usize::from(!edge.side());
        let (min, reserve) = (branch.minimum(view)[axis], rest.minimum(view)[axis]);
        if min == 0.0 {
            rest.place(rect, view, plan, key * 2 + 1);
            return;
        }
        if reserve == 0.0 {
            branch.place(rect, view, plan, key * 2);
            return;
        }
        let length = (rect.size()[axis] - 1.0).max(0.0);
        let desired = if *points > 0.0 {
            *points
        } else {
            match (&**branch, edge.side()) {
                (Leaf(Pane::Scenes), true) if view.chat => (view.width * 0.17).min(340.0),
                (Leaf(Pane::Scenes), true) => 228.0,
                (Leaf(Pane::Inspector), true) => 268.0,
                (Leaf(Pane::Chat), true) if view.chat => length * 0.66,
                (Leaf(Pane::Chat), true) => 340.0,
                (Leaf(Pane::Output), true) => view.width * 0.29,
                (Leaf(Pane::Deck), false) => view.deck_height,
                (Leaf(Pane::Deck), true) => 320.0,
                (Leaf(Pane::Chat), false) => 320.0_f32.min(length * 0.55),
                (Leaf(Pane::Output), false) => length * 0.55,
                (Leaf(Pane::Scenes), false) => 204.0,
                (Leaf(Pane::Inspector), false) => 290.0,
                _ => length * 0.5,
            }
        };
        let size = if min + reserve > length { length * min / (min + reserve) } else { desired.clamp(min, length - reserve) }.round();
        let mut a = rect;
        let mut b = rect;
        let first = matches!(edge, Dock::Left | Dock::Top);
        if first {
            a.max[axis] = rect.min[axis] + size;
            b.min[axis] = a.max[axis] + 1.0;
        } else {
            a.min[axis] = rect.max[axis] - size;
            b.max[axis] = a.min[axis] - 1.0;
        }
        let mut line = rect;
        line.min[axis] = if first { a.max[axis] } else { b.max[axis] };
        line.max[axis] = line.min[axis] + 1.0;
        plan.dividers.push(Divider { key, line, edge: *edge, origin: if first { rect.min[axis] } else { rect.max[axis] }, min, max: length - reserve });
        branch.place(a, view, plan, key * 2);
        rest.place(b, view, plan, key * 2 + 1);
    }

    fn resize(&mut self, key: u8, id: u8, size: f32) {
        if let Fork { points, branch, rest, .. } = self {
            if key == id {
                *points = size;
            } else {
                branch.resize(key * 2, id, size);
                rest.resize(key * 2 + 1, id, size);
            }
        }
    }
}

struct Visibility {
    chat: bool,
    panels: Panels,
    width: f32,
    deck_height: f32,
}

impl Visibility {
    fn has(&self, pane: Pane) -> bool {
        match pane {
            Pane::Canvas => !self.chat,
            Pane::Output => self.chat,
            Pane::Chat => self.chat || self.panels.chat,
            Pane::Scenes => self.panels.scenes,
            Pane::Inspector => !self.chat && self.panels.inspector,
            Pane::Deck => !self.chat && self.panels.sources,
        }
    }
}

struct Divider {
    key: u8,
    line: Rect,
    edge: Dock,
    origin: f32,
    min: f32,
    max: f32,
}

#[derive(Default)]
struct Plan {
    panes: Vec<(Pane, Rect)>,
    dividers: Vec<Divider>,
}

impl Plan {
    fn new(tree: &Tree, area: Rect, view: &Visibility) -> Self {
        let mut plan = Self::default();
        tree.place(area, view, &mut plan, 1);
        plan
    }

    fn rect(&self, pane: Pane) -> Option<Rect> {
        self.panes.iter().find(|(p, _)| *p == pane).map(|(_, r)| *r)
    }
}

/// Geometry and visibility are local preferences, never part of a show or its undo history.
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Trees {
    studio: Option<Tree>,
    chat: Option<Tree>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    trees: Trees,
    panels: Panels,
    chat_docks: ChatDocks,
    chat_scenes_hidden: bool,
    inspector_floating: bool,
    split: Split,
    split_share: f32,
    hide_preview: bool,
    preview_background: bool,
    scenes_compact: bool,
    deck_modulations: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Layouts {
    default: Option<Saved>,
    projects: HashMap<PathBuf, Saved>,
}

fn project_key(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}

impl App {
    pub(crate) fn remember_layout(&mut self) {
        let s = &mut self.settings;
        let saved = Saved {
            trees: s.trees.clone(),
            panels: s.panels_before_focus.filter(|_| s.panels == Panels::NONE).unwrap_or(s.panels),
            chat_docks: s.chat_docks,
            chat_scenes_hidden: self.chat.scenes_hidden,
            inspector_floating: s.inspector_floating,
            split: s.split,
            split_share: s.split_share,
            hide_preview: s.hide_preview,
            preview_background: s.preview_background,
            scenes_compact: s.scenes_compact,
            deck_modulations: s.deck_modulations,
        };
        if let Some(path) = &self.file {
            s.layouts.projects.insert(project_key(path), saved);
        } else {
            s.layouts.default = Some(saved);
        }
    }

    pub(crate) fn restore_layout(&mut self, path: Option<&Path>) {
        let layouts = &self.settings.layouts;
        if let Some(saved) = path.and_then(|p| layouts.projects.get(&project_key(p))).or(layouts.default.as_ref()).cloned() {
            self.apply_layout(saved);
        }
    }

    pub(crate) fn reset_layout(&mut self) {
        self.apply_layout(Saved::default());
    }

    fn apply_layout(&mut self, saved: Saved) {
        let s = &mut self.settings;
        s.trees = saved.trees;
        s.panels = saved.panels;
        s.panels_before_focus = None;
        s.chat_docks = saved.chat_docks;
        self.chat.scenes_hidden = saved.chat_scenes_hidden;
        s.inspector_floating = saved.inspector_floating;
        s.split = saved.split;
        s.split_share = saved.split_share;
        s.hide_preview = saved.hide_preview;
        s.preview_background = saved.preview_background;
        s.scenes_compact = saved.scenes_compact;
        s.deck_modulations = saved.deck_modulations;
    }

    fn current_tree(&self) -> Tree {
        let s = &self.settings;
        if self.workspace == Workspace::Chat { s.trees.chat.clone().unwrap_or_else(|| Tree::standard(true, s.chat_docks.chat)) } else { s.trees.studio.clone().unwrap_or_else(|| Tree::standard(false, s.chat_docks.studio)) }
    }

    pub(crate) fn dock_edge(&self, pane: Pane) -> Dock {
        if pane == Pane::Chat {
            return if self.workspace == Workspace::Chat { self.settings.chat_docks.chat } else { self.settings.chat_docks.studio };
        }
        self.current_tree().position(pane).unwrap_or(Dock::Left)
    }

    pub(crate) fn dock_chat(&mut self, edge: Dock) {
        let target = if self.workspace == Workspace::Chat { Target::Beside(Pane::Output, edge) } else { Target::Edge(edge) };
        let tree = self.current_tree().moved(Pane::Chat, target);
        self.set_tree(tree);
    }

    fn set_tree(&mut self, tree: Tree) {
        if self.workspace == Workspace::Chat {
            self.settings.chat_docks.chat = tree.chat_side();
            self.settings.trees.chat = Some(tree);
        } else {
            self.settings.chat_docks.studio = tree.position(Pane::Chat).unwrap_or(Dock::Right);
            self.settings.trees.studio = Some(tree);
        }
    }

    pub(crate) fn inspector_inside_split(&self) -> bool {
        self.settings.split != Split::Off && self.settings.trees.studio.is_none() && !self.settings.inspector_floating && self.settings.panels.inspector
    }

    pub(crate) fn dock_ui(&mut self, ui: &mut Ui, t: &Theme) {
        let area = ui.available_rect_before_wrap();
        let chat = self.workspace == Workspace::Chat;
        let mut panels = self.settings.panels;
        if chat {
            panels.scenes = !self.chat.scenes_hidden && area.width() >= 820.0;
        }
        panels.inspector &= !self.settings.inspector_floating;
        let view = Visibility { chat, panels, width: area.width(), deck_height: t.control_h + MACROS_H + t.text_xs + 4.0 + 2.0 * t.pad };
        let mut visible = Visibility { ..view };
        visible.panels.inspector &= !self.inspector_inside_split();
        let mut tree = self.current_tree();
        let plan = Plan::new(&tree, area, &visible);
        for &(pane, rect) in &plan.panes {
            let mut child = ui.new_child(egui::UiBuilder::new().id_salt(("panel", chat, pane)).max_rect(rect));
            child.set_clip_rect(rect.intersect(ui.clip_rect()));
            if pane == Pane::Canvas {
                self.center(&mut child);
                continue;
            }
            child.painter().rect_filled(rect, 0, if pane == Pane::Output { t.bg_base } else { t.bg_panel });
            kit::docked(&mut child, |ui| match pane {
                Pane::Scenes => self.scenes_rail(ui),
                Pane::Inspector => self.inspector(ui),
                Pane::Chat => self.chat_panel(ui),
                Pane::Deck => self.deck(ui),
                Pane::Output => self.chat_monitor(ui, t),
                Pane::Canvas => unreachable!(),
            });
        }
        for d in &plan.dividers {
            if let Some(size) = d.resize(ui, t, chat) {
                tree.resize(1, d.key, size);
                self.set_tree(tree.clone());
                ui.ctx().request_repaint();
            }
        }
        if let Some(pane) = DragAndDrop::payload::<Pane>(ui.ctx()).as_deref().copied()
            && let Some(p) = ui.input(|i| i.pointer.hover_pos())
            && (plan.rect(pane).is_some() || pane == Pane::Inspector && self.inspector_inside_split())
        {
            let target = plan.target(area, p, pane);
            let dropped = target.map(|target| tree.moved(pane, target));
            if ui.input(|i| i.pointer.primary_released()) {
                if let Some(tree) = dropped {
                    self.set_tree(tree);
                    ui.ctx().request_repaint();
                }
            } else {
                let preview = dropped.and_then(|tree| Plan::new(&tree, area, &view).rect(pane));
                paint_targets(ui, t, area, target, preview);
            }
        }
    }
}

impl Divider {
    fn resize(&self, ui: &mut Ui, t: &Theme, chat: bool) -> Option<f32> {
        let axis = usize::from(!self.edge.side());
        let mut hit = self.line;
        hit.min[axis] -= 3.0;
        hit.max[axis] += 3.0;
        let id = ui.scope_id().with(("dock divider", chat, self.key));
        let cursor = if self.edge.side() { CursorIcon::ResizeHorizontal } else { CursorIcon::ResizeVertical };
        let r = ui.interact(hit, id, Sense::click_and_drag()).on_hover_cursor(cursor);
        let hot = r.hovered() || r.dragged();
        ui.painter().rect_filled(self.line, 0, if hot { t.fg_muted } else { t.line });
        if r.double_clicked() {
            return Some(0.0);
        }
        if r.dragged() && self.max >= self.min {
            return r.interact_pointer_pos().map(|pos| (pos[axis] - self.origin).abs().clamp(self.min, self.max));
        }
        None
    }
}

impl Plan {
    /// Outer edges span the workspace. Inside, the nearest edge of a pane
    /// splits just that pane, and its middle exchanges the two positions.
    fn target(&self, area: Rect, p: Pos2, moving: Pane) -> Option<Target> {
        if !area.contains(p) {
            return None;
        }
        let nearest = |r: Rect| {
            let distances = [(Dock::Left, p.x - r.left()), (Dock::Right, r.right() - p.x), (Dock::Top, p.y - r.top()), (Dock::Bottom, r.bottom() - p.y)];
            distances.into_iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap()
        };
        let (edge, distance) = nearest(area);
        if distance <= 74.0 {
            return Some(Target::Edge(edge));
        }
        let &(other, rect) = self.panes.iter().find(|(pane, rect)| rect.contains(p) && *pane != moving)?;
        let (edge, distance) = nearest(rect);
        let span = if edge.side() { rect.width() } else { rect.height() };
        if distance <= (span * 0.30).min(130.0) {
            Some(Target::Beside(other, edge))
        } else if other != Pane::Canvas {
            Some(Target::Swap(other))
        } else {
            None
        }
    }
}

fn paint_targets(ui: &Ui, t: &Theme, area: Rect, target: Option<Target>, preview: Option<Rect>) {
    let ctx = ui.ctx();
    ctx.set_cursor_icon(CursorIcon::Grabbing);
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, Id::unique("dock preview")));
    let blue = t.lit(if t.dark { egui::Color32::from_rgb(103, 180, 255) } else { egui::Color32::from_rgb(15, 92, 175) });
    if let Some(rect) = preview {
        painter.rect(rect.shrink(4.0), t.radius_md, blue.gamma_multiply(0.16), Stroke::new(1.5, blue), StrokeKind::Inside);
    }
    let badge = |center, name: &str, icon, angle, selected| {
        let ink = if selected { blue } else { t.fg_text };
        let text = painter.layout_no_wrap(name.into(), t.body(), ink);
        let rect = Rect::from_center_size(center, vec2(text.size().x + 48.0, 34.0));
        let stroke = if selected { blue } else { Theme::mix(t.bg_card, t.fg_text, 0.24) };
        painter.rect(rect, t.radius_md, t.bg_card, Stroke::new(1.0, stroke), StrokeKind::Inside);
        kit::icon_turned(&painter, rect.left_center() + vec2(19.0, 0.0), icon, 17.0, ink, angle);
        painter.galley(rect.left_center() + vec2(35.0, -text.size().y * 0.5), text, ink);
    };
    for (edge, center, name) in [
        (Dock::Left, area.left_center() + vec2(70.0, 0.0), tr!("Left")),
        (Dock::Right, area.right_center() - vec2(70.0, 0.0), tr!("Right")),
        (Dock::Top, area.center_top() + vec2(0.0, 32.0), tr!("Top")),
        (Dock::Bottom, area.center_bottom() - vec2(0.0, 32.0), tr!("Bottom")),
    ] {
        badge(center, name, icons::SIDEBAR_SIMPLE, edge.angle(), matches!(target, Some(Target::Edge(e)) if e == edge));
    }
    if let (Some(Target::Swap(_)), Some(rect)) = (target, preview) {
        badge(rect.center(), tr!("Swap panels"), icons::ARROWS_LEFT_RIGHT, 0.0, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Settings, files};

    #[test]
    fn panel_layout_per_project_survives_reopen_and_restart() {
        let dir = std::env::temp_dir().join(format!("velo-layout-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.velo");
        let b = dir.join("b.velo");
        let mut app = App::for_tests();
        for path in [&a, &b] {
            files::write_ron(path, &app.session.project).unwrap();
        }
        app.request(files::Pending::Open(a.clone()));
        let mut tree = app.current_tree().moved(Pane::Scenes, Target::Beside(Pane::Inspector, Dock::Bottom));
        tree.resize(1, 1, 179.0);
        app.set_tree(tree.clone());
        app.settings.panels.chat = true;
        app.switch_workspace(Workspace::Chat);
        app.chat.scenes_hidden = true;
        app.dock_chat(Dock::Top);
        assert!(!app.dirty());
        app.request(files::Pending::Open(b.clone()));
        assert!(!app.settings.panels.chat && !app.chat.scenes_hidden);
        app.dock_chat(Dock::Left);
        let b_tree = app.current_tree();
        app.request(files::Pending::Open(a.clone()));
        assert!(app.settings.panels.chat && app.chat.scenes_hidden);
        assert_eq!(app.current_tree(), tree);
        app.remember_layout();
        let settings: Settings = ron::from_str(&ron::to_string(&app.settings).unwrap()).unwrap();
        let mut fresh = App::base(settings, app.theme.clone(), crate::midi::Midi::default, None);
        fresh.request(files::Pending::Open(b));
        assert_eq!(fresh.current_tree(), b_tree);
        fresh.request(files::Pending::Open(a));
        assert_eq!(fresh.current_tree(), tree);
        fresh.switch_workspace(Workspace::Chat);
        assert_eq!(fresh.dock_edge(Pane::Chat), Dock::Top);
        fresh.reset_layout();
        assert_eq!(fresh.dock_edge(Pane::Chat), Dock::Left);
        assert!(!fresh.chat.scenes_hidden);
    }
}
