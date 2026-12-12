use slot_gfx::Draw;
use std::f32::consts::{FRAC_PI_2, PI};

use crate::shelf::BoxFaceTextures;

struct Face {
    corners: [[f32; 2]; 4],
    depth: [f32; 4],
    tex: slot_gfx::TexId,
    uv: [f32; 4],
}

/// A solid patch inside the flap artwork's coloured band.
const FLAP_SPINE_UV: [f32; 4] = [0.25, 0.05, 0.5, 0.2];

struct Projection {
    left: f32,
    right: f32,
    front: f32,
    height: f32,
    camera: f32,
    sin: f32,
    cos: f32,
}

struct ProjectedEdges {
    spine_back: f32,
    spine_front: f32,
    front_edge: f32,
    back_edge: f32,
}

impl ProjectedEdges {
    fn spine_visible(&self) -> bool {
        self.spine_front > self.spine_back
    }

    fn front_visible(&self) -> bool {
        self.front_edge > self.spine_front
    }

    fn back_visible(&self) -> bool {
        self.spine_back > self.back_edge
    }

    fn bounds(&self) -> (f32, f32) {
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        for (visible, a, b) in [
            (self.spine_visible(), self.spine_back, self.spine_front),
            (self.front_visible(), self.spine_front, self.front_edge),
            (self.back_visible(), self.back_edge, self.spine_back),
        ] {
            if visible {
                min = min.min(a).min(b);
                max = max.max(a).max(b);
            }
        }
        (min, max)
    }
}

impl Projection {
    fn new((width, height, depth): (f32, f32, f32), angle: f32) -> Self {
        let (sin, cos) = angle.clamp(0.0, PI).sin_cos();
        Self {
            left: -depth / 2.0,
            right: width - depth / 2.0,
            front: depth / 2.0,
            height,
            camera: width.max(height).max(depth) * 4.0,
            sin,
            cos,
        }
    }

    fn distance(&self, x: f32, z: f32) -> f32 {
        // The red pivot is halfway between front and back, half a depth from the spine.
        let rz = -x * self.sin + z * self.cos;
        self.camera - rz + self.front * (self.cos.abs() + self.sin)
    }

    fn point(&self, x: f32, y: f32, z: f32) -> [f32; 2] {
        let rx = x * self.cos + z * self.sin;
        let factor = self.camera / self.distance(x, z);
        [rx * factor, y * factor]
    }

    fn edges(&self) -> ProjectedEdges {
        ProjectedEdges {
            spine_front: self.point(self.left, 0.0, self.front)[0],
            spine_back: self.point(self.left, 0.0, -self.front)[0],
            front_edge: self.point(self.right, 0.0, self.front)[0],
            back_edge: self.point(self.right, 0.0, -self.front)[0],
        }
    }
}

fn faces(textures: BoxFaceTextures, p: &Projection, rolled: bool) -> Vec<Face> {
    let (left, right, front) = (p.left, p.right, p.front);
    let back = -front;
    let quad = |a: (f32, f32), b: (f32, f32), tex, uv| Face {
        corners: [
            p.point(a.0, -p.height / 2.0, a.1),
            p.point(b.0, -p.height / 2.0, b.1),
            p.point(b.0, p.height / 2.0, b.1),
            p.point(a.0, p.height / 2.0, a.1),
        ],
        depth: [
            p.distance(a.0, a.1) / p.camera,
            p.distance(b.0, b.1) / p.camera,
            p.distance(b.0, b.1) / p.camera,
            p.distance(a.0, a.1) / p.camera,
        ],
        tex,
        uv,
    };
    let full = [0.0, 0.0, 1.0, 1.0];
    let mut result = Vec::with_capacity(2);
    // A projected face reverses winding when it turns away from the camera.
    let edges = p.edges();
    if edges.spine_visible() {
        let (tex, uv) = match textures.flap.filter(|_| textures.bottom_side && !rolled) {
            Some(flap) => (flap, FLAP_SPINE_UV),
            None => (textures.side, full),
        };
        let mut spine = quad((left, back), (left, front), tex, uv);
        if rolled {
            // The side art's long top edge joins the front, its left end at the top.
            spine.corners.rotate_left(1);
            spine.depth.rotate_left(1);
        }
        result.push(spine);
    }
    if edges.front_visible() {
        let mut front_face = quad((left, front), (right, front), textures.front, full);
        if rolled {
            // The front art is turned a quarter clockwise on the portrait face.
            front_face.corners.rotate_left(1);
            front_face.depth.rotate_left(1);
        }
        result.push(front_face);
    }
    if edges.back_visible() && textures.back != textures.front {
        // Back art is read from the free edge toward the spine.
        result.push(quad((right, back), (left, back), textures.back, full));
    }
    result
}

