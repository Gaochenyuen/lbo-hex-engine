//! Low-poly silhouettes with baked light. Object positions also drive shadow
//! stamps, so shadows match across chunk boundaries even with shadow maps off.
use super::super::terrain_style::Decor;
use super::atlas::Atlas;
use super::*;
use crate::mesh_kit::rgb;

fn at(p: Vec2, y: f32) -> Vec3 {
    Vec3::new(p.x, y, p.y)
}
fn tone(color: Color, k: f32) -> Color {
    let s = color.to_linear();
    Color::linear_rgb(s.red * k, s.green * k, s.blue * k)
}

// Irregular stepped crown or fractured slab, with a cool shaded base and a
// warmer top. The bottom ring is buried or hidden by the lower whorl.
fn crown(m: &mut MeshBuilder, p: Vec3, size: Vec3, seed: f32, c: Color, shape: f32, n: usize) {
    let point = |i: usize| {
        let a = std::f32::consts::TAU * (seed + i as f32 / n as f32);
        let j = hash2((seed * 4000.) as i32, i as i32);
        let v = Vec3::new(a.cos(), 0., a.sin()) * (0.78 + j * 0.36);
        (
            p + size * (v + Vec3::Y * (j * 0.18)),
            p + size * (v * shape + Vec3::Y * (0.56 + j * 0.22)),
        )
    };
    let tip = p + size * Vec3::new(0.18 * seed, 1., -0.16);
    // Share two rings of vertices instead of emitting four vertices per
    // side plus three per cap. A projected light gradient keeps forms legible.
    let mut vertices = [(Vec3::ZERO, Vec3::Y, c); 15];
    for i in 0..n {
        let (lo, hi) = point(i);
        let mut radial = lo - p;
        radial.y = 0.;
        radial = radial.normalize_or_zero();
        let sun = radial.dot(Vec3::new(0.8, 0., 0.6));
        vertices[i] = (lo, radial, tone(c, 0.55 + 0.18 * sun));
        vertices[n + i] = (
            hi,
            (radial + Vec3::Y).normalize_or_zero(),
            tone(c, 1.1 + 0.4 * sun),
        );
    }
    vertices[n * 2] = (tip, Vec3::Y, tone(c, 1.55));
    let n = n as u32;
    m.append_indexed(
        vertices.into_iter().take((n * 2 + 1) as usize),
        (0..n).flat_map(|i| {
            let j = (i + 1) % n;
            [i, n + i, n + j, i, n + j, j, n + i, 2 * n, n + j]
        }),
    );
}
fn tree(m: &mut MeshBuilder, p: Vec3, s: f32, j: f32, compact: bool) {
    let pine = j < 0.54;
    let leaf = if pine {
        if j < 0.26 {
            0x365b48
        } else {
            0x3c6348
        }
    } else if j < 0.80 {
        0x688446
    } else {
        0x82994e
    };
    let leaf = rgb(leaf);
    let n = if compact { 5 } else { 7 };
    m.cylinder_open(p + Vec3::Y * s * 0.76, 0.17 * s, 1.7 * s, 4, rgb(0x56402f));
    if pine {
        for k in 0..if compact { 2 } else { 3 } {
            let t = k as f32 / if compact { 1. } else { 2. };
            let w = (2.05 - 0.76 * t) * s;
            let rise = 3.4;
            crown(
                m,
                p + Vec3::Y * (1.05 + t * 2.6) * s,
                Vec3::new(w, rise * s, w),
                j + 0.3 * t,
                tone(leaf, 0.75 + 0.55 * t),
                0.36,
                n,
            );
        }
    } else {
        crown(
            m,
            p + Vec3::Y * s * 1.42,
            Vec3::new(2.38, 4.32, 2.25) * s,
            j,
            leaf,
            0.79,
            n,
        );
        if !compact {
            crown(
                m,
                p + Vec3::new(1.1, 2.6, 0.48) * s,
                Vec3::new(1.45, 2.46, 1.55) * s,
                j + 0.2,
                tone(leaf, 1.2),
                0.72,
                5,
            );
        }
    }
}

pub(super) struct Scenery<'a> {
    pub atlas: &'a mut Atlas,
    pub compact: bool,
    pub night: bool,
}

