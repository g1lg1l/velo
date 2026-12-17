//! The start screen's backdrop: React Bits' Waves (the one Recall Desk's login stands on),
//! ported to the painter. Vertical lines bent by drifting Perlin noise; moving the pointer
//! pushes them aside on springs and a click sends a ring through them, lines warming to the
//! accent where they're pushed.

use std::sync::Arc;

use eframe::egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, Vec2, epaint::PathStroke, vec2};

/// The springs' grid cell, in points.
const CELL: f32 = 16.0;
/// Between lines, and between the points along one.
const SPACING: f32 = 12.0;
const STEP: f32 = 6.0;
const AMPLITUDE: f32 = 32.0;
const RADIUS: f32 = 175.0;
/// How far a line can be pushed (soft limit), and the push that reads as fully warm.
const LIMIT: f32 = RADIUS * 0.5;
const HEAT: f32 = LIMIT * 0.55;
const RETURN: f32 = 1.4;
const BOUNCE: f32 = 0.5;
const RIPPLE_SPEED: f32 = 640.0;
const RIPPLE_WIDTH: f32 = 64.0;

#[derive(Clone, Default)]
pub struct Waves {
    rect: Option<Rect>,
    cols: usize,
    rows: usize,
    shift: Vec<Vec2>,
    speed: Vec<Vec2>,
    /// The pointer smoothed, and its velocity.
    at: Option<Pos2>,
    vel: Vec2,
    /// Clicks' rings: where, and how long ago.
    ripples: Vec<(Pos2, f32)>,
    /// Pushed lines still settling.
    busy: bool,
    last: f64,
    flow: f64,
}

