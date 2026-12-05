//! How the picture lands on one output: the part of it that output shows (its crop) and how it
//! is turned, for a show split over several projectors or a screen hung on its side; then where
//! the picture's four corners land on the projector, so it falls on a cloth that isn't square to
//! it, and black polygons over it, so no light spills past the cloth. Points are parts of the
//! output's width and height (0..1, y down), so they hold at any resolution. A grid of points
//! between the corners bends the picture onto a curved screen, and its edges fade out where two
//! projectors overlap. The output blit draws the picture as a mesh bent by the grid through the
//! homography the corners make, fades its edges and blacks out the masks (`runtime.rs`, `Warp`);
//! untouched, it isn't drawn at all.

use serde::{Deserialize, Serialize};

/// The most masks drawn, and points over all of them: what the warp shader's uniform holds.
pub const MAX_MASKS: usize = 8;
pub const MAX_POINTS: usize = 60;

/// The output's corners, as they are untouched: top left, top right, bottom right, bottom left.
pub const SQUARE: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

/// A 3×3 matrix, rows first, applied to (x, y, 1).
pub type Matrix = [[f32; 3]; 3];

const IDENTITY: Matrix = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The grid's 3 × 3 points untouched, rows first, on the picture before the corners move it.
pub const FLAT: [[f32; 2]; 9] = [[0.0, 0.0], [0.5, 0.0], [1.0, 0.0], [0.0, 0.5], [0.5, 0.5], [1.0, 0.5], [0.0, 1.0], [0.5, 1.0], [1.0, 1.0]];

/// The grid's points that are handles: all but its corners, which are the corner pin's.
const BENDS: [usize; 5] = [1, 3, 4, 5, 7];

/// The first mask point's handle: after the corners and the grid's.
const FIRST_MASK: usize = 4 + BENDS.len();

/// The cells a side of the mesh the grid is drawn as: fine enough that its curves look smooth.
pub const MESH: u32 = 32;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Projection {
    /// Where the picture's corners land on the output: top left, top right, bottom right,
    /// bottom left.
    pub corners: [[f32; 2]; 4],
    /// Black polygons over the picture, any shape (even-odd: one crossing itself leaves a hole).
    pub masks: Vec<Vec<[f32; 2]>>,
    /// How far inside a mask's edge the black fades in, as a part of the output's height:
    /// 0 is a hard edge. The edge stays where it's drawn, so no light passes it either way.
    pub soft: f32,
    /// The part of the picture this output shows: x, y, width, height, as parts of the picture's
    /// (all of it: 0, 0, 1, 1). Its shape is kept on the output, as the whole picture's is.
    pub crop: [f32; 4],
    /// Quarter turns clockwise, 0 to 3: a screen hung on its side, a projector upside down.
    pub turn: u8,
    /// How far in from its left, right, top and bottom edge the picture fades to black, as parts
    /// of the output's width and height before the grid and the corners move it (0 to 0.5): where
    /// two projectors overlap, one fades out as the other fades in, so the overlap is as bright
    /// as the rest.
    pub blend: [f32; 4],
    /// The projectors' gamma, which the fades are shaped for: 2.2 for most.
    pub gamma: f32,
    /// The 3 × 3 points the picture is bent through, rows first, on the picture before the
    /// corners move it ([`FLAT`] untouched), so they go with the corners. Its corners stay put;
    /// the five between them bend the picture onto a curved screen.
    pub grid: [[f32; 2]; 9],
}

/// All of the picture.
pub const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

impl Default for Projection {
    fn default() -> Self {
        Self { corners: SQUARE, masks: Vec::new(), soft: 0.0, crop: WHOLE, turn: 0, blend: [0.0; 4], gamma: 2.2, grid: FLAT }
    }
}

impl Projection {
    /// Nothing to do: the output is drawn as it always was.
    pub fn is_identity(&self) -> bool {
        self.corners == SQUARE && self.grid == FLAT && self.blend.iter().all(|&b| b <= 0.0) && self.masks.iter().all(|m| m.len() < 3)
    }

    /// The homography the corners make (none for three on a line: the picture as it is).
    fn pin(&self) -> Matrix {
        homography(&self.corners).unwrap_or(IDENTITY)
    }

    /// The crop kept inside the picture, at least a hundredth of it a side.
    pub fn crop(&self) -> [f32; 4] {
        let [x, y, w, h] = self.crop.map(|v| if v.is_finite() { v } else { 0.0 });
        let (x, y) = (x.clamp(0.0, 0.99), y.clamp(0.0, 0.99));
        // min then max, not clamp: in f32, 1 - 0.99 is a hair under 0.01, and clamp panics on that
        [x, y, w.min(1.0 - x).max(0.01), h.min(1.0 - y).max(0.01)]
    }

