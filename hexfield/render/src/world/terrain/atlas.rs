//! One bounded, world-space colour map per scene. Resolve the three surrounding
//! hex centres on the triangular lattice, then filter their biome weights.
//! Roads, shoreline, contact shadows and the tactical grid cost no extra passes.
use super::super::building_style::TerrainPalette;
use super::*;
use bevy::asset::RenderAssetUsages;
use bevy::image::{ImageSampler, ImageSamplerDescriptor};
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

const PITCH: f32 = HEX_RADIUS * hexmap::SQRT3;
const MARGIN: f32 = 16.0;

pub(super) struct Atlas {
    origin: Vec2,
    scale: f32,
    width: usize,
    height: usize,
    data: Vec<u8>,
}

fn rgb8(c: [u8; 3]) -> Vec3 {
    Vec3::new(c[0] as f32, c[1] as f32, c[2] as f32)
}
fn sat(x: f32) -> f32 {
    x.clamp(0., 1.)
}

fn noise(p: Vec2) -> f32 {
    let b = p.floor();
    let t = p - b;
    let s = t * t * (3. - 2. * t);
    let x = b.x as i32;
    let z = b.y as i32;
    let a = hash2(x, z) * (1. - s.x) + hash2(x + 1, z) * s.x;
    let b = hash2(x, z + 1) * (1. - s.x) + hash2(x + 1, z + 1) * s.x;
    a + (b - a) * s.y
}

#[derive(Default, Clone, Copy)]
struct Cell {
    tint: Vec3,
    weight: f32,
    water: f32,
    elev: f32,
    roads: u8,
    paved: bool,
    bridge: bool,
    strip: Option<Strip>,
}

// Prefer links with a straight continuation. Both ends rank a shared edge
// identically; remove it only if a stronger two-edge route already exists.
fn road_mask(cache: &TerrainCache, h: Hex) -> u8 {
    let paved = |h| {
        cache
            .index(h)
            .is_some_and(|i| cache.flags[i] & FLAG_ROAD != 0)
    };
    let rank = |a: Hex, b: Hex| {
        let q = b.q - a.q;
        let r = b.r - a.r;
        let straight =
            paved(Hex::new(a.q - q, a.r - r)) as u8 + paved(Hex::new(b.q + q, b.r + r)) as u8;
        (straight, a.min(b), a.max(b))
    };
    let mut mask = 0;
    let ns = h.neighbors();
    for (i, &n) in ns.iter().enumerate() {
        if !paved(n) {
            continue;
        }
        let key = rank(h, n);
        if ![ns[(i + 1) % 6], ns[(i + 5) % 6]]
            .into_iter()
            .any(|via| paved(via) && rank(h, via) > key && rank(n, via) > key)
        {
            mask |= 1 << i;
        }
    }
    mask
}

/// A long solid band of pavement is drawn as one strip, with a clear
/// centreline, shoulders and thresholds instead of a lattice of junctions.
#[derive(Clone, Copy)]
struct Strip {
    origin: Vec2,
    axis: Vec2,
    length: f32,
}
fn paved_strips(cache: &TerrainCache, cells: &mut [Cell]) {
    let paved = |h: Hex| {
        cache
            .index(h)
            .is_some_and(|i| cache.flags[i] & FLAG_ROAD != 0)
    };
    let dense = |h: Hex| paved(h) && h.neighbors().into_iter().filter(|&n| paved(n)).count() >= 5;
    for i in 0..cells.len() {
        if !cells[i].paved {
            continue;
        }
        let h = hexmap::axial_from_offset(i as i32 % cache.cols, i as i32 / cache.cols);
        if !dense(h) {
            continue;
        }
        for (dir, &axis) in DIRS.iter().take(3).enumerate() {
            if dense(h.neighbors()[dir + 3]) {
                continue;
            }
            let mut end = h;
            while dense(end.neighbors()[dir]) {
                end = end.neighbors()[dir];
            }
            if end.distance(h) < 5 {
                continue;
            }
            let strip = Strip {
                origin: hexmap::axial_to_world(h) - axis * PITCH,
                length: (end.distance(h) + 2) as f32 * PITCH,
                axis,
            };
            let mut tile = h;
            loop {
                for n in std::iter::once(tile).chain(tile.neighbors()) {
                    if let Some(j) = cache.index(n) {
                        if cells[j].paved {
                            cells[j].strip = Some(strip);
                        }
                    }
                }
                if tile == end {
                    break;
                }
                tile = tile.neighbors()[dir];
            }
        }
    }
}