impl Waves {
    /// One frame over `rect`: `pointer` where the pointer is (None off the screen), `click` a
    /// press this frame, `now` seconds. `still` (reduce motion) freezes the drift and the push.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(&mut self, painter: &Painter, rect: Rect, pointer: Option<Pos2>, click: Option<Pos2>, now: f64, ink: Color32, accent: Color32, still: bool) {
        let dt = if self.last == 0.0 { 1.0 / 60.0 } else { (now - self.last).clamp(1e-4, 0.05) as f32 };
        self.last = now;
        if self.rect != Some(rect) {
            self.rect = Some(rect);
            self.cols = (rect.width() / CELL).ceil() as usize + 2;
            self.rows = (rect.height() / CELL).ceil() as usize + 2;
            self.shift = vec![Vec2::ZERO; self.cols * self.rows];
            self.speed = self.shift.clone();
            self.busy = false;
        }
        if !still {
            self.flow += dt as f64;
            if let Some(c) = click {
                self.ripples.push((c, 0.0));
            }
            self.simulate(dt, pointer);
        }
        self.draw(painter, ink, accent);
    }

    fn simulate(&mut self, dt: f32, pointer: Option<Pos2>) {
        // the pointer, followed a little behind so its speed is smooth
        let drive = match (pointer, self.at) {
            (Some(p), Some(at)) => {
                let next = at + (p - at) * (1.0 - (-dt / 0.045).exp());
                self.vel += ((next - at) / dt - self.vel) * (1.0 - (-dt / 0.06).exp());
                self.at = Some(next);
                26000.0 * (self.vel.length() / 1400.0).tanh()
            }
            _ => {
                self.at = pointer;
                self.vel = Vec2::ZERO;
                0.0
            }
        };
        let range = self.rect.map_or(1.0, |r| r.size().length());
        self.ripples.retain_mut(|(_, age)| {
            *age += dt;
            *age * RIPPLE_SPEED < range
        });
        if drive <= 1.0 && self.ripples.is_empty() && !self.busy {
            return;
        }
        let zeta = 1.0 - 0.85 * BOUNCE;
        let omega = 4.0 / (zeta * RETURN);
        let (stiff, damp) = (omega * omega, 2.0 * zeta * omega);
        let impulse = RIPPLE_WIDTH * (std::f32::consts::PI / 2.0).sqrt() / RIPPLE_SPEED;
        let rings: Vec<(Pos2, f32, f32)> = self
            .ripples
            .iter()
            .map(|&(c, age)| {
                let life = 1.0 - age * RIPPLE_SPEED / range;
                (c, age * RIPPLE_SPEED, 150.0 * omega * life * life.sqrt() / impulse)
            })
            .collect();
        let steps = (dt / (1.0f32 / 120.0).min(0.6 / omega)).ceil().clamp(1.0, 16.0) as usize;
        let h = dt / steps as f32;
        let dir = self.vel.normalized();
        let at = self.at.unwrap_or_default();
        let origin = self.rect.map_or(Pos2::ZERO, |r| r.min);
        let mut peak = 0.0f32;
        for row in 0..self.rows {
            for col in 0..self.cols {
                let p = origin + vec2(col as f32, row as f32) * CELL;
                let mut a = Vec2::ZERO;
                if drive > 1.0 {
                    let d = p.distance(at);
                    if d < RADIUS {
                        a += dir * smootherstep(1.0 - d / RADIUS) * drive;
                    }
                }
                for &(c, front, power) in &rings {
                    let e = p - c;
                    let d = e.length();
                    let off = (d - front) / RIPPLE_WIDTH;
                    if d > 0.001 && off.abs() < 3.0 {
                        a += e / d * power * (-off * off * 2.0).exp() * smootherstep(d / 56.0);
                    }
                }
                let i = row * self.cols + col;
                let (mut s, mut v) = (self.shift[i], self.speed[i]);
                for _ in 0..steps {
                    v += (a - s * stiff - v * damp) * h;
                    s += v * h;
                }
                self.shift[i] = s;
                self.speed[i] = v;
                peak = peak.max(s.x.abs() + s.y.abs() + (v.x.abs() + v.y.abs()) * 0.05);
            }
        }
        self.busy = peak >= 0.02 || drive > 1.0 || !rings.is_empty();
        if !self.busy {
            self.shift.fill(Vec2::ZERO);
            self.speed.fill(Vec2::ZERO);
        }
    }

    fn draw(&self, painter: &Painter, ink: Color32, accent: Color32) {
        let Some(rect) = self.rect else { return };
        let margin = AMPLITUDE * 1.1 + LIMIT + SPACING * 2.0;
        let (reach_u, reach_v) = (rect.width() / 2.0 + margin, rect.height() / 2.0 + margin);
        let half = (reach_u / SPACING).ceil() as i32;
        let samples = (reach_v * 2.0 / STEP).ceil() as usize + 1;
        let drift = vec2(self.flow as f32 * 0.025, self.flow as f32 * 0.0075);
        let center = rect.center();
        let field = self.busy.then(|| Arc::new(Field { rect, cols: self.cols, rows: self.rows, shift: self.shift.clone() }));
        let base = ink.gamma_multiply(0.62);
        for line in -half..=half {
            let u = line as f32 * SPACING;
            let mut points = Vec::with_capacity(samples);
            let mut pushed = false;
            for k in 0..samples {
                let v = -reach_v + k as f32 * STEP;
                let turn = perlin(vec2(u * 0.002, v * 0.0015) + drift) * 12.0;
                let p = center + vec2(u, v) + vec2(turn.cos(), turn.sin() * 0.5) * AMPLITUDE;
                let s = field.as_ref().map_or(Vec2::ZERO, |f| f.at(p));
                pushed |= s.length_sq() > 0.25;
                points.push(p + s);
            }
            let stroke = match &field {
                Some(f) if pushed => {
                    // shortcut: colours by the push at the drawn point, not at its rest point; close enough at these pushes
                    let f = f.clone();
                    PathStroke::new_uv(1.0, move |_, p| base.lerp_to_gamma(accent, smoothstep(f.at(p).length() / HEAT)))
                }
                _ => Stroke::new(1.0, base).into(),
            };
            painter.add(Shape::line(points, stroke));
        }
    }
}