/// Projected width of a box rotated about its spine-side pivot.
pub fn box_rotation_width(size: (f32, f32, f32), angle: f32) -> f32 {
    let (min, max) = Projection::new(size, angle).edges().bounds();
    max - min
}

/// Draws a box centered horizontally at `center`, with its pivot at `center[1]`.
pub fn draw_rotated_box(
    textures: BoxFaceTextures,
    size: (f32, f32, f32),
    angle: f32,
    center: [f32; 2],
    alpha: f32,
    out: &mut Vec<Draw>,
) {
    let projection = Projection::new(size, angle);
    let (min, max) = projection.edges().bounds();
    let x = center[0] - (min + max) / 2.0;
    for face in faces(textures, &projection, false) {
        out.push(Draw::PerspectiveQuad {
            corners: face.corners.map(|p| [p[0] + x, p[1] + center[1]]),
            depth: face.depth,
            tex: face.tex,
            uv: face.uv,
            alpha,
        });
    }
}

/// Faces of a box lying on its side, as seen once rolled a quarter clockwise.
///
/// `roll` runs from 0 (upright, front landscape) to 1 (rolled, front portrait).
/// The art the viewer sees on the left edge when rolled is `side`, the bottom face.
fn rolled_faces(
    textures: BoxFaceTextures,
    size: (f32, f32, f32),
    yaw: f32,
    roll: f32,
) -> (Vec<Face>, [f32; 4]) {
    let (width, height, depth) = size;
    let projection = Projection::new((height, width, depth), yaw);
    let mut result = faces(textures, &projection, true);
    let (sin, cos) = (-FRAC_PI_2 * (1.0 - roll.clamp(0.0, 1.0))).sin_cos();
    let mut bounds = [
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    ];
    for face in &mut result {
        for corner in &mut face.corners {
            let [x, y] = *corner;
            *corner = [x * cos - y * sin, x * sin + y * cos];
            bounds = [
                bounds[0].min(corner[0]),
                bounds[1].min(corner[1]),
                bounds[2].max(corner[0]),
                bounds[3].max(corner[1]),
            ];
        }
    }
    (result, bounds)
}

/// Projected width and height of a box rolled by `roll` and turned by `yaw`.
pub fn box_rolled_size(
    textures: BoxFaceTextures,
    size: (f32, f32, f32),
    yaw: f32,
    roll: f32,
) -> (f32, f32) {
    let (_, b) = rolled_faces(textures, size, yaw, roll);
    if b[0] > b[2] {
        return (0.0, 0.0);
    }
    (b[2] - b[0], b[3] - b[1])
}

/// Draws a box rolled a quarter clockwise onto its bottom face, centred on `center`.
///
/// The box is `size` upright. With `roll` at 1 it stands on its long edge, front
/// portrait, and `yaw` turns it about its vertical axis as in `draw_rotated_box`.
pub fn draw_rolled_box(
    textures: BoxFaceTextures,
    size: (f32, f32, f32),
    yaw: f32,
    roll: f32,
    center: [f32; 2],
    alpha: f32,
    out: &mut Vec<Draw>,
) {
    let (result, b) = rolled_faces(textures, size, yaw, roll);
    let offset = [
        center[0] - (b[0] + b[2]) / 2.0,
        center[1] - (b[1] + b[3]) / 2.0,
    ];
    for face in result {
        out.push(Draw::PerspectiveQuad {
            corners: face.corners.map(|p| [p[0] + offset[0], p[1] + offset[1]]),
            depth: face.depth,
            tex: face.tex,
            uv: face.uv,
            alpha,
        });
    }
}

/// Projected width and height of a bottom-side box on the shelf at turn `angle`.
pub fn box_tilt_size(textures: BoxFaceTextures, size: (f32, f32, f32), angle: f32) -> (f32, f32) {
    box_rolled_size(textures, size, angle, angle / FRAC_PI_2)
}

/// Draws a bottom-side box on the shelf: its side stands upright and, as the
/// box turns to the front, it rolls so the front ends right-side up.
pub fn draw_tilted_box(
    textures: BoxFaceTextures,
    size: (f32, f32, f32),
    angle: f32,
    center: [f32; 2],
    alpha: f32,
    out: &mut Vec<Draw>,
) {
    draw_rolled_box(textures, size, angle, angle / FRAC_PI_2, center, alpha, out);
}
