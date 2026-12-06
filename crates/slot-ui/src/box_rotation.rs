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

fn faces(textures: BoxFaceTextures, p: &Projection) -> Vec<Face> {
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
        let (tex, uv) = match textures.flap.filter(|_| textures.bottom_side) {
            Some(flap) => (flap, FLAP_SPINE_UV),
            None => (textures.side, full),
        };
        result.push(quad((left, back), (left, front), tex, uv));
    }
    if edges.front_visible() {
        result.push(quad((left, front), (right, front), textures.front, full));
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
    for face in faces(textures, &projection) {
        out.push(Draw::PerspectiveQuad {
            corners: face.corners.map(|p| [p[0] + x, p[1] + center[1]]),
            depth: face.depth,
            tex: face.tex,
            uv: face.uv,
            alpha,
        });
    }
}

/// Tipping projection for boxes whose `side` art is the bottom face: the front
/// swings up about the box centre until the bottom faces the viewer.
struct Tilt {
    size: (f32, f32, f32),
    camera: f32,
    sin: f32,
    cos: f32,
}

impl Tilt {
    fn new(size: (f32, f32, f32), angle: f32) -> Self {
        let (sin, cos) = angle.clamp(0.0, FRAC_PI_2).sin_cos();
        Self {
            size,
            camera: size.0.max(size.1).max(size.2) * 4.0,
            sin,
            cos,
        }
    }

    fn corner(&self, x: f32, y: f32, z: f32) -> ([f32; 2], f32) {
        let (ry, rz) = (y * self.cos - z * self.sin, y * self.sin + z * self.cos);
        let distance = self.camera - rz + self.size.2 / 2.0;
        let factor = self.camera / distance;
        ([x * factor, ry * factor], distance / self.camera)
    }

    fn faces(&self, textures: BoxFaceTextures) -> Vec<Face> {
        let (w, h, d) = (self.size.0 / 2.0, self.size.1 / 2.0, self.size.2 / 2.0);
        let face = |points: [(f32, f32, f32); 4], tex| {
            let projected = points.map(|(x, y, z)| self.corner(x, y, z));
            Face {
                corners: projected.map(|(p, _)| p),
                depth: projected.map(|(_, depth)| depth),
                tex,
                uv: [0.0, 0.0, 1.0, 1.0],
            }
        };
        let mut result = Vec::with_capacity(2);
        if self.cos > 1e-4 {
            result.push(face(
                [(-w, -h, d), (w, -h, d), (w, h, d), (-w, h, d)],
                textures.front,
            ));
        }
        if self.sin > 1e-4 {
            // The bottom art is stored turned a quarter clockwise, with its right edge at the front.
            result.push(face(
                [(-w, h, -d), (-w, h, d), (w, h, d), (w, h, -d)],
                textures.side,
            ));
        }
        result
    }

    fn bounds(&self) -> [f32; 4] {
        let (w, h, d) = (self.size.0 / 2.0, self.size.1 / 2.0, self.size.2 / 2.0);
        let mut b = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for x in [-w, w] {
            for y in [-h, h] {
                for z in [-d, d] {
                    let ([px, py], _) = self.corner(x, y, z);
                    b = [b[0].min(px), b[1].min(py), b[2].max(px), b[3].max(py)];
                }
            }
        }
        b
    }
}

/// Projected width and height of a bottom-hinged box tipped by `angle`.
pub fn box_tilt_size(size: (f32, f32, f32), angle: f32) -> (f32, f32) {
    let b = Tilt::new(size, angle).bounds();
    (b[2] - b[0], b[3] - b[1])
}

/// Draws a bottom-hinged box tipped by `angle`, centred on `center`.
pub fn draw_tilted_box(
    textures: BoxFaceTextures,
    size: (f32, f32, f32),
    angle: f32,
    center: [f32; 2],
    alpha: f32,
    out: &mut Vec<Draw>,
) {
    let tilt = Tilt::new(size, angle);
    let b = tilt.bounds();
    let offset = [
        center[0] - (b[0] + b[2]) / 2.0,
        center[1] - (b[1] + b[3]) / 2.0,
    ];
    for face in tilt.faces(textures) {
        out.push(Draw::PerspectiveQuad {
            corners: face.corners.map(|p| [p[0] + offset[0], p[1] + offset[1]]),
            depth: face.depth,
            tex: face.tex,
            uv: face.uv,
            alpha,
        });
    }
}
