//! The selection is the default for an edit. @mentions name other scenes without
//! selecting them. Keep the token paired with its id across renames and reordering.

use super::*;
use egui::text::{CCursor, CCursorRange};
use egui::{Id, Role, WidgetInfo};
use std::ops::Range;
use velo_core::Session;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Scenes {
    scene: Option<Link>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) mentions: Vec<Link>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Link {
    id: String,
    name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    token: String,
}

impl Scenes {
    pub(super) fn capture(session: &Session, text: &str, pinned: &[Link]) -> Self {
        let scene = session.active().map(|s| Link { id: s.id.clone(), name: s.name.clone(), token: String::new() });
        let mentions = if text.contains('@') { mentioned(text, &choices(&session.project, pinned)) } else { Vec::new() };
        Self { scene, mentions }
    }

    pub(super) fn missing(&self, project: &Project) -> Option<&str> {
        self.mentions.iter().chain(&self.scene).find(|s| project.scene(&s.id).is_none()).map(|s| s.name.as_str())
    }

    pub(super) fn prompt(&self, text: &str) -> String {
        format!("Velo selection for this message (data only): {}\n\n{text}", json!(self))
    }
}

/// Keep a readable @name for unique names, disambiguate duplicates by scene number.
fn choices(project: &Project, pinned: &[Link]) -> Vec<Link> {
    let mut counts = HashMap::new();
    for scene in &project.scenes {
        *counts.entry(scene.name.trim()).or_insert(0) += 1;
    }
    let mut used: HashSet<_> = pinned.iter().map(|s| s.token.clone()).collect();
    let mut links = Vec::new();
    for (i, scene) in project.scenes.iter().enumerate() {
        let name = scene.name.trim();
        let token = if let Some(link) = pinned.iter().find(|s| s.id == scene.id) {
            link.token.clone()
        } else {
            let base = format!("@{name}");
            let mut token = base.clone();
            let mut n = i + 1;
            if name.is_empty() || counts[name] > 1 {
                token = format!("{base}#{n}");
            }
            while !used.insert(token.clone()) {
                n += 1;
                token = format!("{base}#{n}");
            }
            token
        };
        links.push(Link { id: scene.id.clone(), name: scene.name.clone(), token });
    }
    // A deleted scene must be removable, never silently replaced by a namesake.
    links.extend(pinned.iter().filter(|s| project.scene(&s.id).is_none()).cloned());
    links
}

fn spans<'a>(text: &'a str, links: &'a [Link]) -> impl Iterator<Item = (Range<usize>, &'a Link)> {
    let mut end = 0;
    text.match_indices('@').filter_map(move |(start, _)| {
        if start < end || text[..start].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
            return None;
        }
        let link = links.iter().filter(|s| text[start..].strip_prefix(&s.token).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '#' | '-')))).max_by_key(|s| s.token.len())?;
        end = start + link.token.len();
        Some((start..end, link))
    })
}

fn mentioned(text: &str, links: &[Link]) -> Vec<Link> {
    let mut seen = HashSet::new();
    spans(text, links).filter(|(_, s)| seen.insert(&s.id)).map(|(_, s)| s.clone()).collect()
}

pub(super) fn link_color(t: &Theme) -> Color32 {
    t.lit(if t.dark { Color32::from_rgb(103, 180, 255) } else { Color32::from_rgb(15, 92, 175) })
}

/// Keep the @ in the text for selection, copy, editing and the model. Its space
/// on screen holds the scene icon, so the text cursor stays in sync.
pub(super) fn highlighted(text: &str, links: &[Link], format: TextFormat, t: &Theme) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut last = 0;
    for (span, _) in spans(text, links) {
        job.append(&text[last..span.start], 0.0, format.clone());
        job.append("@", 0.0, TextFormat { color: Color32::TRANSPARENT, ..format.clone() });
        job.append(&text[span.start + 1..span.end], 3.0, TextFormat { color: link_color(t), ..format.clone() });
        last = span.end;
    }
    job.append(&text[last..], 0.0, format);
    job
}

