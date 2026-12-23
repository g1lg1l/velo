//! My scenes (docs/scenes.md §6): scenes kept in a folder of Velo's data, each a project of its
//! own with its files and its picture, offered to every show from the + of the scenes. A file
//! put in that folder, someone else's, is on the shelf too.

use crate::files::{COVER, EXTENSION, MEDIA, data_dir, read_package, write_package};
use crate::*;
use std::io::Read;
use std::path::Path;

/// A scene's name and the file it went in, or why it didn't.
type Kept = (String, Result<PathBuf, String>);

/// The shelf's files with their pictures, as last looked at.
#[derive(Default)]
pub struct Shelf {
    /// None when the folder has to be read again (the menu opened).
    files: Option<Vec<(PathBuf, Option<egui::TextureHandle>)>>,
    /// What came of the scenes kept, from the writing thread: each one's name and its file.
    kept: Arc<std::sync::Mutex<Vec<Kept>>>,
}

fn dir() -> Option<PathBuf> {
    Some(data_dir()?.join("scenes"))
}

/// `name` as a file of its own in `dir`: what no system takes in a name left out, and a number
/// after it when it's taken.
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let clean: String = name.chars().filter(|c| !c.is_control() && !r#"/\:*?"<>|"#.contains(*c)).take(80).collect();
    let clean = match clean.trim().trim_matches('.') {
        "" => "Scene",
        name => name,
    };
    let numbered = |n: usize| if n == 1 { clean.to_string() } else { format!("{clean} {n}") };
    (1..).map(|n| dir.join(format!("{}.{EXTENSION}", numbered(n)))).find(|p| !p.exists()).expect("a free name")
}

