//! A single batch of soft dots anchored to the canvas. Each disturbance visits only the
//! few rows and columns it can reach, regardless of the size of the graph.
use super::{GRID, Mesh, Pos2, Rect, Theme, Vec2, egui, pos2, vec2};

pub(super) fn texture(ctx: &egui::Context) -> egui::TextureHandle {
    let mut image = egui::ColorImage::filled([16, 16], egui::Color32::TRANSPARENT);
    for (i, pixel) in image.pixels.iter_mut().enumerate() {
        let d = vec2((i % 16) as f32 - 7.5, (i / 16) as f32 - 7.5).length();
        *pixel = egui::Color32::WHITE.gamma_multiply(((8.0 - d) / 3.0).clamp(0.0, 1.0));
    }
    ctx.load_texture("canvas dot", image, egui::TextureOptions::LINEAR)
}

#[derive(Clone, Copy, Default)]
struct Dot {
    push: Vec2,
    light: f32,
    color: egui::Color32,
}

pub(super) struct Grid {
    start: Pos2,
    step: f32,
    cols: usize,
    rows: usize,
    dots: Vec<Dot>,
}

impl Grid {
    pub fn new(rect: Rect, origin: Pos2, zoom: f32) -> Self {
        let mut step = GRID * zoom;
        while step < 14.0 {
            step *= 2.0;
        }
        while step > 40.0 {
            step /= 2.0;
        }
        let start = origin + ((rect.min - origin) / step).floor() * step;
        let size = ((rect.max - start) / step).ceil();
        let (cols, rows) = (size.x as usize + 1, size.y as usize + 1);
        Self { start, step, cols, rows, dots: vec![Dot::default(); cols * rows] }
    }

    /// The strongest wave wins where cables cross, so dense patches never blow out.
    pub fn wave(&mut self, source: Rect, radius: f32, power: f32, color: egui::Color32) {
        let area = source.expand(radius);
        let lo = ((area.min - self.start) / self.step).ceil();
        let hi = ((area.max - self.start) / self.step).ceil();
        for y in lo.y as usize..(hi.y as usize).min(self.rows) {
            for x in lo.x as usize..(hi.x as usize).min(self.cols) {
                let p = self.start + vec2(x as f32, y as f32) * self.step;
                let delta = p - source.clamp(p);
                let d = delta.length_sq() / (radius * radius);
                if d >= 1.0 {
                    continue;
                }
                let dot = &mut self.dots[y * self.cols + x];
                let light = power * (1.0 - d).powi(2);
                if light > dot.light {
                    *dot = Dot { push: delta * (light * self.step * 0.6 / radius), light, color };
                }
            }
        }
    }

    /// Sample the routed wire at roughly one cell intervals, with a fixed budget per wire.
    pub fn wire(&mut self, pts: &[Pos2], power: f32, color: egui::Color32) {
        let mut next = 0.0;
        let mut budget = 64;
        for pair in pts.windows(2) {
            let len = pair[0].distance(pair[1]);
            while next < len {
                let p = pair[0].lerp(pair[1], next / len);
                self.wave(Rect::from_pos(p), self.step * 1.65, power, color);
                budget -= 1;
                if budget == 0 {
                    return;
                }
                next += self.step;
            }
            next -= len;
        }
    }

    pub fn pulse(&mut self, p: Pos2, power: f32, color: egui::Color32) {
        self.wave(Rect::from_pos(p), self.step * 2.5, power, color);
    }

    pub fn mesh(self, t: &Theme, texture: egui::TextureId) -> Mesh {
        let mut mesh = Mesh::with_texture(texture);
        mesh.reserve_vertices(self.dots.len() * 4);
        mesh.reserve_triangles(self.dots.len() * 2);
        let base = Theme::mix(t.bg_base, t.fg_muted, 0.28);
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        for (i, dot) in self.dots.into_iter().enumerate() {
            let at = self.start + vec2((i % self.cols) as f32, (i / self.cols) as f32) * self.step;
            let size = Vec2::splat(2.4 + 3.2 * dot.light);
            let ink = if dot.light > 0.0 { Theme::mix(base, dot.color, 0.82 * dot.light) } else { base };
            mesh.add_rect_with_uv(Rect::from_center_size(at + dot.push, size), uv, ink);
        }
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_nearby_dots_move_and_overlapping_pulses_do_not_accumulate() {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(720.0, 480.0));
        let mut grid = Grid::new(area, Pos2::ZERO, 1.0);
        let source = pos2(120.0, 120.0);
        grid.pulse(source, 1.0, egui::Color32::WHITE);
        grid.pulse(source, 0.45, egui::Color32::RED);
        let center = 5 * grid.cols + 5;
        assert_eq!(grid.dots[center].light, 1.0);
        assert_eq!(grid.dots[center].color, egui::Color32::WHITE);
        assert!(grid.dots[center - 1].push.x < 0.0 && grid.dots[center + 1].push.x > 0.0);
        assert_eq!(grid.dots[center + 3].push, Vec2::ZERO);
        assert_eq!(grid.dots[center + 3].light, 0.0);
    }
}