impl Strip {
    fn sample(self, p: Vec2, c: Vec3, pal: &TerrainPalette, grain: f32, night: bool) -> Vec3 {
        let along = (p - self.origin).dot(self.axis);
        let across = (p - self.origin).dot(self.axis.perp()).abs();
        let end = along.min(self.length - along);
        let mut base =
            rgb8(pal.road) + Vec3::splat(6. * grain + if across > 9. { 24. } else { 0. });
        let edge = sat(1.5 - (across - 8.7).abs() * 4.);
        let dash = sat(1.5 - across * 3.) * sat((along % 8. - 3.) * 4.);
        let threshold =
            if (2.0..7.0).contains(&end) && across > 1. && across < 8. && across % 1.4 < 0.78 {
                1.
            } else {
                0.
            };
        base = base.lerp(Vec3::new(230., 222., 198.), dash.max(edge).max(threshold));
        if night {
            let d = Vec2::new(across - 9.7, along % 7. - 3.5).length_squared();
            base += Vec3::new(165., 150., 80.) / (0.62 + d * 2.);
        }
        c.lerp(base, sat((12.5 - across) * 2.).min(sat((end + 2.) * 2.)))
    }
}
fn road(mut c: Vec3, d: Vec2, cell: Cell, pal: &TerrainPalette, grain: f32) -> Vec3 {
    let mut dist = d.length_squared();
    let mut along = 0.;
    for (i, dir) in DIRS.into_iter().enumerate() {
        if cell.roads & (1 << i) == 0 {
            continue;
        }
        let t = d.dot(dir).max(0.);
        let dd = (d - dir * t).length_squared();
        if dd < dist {
            dist = dd;
            along = t;
        }
    }
    let s = dist.sqrt();
    let w = if cell.bridge { 2.55 } else { 2.18 };
    let asphalt = rgb8(pal.road);
    let curb = sat((w + 0.8 - s + grain * 0.15) * 1.6);
    c = c.lerp(Vec3::new(165., 151., 123.), curb * 0.84);
    let mut lane = asphalt + Vec3::splat(5. * grain - 7. * sat(1. - (s - 1.).abs() * 4.));
    let stripe = sat(1.42 - (s - w + 0.26).abs() * 9.);
    let dash = sat(1.5 - s * 10.) * sat(((along + 0.2) % (PITCH / 4.) - 1.25) * 8.);
    let marking = if cell.roads.count_ones() > 2 {
        dash * sat(along - 2.)
    } else {
        dash
    };
    lane = lane.lerp(Vec3::new(229., 216., 176.), 0.78 * stripe.max(marking));
    c.lerp(lane, sat((w + 0.10 - s) * 6.))
}
const DIRS: [Vec2; 6] = [
    Vec2::X,
    Vec2::new(0.5, -0.8660254),
    Vec2::new(-0.5, -0.8660254),
    Vec2::NEG_X,
    Vec2::new(-0.5, 0.8660254),
    Vec2::new(0.5, 0.8660254),
];

struct Landscape<'a> {
    cells: Vec<Cell>,
    cache: &'a TerrainCache,
    pal: &'a TerrainPalette,
    night: bool,
}
impl<'a> Landscape<'a> {
    fn new(cache: &'a TerrainCache, pal: &'a TerrainPalette, night: bool) -> Self {
        let mut cells = Vec::with_capacity(cache.flags.len());
        for (i, &f) in cache.flags.iter().enumerate() {
            let mut cell = Cell {
                elev: cache.elevations[i] as f32,
                ..default()
            };
            let h = hexmap::axial_from_offset(i as i32 % cache.cols, i as i32 / cache.cols);
            if let Some(custom) = cache.custom[i] {
                cell.tint = rgb8(custom.color);
                cell.weight = 1.;
            } else if f & FLAG_WATER != 0 {
                cell.water = 1.;
            } else if f & FLAG_OBSTACLE != 0 {
                cell.tint = rgb8(pal.rock);
                cell.weight = 1.;
            } else if f & FLAG_BUILDING != 0 {
                cell.tint = rgb8(pal.building);
                cell.weight = 1.;
            } else if f & FLAG_FOREST != 0 {
                cell.tint = rgb8(pal.forest);
                cell.weight = 1.;
            } else if f & FLAG_ROAD != 0 {
                cell.paved = true;
                cell.roads = road_mask(cache, h);
                cell.bridge = f & FLAG_BRIDGE != 0;
                if cell.bridge && h.neighbors().into_iter().any(|n| cache.is_water(n)) {
                    cell.water = 0.95;
                }
            }
            cells.push(cell);
        }
        paved_strips(cache, &mut cells);
        Self {
            cache,
            cells,
            pal,
            night,
        }
    }