/// The springs' offsets, shared with the strokes' colour callback.
struct Field {
    rect: Rect,
    cols: usize,
    rows: usize,
    shift: Vec<Vec2>,
}

impl Field {
    /// The offset at `p`, bilinear between the grid's nodes, soft-limited.
    fn at(&self, p: Pos2) -> Vec2 {
        let t = (p - self.rect.min) / CELL;
        let (x, y) = (t.x.clamp(0.0, (self.cols - 1) as f32), t.y.clamp(0.0, (self.rows - 1) as f32));
        let (c0, r0) = (x.floor() as usize, y.floor() as usize);
        let (c1, r1) = ((c0 + 1).min(self.cols - 1), (r0 + 1).min(self.rows - 1));
        let (fx, fy) = (x - c0 as f32, y - r0 as f32);
        let n = |c: usize, r: usize| self.shift[r * self.cols + c];
        let v = (n(c0, r0) * (1.0 - fx) + n(c1, r0) * fx) * (1.0 - fy) + (n(c0, r1) * (1.0 - fx) + n(c1, r1) * fx) * fy;
        let size = v.length();
        if size > 1e-4 { v * (LIMIT * (size / LIMIT).tanh() / size) } else { v }
    }
}

fn smoothstep(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn smootherstep(x: f32) -> f32 {
    let t = x.clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn gradient(x: i32, y: i32) -> Vec2 {
    const G: [Vec2; 8] = [vec2(1.0, 1.0), vec2(-1.0, 1.0), vec2(1.0, -1.0), vec2(-1.0, -1.0), vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)];
    let mut h = (x as u32).wrapping_mul(0x27d4_eb2d) ^ (y as u32).wrapping_mul(0x1656_67b1);
    h = (h ^ (h >> 15)).wrapping_mul(0x85eb_ca6b);
    G[((h >> 16) % 8) as usize]
}

/// Classic 2-D Perlin noise, about [-0.7, 0.7].
fn perlin(p: Vec2) -> f32 {
    let (ix, iy) = (p.x.floor(), p.y.floor());
    let f = vec2(p.x - ix, p.y - iy);
    let (x, y) = (ix as i32, iy as i32);
    let n = |dx: i32, dy: i32| gradient(x + dx, y + dy).dot(f - vec2(dx as f32, dy as f32));
    let (ux, uy) = (smootherstep(f.x), smootherstep(f.y));
    let a = n(0, 0) + (n(1, 0) - n(0, 0)) * ux;
    let b = n(0, 1) + (n(1, 1) - n(0, 1)) * ux;
    a + (b - a) * uy
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn perlin_is_smooth_and_bounded() {
        for i in 0..2000 {
            let p = vec2(i as f32 * 0.137, i as f32 * 0.071 - 40.0);
            let (a, b) = (perlin(p), perlin(p + vec2(0.001, 0.0)));
            assert!(a.abs() <= 1.0 && (a - b).abs() < 0.01, "{p:?}: {a} {b}");
        }
        assert_eq!(perlin(vec2(3.0, -2.0)), 0.0, "zero on the lattice");
    }

    #[test]
    fn push_settles_back() {
        let mut w = Waves::default();
        let painter = Painter::new(eframe::egui::Context::default(), eframe::egui::LayerId::background(), Rect::EVERYTHING);
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0));
        let (ink, accent) = (Color32::GRAY, Color32::RED);
        let mut t = 1.0;
        for i in 0..30 {
            w.paint(&painter, rect, Some(pos2(50.0 + i as f32 * 10.0, 150.0)), (i == 0).then_some(pos2(200.0, 150.0)), t, ink, accent, false);
            t += 1.0 / 60.0;
        }
        assert!(w.busy && w.shift.iter().any(|s| s.length() > 1.0), "the pointer pushed the lines");
        for _ in 0..600 {
            w.paint(&painter, rect, None, None, t, ink, accent, false);
            t += 1.0 / 60.0;
        }
        assert!(!w.busy && w.shift.iter().all(|s| *s == Vec2::ZERO), "and they went back");
    }
}