    /// What the output blit's shader is told: the crop, then the quarter turns.
    pub fn place(&self) -> [f32; 8] {
        let [x, y, w, h] = self.crop();
        [x, y, w, h, f32::from(self.turn % 4), 0.0, 0.0, 0.0]
    }

    /// How large a picture `size` pixels large shows on this output, cropped and turned: what
    /// its shape is kept to.
    pub fn placed(&self, size: [u32; 2]) -> [u32; 2] {
        let [_, _, w, h] = self.crop();
        let [cw, ch] = [(size[0] as f32 * w).round().max(1.0) as u32, (size[1] as f32 * h).round().max(1.0) as u32];
        if self.turn % 2 == 1 { [ch, cw] } else { [cw, ch] }
    }

    /// The picture's place on an output `output` pixels large (x, y, width, height, as parts of
    /// it) before the corners move it: all of it, or between the bars that keep the shape of a
    /// picture `picture` pixels large, cropped and turned.
    fn cell(&self, output: [u32; 2], picture: [u32; 2]) -> [f32; 4] {
        let [w, h] = output.map(|v| v.max(1) as f32);
        crate::runtime::fit(output, self.placed(picture)).map_or(WHOLE, |c| [c[0] / w, c[1] / h, c[2] / w, c[3] / h])
    }

    /// Where a point of the output (0..1 of it) reads a picture `picture` pixels large, in 0..1
    /// of the picture: back through the corners, the bars, the turn and the crop, as the output
    /// blit draws it. The grid isn't undone: where it bends the picture, the point lands as if
    /// it were flat.
    pub fn to_picture(&self, at: [f32; 2], output: [u32; 2], picture: [u32; 2]) -> [f32; 2] {
        // `pin` is a checked homography or the identity: it has an inverse
        let [fx, fy] = map(&invert(&self.pin()).unwrap_or(IDENTITY), at);
        let cell = self.cell(output, picture);
        let (cx, cy) = ((fx - cell[0]) / cell[2], (fy - cell[1]) / cell[3]);
        let (px, py) = match self.turn % 4 {
            1 => (cy, 1.0 - cx),
            2 => (1.0 - cx, 1.0 - cy),
            3 => (1.0 - cy, cx),
            _ => (cx, cy),
        };
        let [x, y, w, h] = self.crop();
        [x + px * w, y + py * h]
    }

    /// Where a point of the picture lands on the output: [`Self::to_picture`] the other way.
    pub fn to_output(&self, at: [f32; 2], output: [u32; 2], picture: [u32; 2]) -> [f32; 2] {
        let [x, y, w, h] = self.crop();
        let (px, py) = ((at[0] - x) / w, (at[1] - y) / h);
        let (cx, cy) = match self.turn % 4 {
            1 => (1.0 - py, px),
            2 => (1.0 - px, 1.0 - py),
            3 => (py, 1.0 - px),
            _ => (px, py),
        };
        let cell = self.cell(output, picture);
        map(&self.pin(), [cell[0] + cx * cell[2], cell[1] + cy * cell[3]])
    }