    fn pixel(&self, p: Vec2, grain: f32, line: f32) -> Vec3 {
        let pal = self.pal;
        let r = p.y / (HEX_RADIUS * 1.5);
        let q = p.x / PITCH - r * 0.5;
        let x = q.floor() as i32;
        let z = r.floor() as i32;
        let a = q - x as f32;
        let b = r - z as f32;
        let (corners, weights) = if a + b <= 1. {
            (
                [Hex::new(x, z), Hex::new(x + 1, z), Hex::new(x, z + 1)],
                [1. - a - b, a, b],
            )
        } else {
            (
                [
                    Hex::new(x + 1, z + 1),
                    Hex::new(x, z + 1),
                    Hex::new(x + 1, z),
                ],
                [a + b - 1., 1. - a, 1. - b],
            )
        };
        let mut nearest = 0;
        if weights[1] > weights[nearest] {
            nearest = 1;
        }
        if weights[2] > weights[nearest] {
            nearest = 2;
        }
        let h = corners[nearest];
        let cell = self
            .cache
            .index(h)
            .map(|i| self.cells[i])
            .unwrap_or_default();
        let d = p - hexmap::axial_to_world(h);
        let mut tint = Vec3::ZERO;
        let mut relief = Vec2::ZERO;
        let mut variance = 0.;
        let (mut cover, mut water, mut height, mut sum) = (0., 0., 0., 0.);
        for i in 0..3 {
            let c = self
                .cache
                .index(corners[i])
                .map(|j| self.cells[j])
                .unwrap_or(cell);
            let w = weights[i] * weights[i];
            tint += c.tint * w;
            cover += c.weight * w;
            water += c.water * w;
            height += c.elev * w;
            if c.elev != cell.elev {
                // Project the local height difference onto the uphill axis.
                // Weight by both endpoints to fade the slope at the plateau.
                let diff = c.elev - cell.elev;
                let link = weights[i] * weights[nearest] * 4.;
                relief += (hexmap::axial_to_world(corners[i]) - hexmap::axial_to_world(h))
                    * (diff * link / PITCH);
                variance += diff.abs() * link;
            }
            sum += w;
        }
        let broad = noise(p * 0.026 + Vec2::splat(9.3));
        let mid = noise(p * 0.156);
        let speck = noise(p * 0.83) - 0.5;
        // Broad fields broken up by narrow windrows and patches of exposed soil.
        let furrow = (p.x * 0.21 + p.y * 0.81 + mid * 0.22).rem_euclid(1.);
        let rows = sat((broad - 0.48) * 4.) * (furrow - 0.5);
        let f = sat(broad * 0.96 + mid * 0.39 + speck * 0.19 + rows * 0.19 - 0.18);
        let meadow = rgb8(pal.plain)
            .lerp(rgb8(pal.plain_light), sat(f * 2.))
            .lerp(rgb8(pal.plain_dry), sat(f * 2. - 1.));
        let mut c = meadow.lerp(
            tint / cover.max(0.001),
            sat(cover / sum * 1.48 - 0.08 + speck * 0.2),
        );
        let grade = height / sum;
        c += Vec3::new(5., 3., 2.) * grade;
        c *= 0.94 + mid * 0.12 + speck * 0.17 + grain * 0.124 + rows * 0.11;
        if variance > 0. {
            let light = if self.night {
                Vec2::new(-0.76, 0.65)
            } else {
                Vec2::new(0.8, 0.6)
            };
            let sun = (-relief.dot(light)).clamp(-1., 1.);
            let crag = sat((variance + speck * 0.55 - 0.47) * 1.8);
            let stratum = (grade * 3.0 + mid * 0.6 + speck * 0.28).rem_euclid(1.);
            let stone = rgb8(pal.rock) * (0.79 + stratum * 0.25 + grain * 0.13 + speck * 0.27);
            c = c.lerp(stone, crag * 0.83);
            c *= 1. + sun * 0.29 - crag * 0.08;
        }
        if water > 0. {
            let depth = water / sum + (mid - 0.5) * 0.18 + speck * 0.075;
            let ripples = noise(p * Vec2::new(0.52, 3.8) + mid);
            let glint = sat((ripples - 0.73) * 4.) * (mid + 0.3);
            let sea = rgb8(pal.water)
                + Vec3::new(32., 56., 47.) * sat((1. - depth) * 1.8)
                + Vec3::splat(28. * (mid - 0.5) + 35. * glint + 13. * speck + grain * 3.);
            c = c.lerp(
                Vec3::new(171., 156., 118.) * (0.91 + speck * 0.25 + grain * 0.12),
                sat((depth - 0.19) * 5.),
            );
            c = c.lerp(sea, sat((depth - 0.41) * 15.));
            c += Vec3::splat(sat(1. - (depth - 0.5).abs() * 22.) * (50. + 40. * grain));
        }
        if let Some(strip) = cell.strip {
            c = strip.sample(p, c, pal, grain, self.night);
        } else if cell.paved {
            c = road(c, d, cell, pal, grain);
        }
        if self.night {
            let luma = c.dot(Vec3::new(0.29, 0.56, 0.15));
            c = c.lerp(Vec3::splat(luma), 0.38) * Vec3::new(0.95, 0.90, 1.19);
            if cell.weight > 0. && cell.tint == rgb8(pal.building) {
                let light = (d - Vec2::new(0., 3.25)).length_squared();
                c += Vec3::new(180., 92., 12.) / (0.8 + light * 0.42);
            }
        }
        let edge = PITCH * 0.5 - d.x.abs().max(0.5 * d.x.abs() + 0.8660254 * d.y.abs());
        c + Vec3::new(43., 45., 41.) * sat(1. - edge / line)
    }
}