fn png(picture: &egui::ColorImage) -> Option<Vec<u8>> {
    let mut png = std::io::Cursor::new(Vec::new());
    let [w, h] = picture.size;
    image::write_buffer_with_format(&mut png, picture.as_raw(), w as u32, h as u32, image::ColorType::Rgba8, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

fn cover(path: &Path) -> Option<egui::ColorImage> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
    let mut png = Vec::new();
    // (someone else's file: no more of it than a card's picture can be)
    zip.by_name(COVER).ok()?.take(1 << 20).read_to_end(&mut png).ok()?;
    let mut read = image::ImageReader::with_format(std::io::Cursor::new(png), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(1024), Some(1024));
    read.limits(limits);
    let picture = read.decode().ok()?.into_rgba8();
    Some(egui::ColorImage::from_rgba_premultiplied([picture.width() as usize, picture.height() as usize], &picture))
}

impl App {
    /// The scene kept among My scenes, with the files it shows: written in the background, since
    /// its movies may be gigabytes.
    pub fn keep_scene(&mut self, ctx: &egui::Context, id: &str) {
        let Some(name) = self.session.project.scene(id).map(|s| s.name.clone()) else { return };
        let Some(dir) = dir().filter(|d| std::fs::create_dir_all(d).is_ok()) else { return self.say(Tone::Error, tr!("no folder for Velo's data")) };
        let project = self.one_scene(id);
        let picture = self.live.as_ref().and_then(|l| l.picture_of(id)).map(|(picture, _)| picture.clone());
        let (kept, ctx) = (self.shelf.kept.clone(), ctx.clone());
        self.say(Tone::Action, tr!("Keeping {}…", name));
        files::background(move || {
            // (named here, one after the other: two kept at once never take the same)
            let path = free_name(&dir, &name);
            let written = write_package(&path, &project, true, picture.and_then(|p| png(&p)).as_deref()).map(|()| path);
            kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((name, written));
            ctx.request_repaint();
        });
    }

    /// Says what came of the scenes kept.
    pub fn poll_shelf(&mut self) {
        let kept = std::mem::take(&mut *self.shelf.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        for (name, written) in kept {
            self.shelf.files = None;
            match written {
                Ok(path) => self.toast = Some(shell::Toast::file(tr!("{} is in My scenes, for every show", name), &path)),
                Err(e) => self.say(Tone::Error, e),
            }
        }
    }

    /// My scenes in a menu, each with its picture: a click adds it to this show.
    pub fn shelf_menu(&mut self, ui: &mut egui::Ui, t: &Theme, opened: bool) {
        let Some(dir) = dir() else { return };
        if opened {
            self.shelf.files = None;
        }
        let ctx = ui.ctx().clone();
        let files = self.shelf.files.get_or_insert_with(|| {
            let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == EXTENSION)).collect();
            files.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
            files.into_iter().map(|p| (cover(&p).map(|c| ctx.load_texture("cover", c, egui::TextureOptions::LINEAR)), p)).map(|(c, p)| (p, c)).collect()
        });
        kit::menu_title(ui, t, tr!("MY SCENES"));
        if files.is_empty() {
            egui::Frame::new()
                .inner_margin(egui::Margin { left: (t.pad * 1.5) as i8, right: t.pad as i8, top: 0, bottom: t.pad as i8 })
                .show(ui, |ui| kit::hint(ui, t, tr!("Right-click a scene and keep it here: it's there in every show.")));
            return;
        }
        let mut add = None;
        egui::ScrollArea::vertical().id_salt("my scenes").max_height(260.0).show(ui, |ui| {
            for (path, picture) in files.iter() {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &*name));
                if resp.hovered() || resp.has_focus() {
                    ui.painter().rect_filled(r, 0, t.bg_control);
                }
                let at = egui::Rect::from_min_size(r.min + egui::vec2(t.pad * 1.5, 5.0), egui::vec2(53.0, 30.0));
                ui.painter().rect_filled(at, t.radius_sm, t.bg_field);
                match picture {
                    Some(tex) => egui::Image::new((tex.id(), at.size())).corner_radius(t.radius_sm).tint(t.picture_tint()).paint_at(ui, at),
                    None => kit::icon_at(ui.painter(), at.center(), icons::BOOKMARK_SIMPLE, 14.0, t.fg_muted),
                }
                let text = egui::Rect::from_min_max(egui::pos2(at.right() + t.pad, r.top()), r.max - egui::vec2(t.pad, 0.0));
                ui.painter().with_clip_rect(text).text(text.left_center(), egui::Align2::LEFT_CENTER, &name, t.body(), t.fg_text);
                if resp.clicked() {
                    add = Some(path.clone());
                }
            }
        });
        if ui.button(format!("{}  {}", icons::FOLDER_OPEN, tr!("Show the folder"))).on_hover_text(tr!("Files put there are on the shelf; what you delete there leaves it")).clicked()
            && let Some((path, _)) = files.first()
        {
            let _ = files::reveal(path);
        }
        if let Some(path) = add {
            self.import_scenes(&path, true);
            ui.close();
        }
    }

    /// The scenes of the project at `path` added to this one, as one undoable step. `shelf`: it's
    /// one of My scenes.
    pub fn import_scenes(&mut self, path: &Path, shelf: bool) {
        let path = files::bundle(path).unwrap_or(path.to_path_buf());
        let read = if shelf {
            // its files go in a folder of this very copy: another scene kept under the same name
            // later must not change what is in shows already
            let kept = path.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            read_package(&path, data_dir().map(|d| d.join(MEDIA).join(format!("{stem}-{kept:x}"))).as_deref())
        } else {
            files::read(&path)
        };
        let (project, missing) = match read {
            Ok(read) => read,
            Err(e) => return self.say(Tone::Error, e),
        };
        let name = path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        // all at once with that show's shared signals: what they read comes along, once
        if !project.scenes.is_empty()
            && let Err(e) = self.session.run("scene.import", json!({ "scenes": project.scenes, "shared": project.shared }))
        {
            return self.say(Tone::Error, e);
        }
        match (project.scenes.as_slice(), missing.is_empty()) {
            ([], _) => self.say(Tone::Error, tr!("{} has no scenes", name)),
            (_, false) => self.say(Tone::Error, tr!("Imported from {}, but these shader files are missing: {}", name, missing.join(", "))),
            ([one], true) => self.say(Tone::Done, tr!("Imported {} from {}", one.name, name)),
            (all, true) => self.say(Tone::Done, tr!("Imported {} scenes from {}", all.len(), name)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scene_kept_has_a_name_files_take_and_its_picture() {
        let dir = std::env::temp_dir().join(format!("velo-shelf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = |n: &str| free_name(&dir, n).file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!((name("Drop / 2:00"), name("../.."), name("")), ("Drop  200.velo".into(), "Scene.velo".into(), "Scene.velo".into()));
        let path = free_name(&dir, "Haze");
        write_package(&path, &velo_core::Project::default(), true, None).unwrap();
        assert_eq!(name("Haze"), "Haze 2.velo", "never over another");
        assert!(cover(&path).is_none());
        let picture = egui::ColorImage::filled([256, 144], egui::Color32::GREEN);
        write_package(&path, &velo_core::Project::default(), true, png(&picture).as_deref()).unwrap();
        let read = cover(&path).unwrap();
        assert_eq!((read.size, read.pixels[0]), ([256, 144], picture.pixels[0]));
        assert!(files::read(&path).is_ok(), "still a project");
        // someone else's, small in the file and huge once opened
        write_package(&path, &velo_core::Project::default(), true, png(&egui::ColorImage::filled([2048, 8], egui::Color32::GREEN)).as_deref()).unwrap();
        assert!(cover(&path).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