impl Scenery<'_> {
    pub fn cell(&mut self, m: &mut MeshBuilder, cache: &TerrainCache, h: Hex, i: usize) {
        let p = hexmap::axial_to_world(h);
        let y = cache.center_y[i];
        let flags = cache.flags[i];
        let (x, z) = hexmap::axial_to_offset(h);
        let seed = hash2(x + 31, z + 17);
        let cast = if self.night {
            Vec2::new(0.83, -0.71)
        } else {
            Vec2::new(-0.74, -0.55)
        };
        if let Some(top) = cache.roof_y_at(h) {
            let extent = super::super::buildings::footprint(h);
            self.atlas
                .shade(p + cast * (top - y) * 0.68, extent + 1.05, 0.4, true);
            self.atlas.shade(p, extent + 1., 0.38, true);
            // Concrete coping and service units sit to the side of the
            // playable roof centre. All trims share the opaque terrain batch.
            // A single strip per edge suffices for the parapet cap.
            let color = rgb(0xc9c4af);
            for side in [-1., 1.] {
                for axis in [Vec2::X, Vec2::Y] {
                    let offset = axis * extent * side;
                    let tangent = axis.perp() * (extent + 0.08);
                    let q = p + offset;
                    m.quad(
                        [
                            at(q - tangent - axis * 0.10, top + 0.045),
                            at(q + tangent - axis * 0.10, top + 0.045),
                            at(q + tangent + axis * 0.10, top + 0.045),
                            at(q - tangent + axis * 0.10, top + 0.045),
                        ],
                        Vec3::Y,
                        color,
                    );
                }
            }
            let q = p + Vec2::new(
                (extent.x - 1.12) * if seed < 0.5 { -1. } else { 1. },
                if seed < 0.27 || seed > 0.73 {
                    -1.16
                } else {
                    1.16
                },
            );
            if seed > 0.39 {
                m.box_(
                    at(q, top + 0.26),
                    Vec3::new(1.26, 0.54, 1.38),
                    rgb(0xaca997),
                );
                if !self.compact {
                    m.box_(at(q, top + 0.55), Vec3::new(0.9, 0.06, 0.98), rgb(0x424d50));
                    m.box_(
                        at(q + cast * 0.35, top + 0.008),
                        Vec3::new(1.46, 0.014, 1.55),
                        rgb(0x454742),
                    );
                }
            } else {
                let center = q.with_y(p.y);
                // Long, blue-grey rooflights on the opposite variant.
                let a = Vec2::new(0.58, 0.);
                let b = Vec2::new(0., 1.86);
                m.quad(
                    [
                        center - a - b,
                        center - a + b,
                        center + a + b,
                        center + a - b,
                    ]
                    .map(|s| at(s, top + 0.04)),
                    Vec3::Y,
                    rgb(0x395966),
                );
                for k in [-1., 0., 1.] {
                    let d = center + b * k * 0.65;
                    let r = Vec2::Y * 0.065;
                    m.quad(
                        [d - a - r, d - a + r, d + a + r, d + a - r].map(|s| at(s, top + 0.06)),
                        Vec3::Y,
                        color,
                    );
                }
            }
            if !self.compact {
                m.box_(
                    at(p + Vec2::Y * extent.y, top - 2.5),
                    Vec3::new(2.8, 0.15, 1.05),
                    rgb(0xb9af90),
                );
            }
            return;
        }
        let decor = cache.custom[i].map(|c| c.decor).unwrap_or_else(|| {
            if flags & FLAG_FOREST != 0 {
                Decor::Tree
            } else if flags & FLAG_OBSTACLE != 0 {
                Decor::Rock
            } else {
                Decor::None
            }
        });
        if decor != Decor::None {
            let count = if self.compact { 4 } else { 6 };
            for k in 0..count {
                let j = hash2(x * 19 + 13 * k + 1, z * 7 + 5 * k);
                let a = seed * std::f32::consts::TAU + k as f32 * 2.4;
                let off = Vec2::from_angle(a) * (if k == 0 { 0.66 } else { 2.55 + 0.95 * j });
                let q = p + off;
                let s = (0.68 + 0.46 * hash2(x + 41 * k, z + 7 * k + 1))
                    * if k < 4 { 1. } else { 0.56 };
                if decor == Decor::Tree {
                    self.atlas
                        .shade(q + cast * 3.6 * s, Vec2::new(2.96, 2.65) * s, 0.39, false);
                    self.atlas.shade(q, Vec2::splat(2.24 * s), 0.37, false);
                    tree(m, at(q, y - 0.04), s, j, self.compact);
                } else {
                    let w = s * if k == 0 { 3.1 } else { 1.86 };
                    self.atlas
                        .shade(q + cast * w, Vec2::splat(w * 1.52), 0.49, false);
                    let rock = if j < 0.4 {
                        rgb(0x827d72)
                    } else {
                        rgb(0xa79d87)
                    };
                    crown(
                        m,
                        at(q, y - w * 0.4),
                        Vec3::new(w, w * (1.14 + j * 0.64), w * 0.82),
                        j,
                        rock,
                        0.72,
                        if self.compact { 5 } else { 7 },
                    );
                }
            }
        } else if flags & FLAG_BRIDGE != 0 && flags & FLAG_ROAD != 0 {
            let axis = h
                .neighbors()
                .into_iter()
                .filter(|n| {
                    cache
                        .index(*n)
                        .is_some_and(|j| cache.flags[j] & FLAG_ROAD != 0)
                })
                .max_by_key(|n| cache.is_bridge(*n))
                .map(|n| (hexmap::axial_to_world(n) - p).normalize())
                .unwrap_or(Vec2::X);
            for side in [-1., 1.] {
                let q = p + axis.perp() * side * 2.52;
                let rot = Quat::from_rotation_y(-axis.to_angle());
                m.box_rot(
                    at(q, y + 0.29),
                    Vec3::new(10.42, 0.65, 0.29),
                    rot,
                    rgb(0xb9b7a8),
                );
                for k in [-1., 0., 1.] {
                    m.box_rot(
                        at(q + axis * k * 4.85, y + 0.52),
                        Vec3::new(0.36, 0.5, 0.38),
                        rot,
                        rgb(0x4b5453),
                    );
                }
            }
        } else if flags == 0 && cache.custom[i].is_none() && seed > 0.44 {
            // Low meadow clumps leave the centre free for pieces.
            let base = p + Vec2::from_angle(seed * 17.) * 2.86;
            for k in 0..if self.compact { 2 } else { 5 } {
                let j = hash2(x + 29 * k, z + 31);
                let q = base + Vec2::from_angle(k as f32 * 2.4) * j;
                let w = 0.18 + j * 0.34;
                self.atlas
                    .shade(q + cast * w, Vec2::splat(w * 1.65), 0.35, false);
                let color = if j < 0.66 {
                    rgb(0x74843d)
                } else {
                    rgb(0xb8aa5f)
                };
                for a in [0., 2., 4.] {
                    let d = Vec2::from_angle(a + j) * w;
                    m.tri(
                        [
                            at(q - d * 0.5, y),
                            at(q + d * 0.5, y),
                            at(q + d.perp() * 0.52, y + w * 1.26),
                        ],
                        Vec3::Y,
                        color,
                    );
                }
            }
        }
    }
}