impl Atlas {
    pub fn bake(cache: &TerrainCache, pal: &TerrainPalette, compact: bool, night: bool) -> Self {
        let (lo, hi) = cache.bounds;
        let span = hi - lo;
        let (limit, density): (f32, f32) = if compact { (2048., 5.) } else { (3072., 8.) };
        let scale = density.min((limit - 2. * MARGIN) / span.max_element());
        let size = ((span * scale + 2. * MARGIN) / 8.).ceil().as_uvec2() * 8;
        let (width, height) = (size.x as usize, size.y as usize);
        let origin = lo - MARGIN / scale;
        let land = Landscape::new(cache, pal, night);
        let mut data = vec![255u8; width * height * 4];
        let workers = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(4);
        let rows = height.div_ceil(workers);
        std::thread::scope(|scope| {
            for (k, block) in data.chunks_mut(width * 4 * rows).enumerate() {
                let land = &land;
                scope.spawn(move || {
                    for (r, row) in block.chunks_exact_mut(width * 4).enumerate() {
                        let y = r + k * rows;
                        for (x, px) in row.chunks_exact_mut(4).enumerate() {
                            let p = origin + (Vec2::new(x as f32, y as f32) + 0.5) / scale;
                            let grain = hash2(x as i32, y as i32) * 2. - 1.;
                            let c = land.pixel(p, grain, 0.14_f32.max(0.9 / scale));
                            px[..3].copy_from_slice(&[c.x as u8, c.y as u8, c.z as u8]);
                        }
                    }
                });
            }
        });
        Self {
            origin,
            scale,
            width,
            height,
            data,
        }
    }

    /// Soft ellipse/rectangle stamps projected onto the actual terrain surface.
    pub fn shade(&mut self, center: Vec2, radii: Vec2, amount: f32, rect: bool) {
        let p = (center - self.origin) * self.scale;
        let r = radii * self.scale;
        let lo = (p - r).max(Vec2::ZERO).as_uvec2();
        let hi = (p + r)
            .ceil()
            .as_uvec2()
            .min(UVec2::new(self.width as u32, self.height as u32));
        for y in lo.y..hi.y {
            for x in lo.x..hi.x {
                let v = ((Vec2::new(x as f32, y as f32) + 0.5 - p) / r).abs();
                let t = if rect {
                    v.max_element()
                } else {
                    v.length_squared()
                };
                let a = amount * sat((1. - t) * if rect { 4. } else { 1.6 });
                let i = 4 * (y as usize * self.width + x as usize);
                // Accumulate strongest occlusion in scratch alpha. Overlapping
                // canopies must not multiply each other down to black.
                self.data[i + 3] = self.data[i + 3].min(((1. - a) * 255.) as u8);
            }
        }
    }

    pub fn uv(&self, p: Vec2) -> [f32; 2] {
        ((p - self.origin) * self.scale / Vec2::new(self.width as f32, self.height as f32))
            .to_array()
    }