    /// Every point that can be picked and moved, on the output, in order: the four corners, the
    /// grid's five between them, then each mask's.
    pub fn handles(&self) -> impl Iterator<Item = [f32; 2]> + '_ {
        let pin = self.pin();
        self.corners.iter().copied().chain(BENDS.map(|k| map(&pin, self.grid[k]))).chain(self.masks.iter().flatten().copied())
    }

    /// Handle `i` moved to where `to` takes it, on the output; a grid point is kept where that
    /// lands on the picture before the corners move it.
    pub fn move_handle(&mut self, i: usize, to: impl FnOnce([f32; 2]) -> [f32; 2]) {
        if let Some(corner) = self.corners.get_mut(i) {
            *corner = to(*corner);
        } else if let Some(&k) = BENDS.get(i - 4) {
            let pin = self.pin();
            // `pin` is a checked homography or the identity: it has an inverse
            self.grid[k] = map(&invert(&pin).unwrap_or(IDENTITY), to(map(&pin, self.grid[k])));
        } else if let Some(point) = self.masks.iter_mut().flatten().nth(i - FIRST_MASK) {
            *point = to(*point);
        }
    }

    /// The mask handle `i` belongs to (None for a corner or a grid point).
    pub fn mask_of(&self, i: usize) -> Option<usize> {
        let mut first = FIRST_MASK;
        for (m, mask) in self.masks.iter().enumerate() {
            if (first..first + mask.len()).contains(&i) {
                return Some(m);
            }
            first += mask.len();
        }
        None
    }

    /// The handle of a mask's first point.
    pub fn first_of(&self, mask: usize) -> usize {
        FIRST_MASK + self.masks[..mask].iter().map(Vec::len).sum::<usize>()
    }

    /// What the warp shader's uniform holds, as f32s (see its `U`), for a target `size` pixels
    /// large, dithered as `dither` says (its size and seed); with `guides`, the handles and edges
    /// drawn over it, the picked one (if any) lit.
    pub fn uniform(&self, size: [f32; 2], decode: bool, dither: [f32; 2], guides: Option<Option<usize>>) -> Vec<f32> {
        let pin = self.pin();
        let slots = (FIRST_MASK + MAX_POINTS).next_multiple_of(2);
        let mut u = Vec::with_capacity(4 * (12 + MAX_MASKS) + 2 * slots);
        // a mat3x3's columns, each padded to four
        u.extend((0..3).flat_map(|c| [pin[0][c], pin[1][c], pin[2][c], 0.0]));
        let mut masks = Vec::new();
        let mut points: Vec<[f32; 2]> = self.handles().take(FIRST_MASK).collect();
        for mask in self.masks.iter().take(MAX_MASKS) {
            if points.len() + mask.len() > FIRST_MASK + MAX_POINTS {
                break;
            }
            masks.push([points.len() as f32, mask.len() as f32, 0.0, 0.0]);
            points.extend(mask);
        }
        let selected = guides.flatten().map_or(-1.0, |i| i as f32);
        u.extend([f32::from(u8::from(decode)), self.soft * size[1], masks.len() as f32, selected]);
        u.extend([size[0], size[1], f32::from(u8::from(guides.is_some())), points.len() as f32]);
        u.extend(self.blend.map(|b| b.clamp(0.0, 0.5)));
        u.extend([1.0 / self.gamma.max(0.1), MESH as f32, dither[0], dither[1]]);
        u.extend(self.grid.iter().flatten().chain(&[0.0; 2]));
        masks.resize(MAX_MASKS, [0.0; 4]);
        u.extend(masks.into_iter().flatten());
        points.resize(slots, [0.0; 2]);
        u.extend(points.into_iter().flatten());
        u
    }
}

/// The homography that takes the unit square's corners (0,0), (1,0), (1,1), (0,1) to `quad`'s,
/// in that order (Heckbert's square-to-quad). None when the quad is degenerate.
pub fn homography(quad: &[[f32; 2]; 4]) -> Option<Matrix> {
    let [[x0, y0], [x1, y1], [x2, y2], [x3, y3]] = quad.map(|p| p.map(f64::from));
    let (sx, sy) = (x0 - x1 + x2 - x3, y0 - y1 + y2 - y3);
    let m = if sx.abs() < 1e-12 && sy.abs() < 1e-12 {
        // a parallelogram: affine
        [[x1 - x0, x3 - x0, x0], [y1 - y0, y3 - y0, y0], [0.0, 0.0, 1.0]]
    } else {
        let (dx1, dx2, dy1, dy2) = (x1 - x2, x3 - x2, y1 - y2, y3 - y2);
        let det = dx1 * dy2 - dx2 * dy1;
        if det.abs() < 1e-12 {
            return None;
        }
        let g = (sx * dy2 - dx2 * sy) / det;
        let h = (dx1 * sy - sx * dy1) / det;
        [[x1 - x0 + g * x1, x3 - x0 + h * x3, x0], [y1 - y0 + g * y1, y3 - y0 + h * y3, y0], [g, h, 1.0]]
    };
    let m = m.map(|r| r.map(|v| v as f32));
    invert(&m).map(|_| m)
}

/// The inverse of `m` (up to scale, which a homography ignores), None when it has none.
pub fn invert(m: &Matrix) -> Option<Matrix> {
    let m = m.map(|r| r.map(f64::from));
    let c = |r: usize, k: usize| {
        let (r0, r1, k0, k1) = ((r + 1) % 3, (r + 2) % 3, (k + 1) % 3, (k + 2) % 3);
        m[r0][k0] * m[r1][k1] - m[r0][k1] * m[r1][k0]
    };
    let det = m[0][0] * c(0, 0) + m[0][1] * c(0, 1) + m[0][2] * c(0, 2);
    if det.abs() < 1e-12 {
        return None;
    }
    // the adjugate is the cofactors transposed
    Some(std::array::from_fn(|r| std::array::from_fn(|k| (c(k, r) / det) as f32)))
}