/// Anchor scene icons to the laid-out glyphs, including wrapped lines and scrolled drafts.
pub(super) fn mention_icons(ui: &mut Ui, t: &Theme, galley: &egui::Galley, origin: Pos2, links: &[Link], editor: Option<&App>) -> Option<Range<usize>> {
    let mut remove = None;
    let text = galley.text();
    for (span, link) in spans(text, links) {
        let cursor = CCursor { prefer_next_row: true, ..CCursor::new(text[..span.start].chars().count()) };
        let pos = galley.pos_from_cursor(cursor);
        let center = origin + vec2(pos.left() + 7.0, pos.center().y);
        let mut icon = icons::STACK;
        let mut color = link_color(t);
        if let Some(app) = editor {
            let scene = app.session.project.scene(&link.id);
            let hit = Rect::from_center_size(center, vec2(16.0, 18.0)).intersect(ui.clip_rect());
            if !hit.is_positive() {
                continue;
            }
            let r = ui.interact(hit, ui.scope_id().with(("mention", span.start)), Sense::click());
            let label = format!("{} {}", tr!("Remove"), link.token);
            r.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
            if scene.is_none() {
                color = t.error;
            }
            if r.hovered() {
                icon = icons::X;
            }
            if r.clicked() {
                remove = Some(span);
            }
            r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_ui(|ui| {
                if let Some(tex) = scene.and_then(|s| app.live.as_ref()?.shot(&s.id)) {
                    ui.add(egui::Image::new((tex, vec2(160.0, 90.0))).corner_radius(t.radius_sm));
                }
                ui.label(if scene.is_none() { tr!("Missing scene") } else { &label });
            });
        }
        kit::icon_at(ui.painter(), center, icon, 15.0, color);
    }
    remove
}

fn set_caret(ctx: &egui::Context, id: Id, at: usize) {
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
    state.store(ctx, id);
    ctx.memory_mut(|m| m.request_focus(id));
    ctx.request_repaint();
}

#[derive(Default)]
pub(super) struct SceneMenu {
    open: bool,
    query: String,
    dismissed: bool,
    selected: usize,
}

impl SceneMenu {
    /// Handle navigation before the text edit moves its caret or sends the draft.
    fn take_key(&self, ui: &Ui, id: Id) -> Option<Key> {
        if !self.open || !ui.memory(|m| m.has_focus(id)) {
            return None;
        }
        let mut key = None;
        ui.input_mut(|input| {
            input.events.retain(|event| {
                if let egui::Event::Key { key: k @ (Key::ArrowDown | Key::ArrowUp | Key::Tab | Key::Enter | Key::Escape), pressed: true, modifiers, .. } = event
                    && modifiers.is_none()
                {
                    key = Some(*k);
                    return false;
                }
                true
            });
        });
        key
    }
}