    pub fn image(mut self) -> Image {
        for pixel in self.data.chunks_exact_mut(4) {
            if pixel[3] == 255 {
                continue;
            }
            let amount = 1. - pixel[3] as f32 / 255.;
            for (ch, f) in pixel[..3].iter_mut().zip([1., 0.91, 0.72]) {
                *ch = (*ch as f32 * (1. - amount * f)) as u8;
            }
            pixel[3] = 255;
        }
        // UV (0,0) is reserved for vertex-coloured props in the same draw.
        for row in self.data.chunks_exact_mut(self.width * 4).take(8) {
            row[..32].fill(255);
        }
        let mut image = Image::new(
            Extent3d {
                width: self.width as u32,
                height: self.height as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            self.data,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::RENDER_WORLD,
        );
        let bytes = image.data.as_mut().unwrap();
        let (mut w, mut h) = (self.width, self.height);
        bytes.reserve(bytes.len() / 3);
        // Each mip follows the previous one. Limit to 8:1 minification to
        // preserve the neutral corner and thin road markings at overview zoom.
        for _ in 0..3 {
            let start = bytes.len() - w * h * 4;
            for y in 0..h / 2 {
                for x in 0..w / 2 {
                    let i = start + 4 * (2 * y * w + 2 * x);
                    for k in i..i + 3 {
                        bytes.push(
                            ((bytes[k] as u16
                                + bytes[k + 4] as u16
                                + bytes[k + w * 4] as u16
                                + bytes[k + w * 4 + 4] as u16
                                + 2)
                                / 4) as u8,
                        );
                    }
                    bytes.push(255);
                }
            }
            w /= 2;
            h /= 2;
            image.texture_descriptor.mip_level_count += 1;
        }
        image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor::linear());
        image
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn junctions_connect_in_both_directions_across_chunks() {
        let mut map = MapView {
            cols: 25,
            rows: 25,
            ..default()
        };
        let center = hexmap::axial_from_offset(12, 12);
        for mask in 1..64 {
            map.roads.clear();
            map.roads.insert(center);
            for (i, h) in center.neighbors().into_iter().enumerate() {
                if mask & (1 << i) != 0 {
                    map.roads.insert(h);
                }
            }
            let cache = TerrainCache::build(1, &map);
            let mut reached = vec![center];
            let mut k = 0;
            while k < reached.len() {
                let h = reached[k];
                for (i, n) in h.neighbors().into_iter().enumerate() {
                    if road_mask(&cache, h) & (1 << i) == 0 {
                        continue;
                    }
                    assert_ne!(road_mask(&cache, n) & (1 << ((i + 3) % 6)), 0);
                    if !reached.contains(&n) {
                        reached.push(n);
                    }
                }
                k += 1;
            }
            assert_eq!(reached.len(), map.roads.len());
        }
    }

    #[test]
    fn broad_continuous_pavement_has_one_axis() {
        let mut map = MapView {
            cols: 16,
            rows: 5,
            ..default()
        };
        for r in 1..=3 {
            for c in 1..=14 {
                map.roads.insert(hexmap::axial_from_offset(c, r));
            }
        }
        let cache = TerrainCache::build(1, &map);
        let mut cells: Vec<_> = cache
            .flags
            .iter()
            .map(|f| Cell {
                paved: f & FLAG_ROAD != 0,
                ..default()
            })
            .collect();
        paved_strips(&cache, &mut cells);
        for r in 1..=3 {
            let i = cache.index(hexmap::axial_from_offset(9, r)).unwrap();
            assert_eq!(cells[i].strip.unwrap().axis, Vec2::X);
        }
    }

    #[test]
    fn atlas_is_repeatable_and_all_mips_keep_a_neutral_prop_texel() {
        let mut map = MapView {
            cols: 5,
            rows: 4,
            ..default()
        };
        map.water.insert(Hex::new(1, 1));
        let cache = TerrainCache::build(1, &map);
        let pal = TerrainPalette {
            water: [20, 90, 120],
            rock: [120; 3],
            forest: [50; 3],
            building: [125; 3],
            road: [70; 3],
            plain: [95; 3],
            plain_light: [125; 3],
            plain_dry: [150; 3],
        };
        for compact in [false, true] {
            let mut a = Atlas::bake(&cache, &pal, compact, false);
            let mut b = Atlas::bake(&cache, &pal, compact, false);
            for atlas in [&mut a, &mut b] {
                atlas.shade(Vec2::ZERO, Vec2::splat(3.), 0.4, false);
            }
            a.shade(Vec2::ZERO, Vec2::splat(3.), 0.4, false);
            let (w, h) = (a.width, a.height);
            let data = a.image().data.unwrap();
            assert_eq!(data, b.image().data.unwrap());
            let mut start = 0;
            for level in 0..4 {
                assert_eq!(&data[start..start + 4], &[255; 4]);
                start += (w >> level) * (h >> level) * 4;
            }
            assert_eq!(start, data.len());
        }
    }
}