/// Where `m` takes `p`.
pub fn map(m: &Matrix, [x, y]: [f32; 2]) -> [f32; 2] {
    let w = m[2][0] * x + m[2][1] * y + m[2][2];
    [(m[0][0] * x + m[0][1] * y + m[0][2]) / w, (m[1][0] * x + m[1][1] * y + m[1][2]) / w]
}

/// Whether `p` is inside `polygon` (even-odd, as the warp shader draws it).
pub fn contains(polygon: &[[f32; 2]], [x, y]: [f32; 2]) -> bool {
    let mut inside = false;
    for (k, a) in polygon.iter().enumerate() {
        let b = polygon[(k + 1) % polygon.len()];
        if (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
            inside = !inside;
        }
    }
    polygon.len() >= 3 && inside
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5
    }

    #[test]
    fn the_homography_takes_the_square_to_the_corners() {
        let quad = [[0.1, 0.05], [0.93, 0.12], [0.85, 0.9], [0.02, 0.97]];
        let h = homography(&quad).expect("a quad");
        for (corner, to) in SQUARE.iter().zip(quad) {
            assert!(near(map(&h, *corner), to), "{corner:?} to {:?}, not {to:?}", map(&h, *corner));
        }
        // and back
        let inv = invert(&h).expect("invertible");
        assert!(near(map(&inv, quad[2]), [1.0, 1.0]));
        assert!(near(map(&inv, map(&h, [0.3, 0.6])), [0.3, 0.6]));
        // three corners on a line make none
        assert_eq!(homography(&[[0.0, 0.0], [0.5, 0.0], [1.0, 0.0], [0.0, 1.0]]), None);
    }

    #[test]
    fn a_point_of_the_output_is_found_on_the_picture_and_back() {
        let (hd, tall) = ([1920, 1080], [1080, 1920]);
        // untouched, on an output of the picture's shape: the same point
        assert!(near(Projection::default().to_picture([0.25, 0.75], hd, hd), [0.25, 0.75]));
        // a wide picture on a square output: bars above and under it
        assert!(near(Projection::default().to_picture([0.5, 0.25], [1000, 1000], [2000, 1000]), [0.5, 0.0]));
        // a screen hung on its side, turned once: its top left shows the picture's bottom left
        let turned = Projection { turn: 1, ..Default::default() };
        assert!(near(turned.to_picture([0.0, 0.0], tall, hd), [0.0, 1.0]));
        assert!(near(turned.to_picture([1.0, 0.0], tall, hd), [0.0, 0.0]));
        // the right half on a second projector: its middle is three quarters across the picture
        let right = Projection { crop: [0.5, 0.0, 0.5, 1.0], ..Default::default() };
        assert!(near(right.to_picture([0.5, 0.5], hd, hd), [0.75, 0.5]));
        // cropped, turned and pinned at once, there and back
        let all = Projection { crop: [0.1, 0.2, 0.6, 0.5], turn: 3, corners: [[0.1, 0.05], [0.93, 0.12], [0.85, 0.9], [0.02, 0.97]], ..Default::default() };
        for at in [[0.2, 0.3], [0.65, 0.7], [0.1, 0.2]] {
            let there = all.to_output(at, hd, hd);
            let back = all.to_picture(there, hd, hd);
            assert!((back[0] - at[0]).abs() < 1e-4 && (back[1] - at[1]).abs() < 1e-4, "{at:?} came back as {back:?}");
        }
    }

    #[test]
    fn untouched_it_is_the_identity_and_costs_nothing() {
        let p = Projection::default();
        assert!(p.is_identity());
        let h = homography(&p.corners).expect("the square");
        assert!(near(map(&h, [0.25, 0.75]), [0.25, 0.75]));
        // a mask still being drawn (under three points) doesn't count
        let drawing = Projection { masks: vec![vec![[0.1, 0.1], [0.2, 0.1]]], ..Default::default() };
        assert!(drawing.is_identity());
        let pinned = Projection { corners: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.1, 1.0]], ..Default::default() };
        assert!(!pinned.is_identity());
        assert_eq!((p.place(), p.placed([1920, 1080])), ([0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 0.0, 0.0], [1920, 1080]), "all of it, square");
        // a fade at an edge or a bent grid is drawn; the gamma alone changes nothing
        assert!(!Projection { blend: [0.0, 0.1, 0.0, 0.0], ..Default::default() }.is_identity());
        let mut bent = Projection::default();
        bent.grid[4] = [0.5, 0.45];
        assert!(!bent.is_identity());
        assert!(Projection { gamma: 1.8, ..Default::default() }.is_identity());
        // preferences from before edge blending and the grid: none, flat, made for a gamma of 2.2
        let old: Projection = serde_json::from_str(r#"{"corners": [[0, 0], [1, 0], [1, 1], [0, 1]], "masks": [], "soft": 0, "crop": [0, 0, 1, 1], "turn": 0}"#).expect("reads");
        assert_eq!(old, p);
        // the shader is told: the identity, nothing faded, 1 / 2.2, the mesh, the grid flat, and
        // the corners then the grid's five as handles
        let u = p.uniform([1920.0, 1080.0], false, [0.0; 2], None);
        assert_eq!(u[..12], [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        assert_eq!(u[20..28], [0.0, 0.0, 0.0, 0.0, 1.0 / 2.2, MESH as f32, 0.0, 0.0]);
        assert_eq!(u[28..46], *FLAT.as_flattened());
        let handles = 4 * (12 + MAX_MASKS);
        assert_eq!(u[handles..handles + 18], *[SQUARE.as_slice(), &BENDS.map(|k| FLAT[k])].concat().as_flattened());
    }

    #[test]
    fn a_crop_and_a_turn_change_the_shape_kept() {
        // the right half of a 3840 × 1080 picture, on a projector turned on its side
        let p = Projection { crop: [0.5, 0.0, 0.5, 1.0], turn: 1, ..Default::default() };
        assert_eq!(p.placed([3840, 1080]), [1080, 1920]);
        assert_eq!(p.place()[..5], [0.5, 0.0, 0.5, 1.0, 1.0]);
        // a crop past the picture is kept inside it
        let past = Projection { crop: [0.8, -0.2, 0.5, 2.0], turn: 6, ..Default::default() };
        assert_eq!(past.crop(), [0.8, 0.0, 0.19999999, 1.0]);
        assert_eq!(past.place()[4], 2.0);
        // the crop's corner at the far edge: a sliver, not a panic
        let edge = Projection { crop: [1.0, 1.0, 0.5, 0.5], ..Default::default() };
        assert_eq!(edge.crop(), [0.99, 0.99, 0.01, 0.01]);
        // preferences from before crops read as the whole picture
        assert_eq!(serde_json::from_str::<Projection>(r#"{"soft": 0.01}"#).expect("reads").crop, WHOLE);
    }

    #[test]
    fn a_mask_holds_the_points_inside_it() {
        let square = [[0.2, 0.2], [0.6, 0.2], [0.6, 0.6], [0.2, 0.6]];
        assert!(contains(&square, [0.4, 0.4]));
        assert!(!contains(&square, [0.7, 0.4]) && !contains(&square, [0.1, 0.1]));
        // a concave one: the notch is outside
        let notched = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.5, 0.3], [0.0, 1.0]];
        assert!(contains(&notched, [0.2, 0.2]));
        assert!(!contains(&notched, [0.5, 0.8]));
        assert!(!contains(&square[..2], [0.4, 0.2]), "two points mask nothing");
    }

    #[test]
    fn handles_run_over_the_corners_the_grid_then_each_mask() {
        let mut p = Projection { masks: vec![vec![[0.1, 0.1]; 3], vec![[0.5, 0.5]; 4]], ..Default::default() };
        assert_eq!(p.handles().count(), 16);
        assert_eq!((p.mask_of(3), p.mask_of(8), p.mask_of(9), p.mask_of(12)), (None, None, Some(0), Some(1)));
        assert_eq!(p.first_of(1), 12);
        p.move_handle(13, |_| [0.9, 0.9]);
        assert_eq!(p.masks[1][1], [0.9, 0.9]);
        // the shader's uniform: 3 columns, 4 vec4s, the grid, the masks, the points (two to a vec4)
        assert_eq!(p.uniform([1920.0, 1080.0], false, [0.0; 2], None).len(), 4 * (3 + 4 + 5 + MAX_MASKS) + 2 * 70);
    }

    #[test]
    fn a_grid_point_is_dragged_on_the_output_and_goes_with_the_corners() {
        let mut p = Projection { corners: [[0.1, 0.0], [0.9, 0.1], [1.0, 1.0], [0.0, 0.9]], ..Default::default() };
        // the middle, handle 8, dragged to a point on the output: it lands there
        p.move_handle(8, |_| [0.55, 0.6]);
        assert!(near(p.handles().nth(8).expect("the middle"), [0.55, 0.6]));
        // a corner moved: the grid point keeps its place on the picture, so it moves too
        let kept = p.grid[4];
        p.move_handle(2, |c| [c[0] - 0.1, c[1]]);
        assert_eq!(p.grid[4], kept);
        assert!(!near(p.handles().nth(8).expect("the middle"), [0.55, 0.6]));
    }
}