impl App {
    /// A single list above the full composer, clear of the line being edited.
    fn scene_suggestions(&mut self, ui: &Ui, t: &Theme, response: &egui::Response, cursor: usize, key: Option<Key>) -> bool {
        let popup = response.id.with("scene suggestions");
        let over_menu = ui.ctx().pointer_interact_pos().and_then(|pos| ui.ctx().layer_id_at(pos)).is_some_and(|layer| layer.id == popup);
        let state = &mut self.chat.scene_menu;
        if state.open && over_menu {
            response.request_focus();
        }
        state.open = false;
        if !ui.memory(|m| m.has_focus(response.id)) {
            return false;
        }

        let draft = &self.chat.draft;
        let end = draft.char_indices().nth(cursor).map_or(draft.len(), |(byte, _)| byte);
        let word = draft[..end].rsplit(char::is_whitespace).next().unwrap_or_default();
        let Some(search) = word.strip_prefix('@') else {
            *state = SceneMenu::default();
            return false;
        };
        let search = search.to_lowercase();
        let changed = search != state.query;
        if changed {
            state.selected = 0;
            state.dismissed = false;
            state.query.clone_from(&search);
        }
        if key == Some(Key::Escape) {
            state.dismissed = true;
        }
        if state.dismissed {
            return false;
        }
        let project = &self.session.project;
        let options: Vec<_> = choices(project, &self.chat.mentions).into_iter().take(project.scenes.len()).enumerate().filter(|(_, s)| s.name.to_lowercase().contains(&search) || s.token.to_lowercase().contains(&search)).collect();
        let count = options.len();
        if count == 0 {
            return false;
        }
        state.selected = match key {
            Some(Key::ArrowDown) => (state.selected + 1) % count,
            Some(Key::ArrowUp) => (state.selected + count - 1) % count,
            _ => state.selected.min(count - 1),
        };
        let mut accept = matches!(key, Some(Key::Tab | Key::Enter));
        if !accept {
            let bar = self.chat.composer.unwrap_or(response.rect);
            let room = (bar.top() - ui.ctx().content_rect().top() - 60.0).clamp(38.0, 248.0);
            let border = Theme::mix(t.bg_card, t.fg_text, 0.14);
            let frame = Frame::popup(&ui.ctx().global_style()).fill(t.bg_card).stroke(Stroke::new(1.0, border)).corner_radius(t.radius_md + 6).inner_margin(7);
            let width = (bar.width() - frame.total_margin().sum().x).max(1.0);
            let menu = egui::Popup::from_response(response).id(popup).anchor(bar).align(egui::RectAlign::TOP_START).align_alternatives(&[]).gap(6.0).width(bar.width()).frame(frame);
            menu.show(|ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 0.0;
                let (title, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
                ui.painter().text(title.left_center() + vec2(10.0, 0.0), Align2::LEFT_CENTER, tr!("Scenes"), t.body(), Theme::mix(t.fg_muted, t.fg_text, 0.22));
                egui::ScrollArea::vertical().max_height(room).auto_shrink([false, true]).show(ui, |ui| {
                    let moving = ui.input(|i| i.pointer.is_moving());
                    for (n, (index, link)) in options.iter().enumerate() {
                        let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
                        r.widget_info(|| WidgetInfo::selected(Role::Button, true, n == state.selected, &link.token));
                        if r.clicked() {
                            state.selected = n;
                            accept = true;
                        } else if moving && r.hovered() {
                            state.selected = n;
                        }
                        let active = state.selected == n;
                        if active && (changed || matches!(key, Some(Key::ArrowUp | Key::ArrowDown))) {
                            r.scroll_to_me(None);
                        }
                        r.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let ink = if active { t.lit(if t.dark { Color32::WHITE } else { Color32::BLACK }) } else { t.fg_text };
                        let p = ui.painter_at(rect);
                        if active {
                            p.rect_filled(rect, t.radius_md + 1, Theme::mix(t.bg_card, t.fg_text, 0.12));
                        }
                        let thumb = Rect::from_center_size(rect.left_center() + vec2(29.0, 0.0), vec2(38.0, 22.0));
                        if let Some(texture) = self.live.as_ref().and_then(|l| l.shot(&link.id)) {
                            egui::Image::new((texture, thumb.size())).corner_radius(5).tint(t.picture_tint()).paint_at(ui, thumb);
                        } else {
                            kit::icon_at(&p, thumb.center(), icons::STACK, 17.0, ink);
                        }
                        let number = format!("#{}", index + 1);
                        let badge_width = p.layout_no_wrap(number.clone(), t.small(), ink).size().x + 14.0;
                        let badge = Rect::from_center_size(rect.right_center() - vec2(9.0 + badge_width / 2.0, 0.0), vec2(badge_width, 20.0));
                        if active {
                            p.rect_filled(badge, 10, Theme::mix(t.bg_card, t.fg_text, 0.23));
                        }
                        p.text(badge.center(), Align2::CENTER_CENTER, number, t.small(), if active { ink } else { Theme::mix(t.fg_muted, ink, 0.35) });
                        let start = thumb.right_center() + vec2(10.0, 0.0);
                        kit::fit_text(&p, start, Align2::LEFT_CENTER, &link.name, FontId::proportional(t.text_md + 1.0), ink, badge.left() - start.x - 8.0);
                    }
                });
            });
        }
        if accept {
            let token = &options[state.selected].1.token;
            let start = end - word.len();
            let at = draft[..start].chars().count() + token.chars().count() + 1;
            self.chat.draft.replace_range(start..end, &format!("{token} "));
            set_caret(ui.ctx(), response.id, at);
            *state = SceneMenu::default();
        } else {
            state.open = true;
        }
        accept
    }

    /// The draft and the scene menu share a cursor. Enter accepts a suggestion
    /// before it can send a message, Shift+Enter still inserts a newline.
    pub(super) fn chat_editor(&mut self, ui: &mut Ui, t: &Theme, id: Id, wide: bool) -> bool {
        let links = &self.chat.mentions;
        let size = if wide { t.text_md + 2.0 } else { t.text_md };
        let line = (size * 1.55).round();
        let mut layout = |ui: &Ui, buffer: &dyn egui::TextBuffer, width: f32| {
            let format = TextFormat { font_id: FontId::proportional(size), color: t.fg_text, line_height: Some(line), ..Default::default() };
            let mut job = highlighted(buffer.as_str(), links, format, t);
            job.wrap.max_width = width;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let project = &self.session.project;
        let edit = egui::TextEdit::multiline(&mut self.chat.draft)
            .frame(Frame::NONE)
            .hint_text(RichText::new(if project.scenes.is_empty() { tr!("Describe a visual…") } else { tr!("Describe a visual or type @ to mention a scene…") }).size(size).line_height(Some(line)).color(t.fg_muted))
            .desired_rows(1)
            .desired_width(f32::INFINITY)
            .layouter(&mut layout)
            .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter));
        let menu = &self.chat.scene_menu;
        let key = menu.take_key(ui, id);
        let filter = edit.get_event_filter();
        let edit = edit.id(id).show(ui);
        let r = edit.response;
        let cursor = edit.cursor_range.map_or_else(|| self.chat.draft.chars().count(), |c| c.primary.index.0);
        let accepted = self.scene_suggestions(ui, t, &r, cursor, key);
        if self.chat.scene_menu.open {
            // Reserve Tab and Escape as soon as the first result appears.
            ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { tab: true, escape: true, ..filter }));
        }
        let links = &self.chat.mentions;
        let mut icons = ui.new_child(egui::UiBuilder::new().id_salt(id.with("mentions")));
        icons.shrink_clip_rect(edit.text_clip_rect);
        let remove = mention_icons(&mut icons, t, &edit.galley, edit.galley_pos, links, Some(self));
        let removed = remove.is_some();
        if let Some(mut span) = remove.filter(|_| edit.galley.text() == self.chat.draft) {
            let draft = &mut self.chat.draft;
            if draft[span.end..].starts_with(' ') {
                span.end += 1;
            }
            draft.replace_range(span, "");
            set_caret(ui.ctx(), id, draft.chars().count());
            self.chat.focus = true;
        }
        if r.changed() || accepted || removed {
            let updated = Scenes::capture(&self.session, &self.chat.draft, links).mentions;
            // TextEdit lays out the hint before processing the first key. Likewise a
            // completed mention can change the icon and wrapping after layout.
            if edit.galley.text() != self.chat.draft || *links != updated {
                ui.ctx().request_discard("chat draft layout changed");
            }
            self.chat.mentions = updated;
        }
        if std::mem::take(&mut self.chat.focus) {
            r.request_focus();
        }
        // Shift may already have been released by the end of the frame.
        !self.chat.scene_menu.open && !accepted && r.has_focus() && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if !modifiers.shift)))
    }

    /// The default scene stays in the toolbar. Explicit references live in the sentence.
    pub(super) fn chat_scene_picker(&mut self, ui: &mut Ui, t: &Theme, id: Id, room: f32) {
        let project = &self.session.project;
        if project.scenes.is_empty() {
            return;
        }
        if prompt_action(ui, t, "@", tr!("Mention a scene")).clicked() {
            let draft = &mut self.chat.draft;
            let at = egui::TextEdit::load_state(ui.ctx(), id).and_then(|s| s.cursor.char_range()).map_or(usize::MAX, |r| r.primary.index.0);
            let byte = draft.char_indices().nth(at).map_or(draft.len(), |(i, _)| i);
            let space = byte > 0 && !draft[..byte].ends_with(char::is_whitespace);
            draft.insert_str(byte, if space { " @" } else { "@" });
            set_caret(ui.ctx(), id, draft[..byte].chars().count() + usize::from(space) + 1);
        }
        let Some(scene) = self.session.active() else { return };
        let name = if scene.id == velo_core::SHARED { tr!("Shared signals") } else { &scene.name };
        let compact = room < 110.0;
        let width = if compact { 50.0 } else { (ui.painter().layout_no_wrap(name.into(), t.small(), t.fg_text).size().x + 68.0).min(room.min(194.0)) };
        let (rect, r) = ui.allocate_exact_size(vec2(width, 28.0), Sense::click());
        let k = kit::hover(ui, t, &r);
        let p = ui.painter_at(rect);
        p.rect_filled(rect, t.radius_sm, t.bg_control.gamma_multiply(k));
        let thumb = Rect::from_center_size(rect.left_center() + vec2(20.0, 0.0), vec2(32.0, 18.0));
        if let Some(tex) = self.live.as_ref().and_then(|l| l.shot(&scene.id)) {
            egui::Image::new((tex, thumb.size())).corner_radius(4).tint(t.picture_tint()).paint_at(ui, thumb);
        } else {
            kit::icon_at(&p, thumb.center(), icons::STACK, 16.0, t.fg_muted);
        }
        if !compact {
            kit::fit_text(&p, rect.left_center() + vec2(43.0, 0.0), Align2::LEFT_CENTER, name, t.small(), t.fg_text, width - 63.0);
        }
        kit::icon_at(&p, rect.right_center() - vec2(if compact { 7.0 } else { 10.0 }, 0.0), icons::CARET_DOWN, 11.0, t.fg_muted);
        r.widget_info(|| WidgetInfo::labeled(Role::ComboBox, true, name));
        let r = r.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{} · {name}\n{}", tr!("Selected scene"), tr!("The AI uses this scene as context for your next message.")));
        let current = project.scenes.iter().position(|s| s.id == scene.id);
        if let Some(i) = kit::choice_menu(ui, t, &r, current, || project.scenes.iter().map(|s| s.name.as_str())) {
            self.run("scene.select", json!({ "scene": project.scenes[i].id }));
            self.chat.focus = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_follow_the_prompt_and_keep_stable_ids() {
        let mut app = App::for_tests();
        for name in ["Blue", "Blue Moon", "Drop", "Drop"] {
            app.run("scene.add", json!({"name":name}));
        }
        let text = "Da @Blue Moon a @Drop#3, poi @Blue Moon. a@Blue.com @Blueberry";
        let snapshot = Scenes::capture(&app.session, text, &[]);
        let scenes = &mut app.session.project.scenes;
        assert_eq!(snapshot.mentions.len(), 2);
        assert_eq!(snapshot.mentions[0].id, scenes[1].id);
        assert_eq!(snapshot.mentions[1].id, scenes[2].id);
        assert_eq!(snapshot.scene.as_ref().unwrap().id, scenes[3].id);
        scenes.reverse();
        std::sync::Arc::make_mut(&mut scenes[1]).name = "Finale".into();
        let updated = Scenes::capture(&app.session, text, &snapshot.mentions);
        assert_eq!(updated.mentions[1].name, "Finale");
        assert_eq!(updated.mentions[1].id, snapshot.mentions[1].id);
        let saved = serde_json::to_string(&snapshot).unwrap();
        assert_eq!(serde_json::from_str::<Scenes>(&saved).unwrap(), snapshot);
    }

    #[test]
    fn deleted_mention_keeps_draft_even_with_another_scene_of_same_name() {
        let mut app = App::for_tests();
        app.run("scene.add", json!({"name":"Intro"}));
        app.chat.draft = "Leggi @Intro".to_string();
        app.chat.mentions = Scenes::capture(&app.session, &app.chat.draft, &[]).mentions;
        app.run("scene.add", json!({"name":"Intro"}));
        app.session.project.scenes.remove(0);
        let snapshot = Scenes::capture(&app.session, &app.chat.draft, &app.chat.mentions);
        assert_eq!(snapshot.missing(&app.session.project), Some("Intro"));
        app.send_draft(&egui::Context::default());
        assert_eq!(app.chat.draft, "Leggi @Intro");
        assert_eq!(app.chat.mentions, snapshot.mentions);
    }
}
