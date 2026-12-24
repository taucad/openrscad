//! Primitive tessellation, including the bit-exact fragment formula.
//!
//! Geometry compatibility with OpenSCAD hinges on the fragment count formula
//! and the exact vertex placement of curved primitives, so these are
//! reconstructed carefully from the documented behavior.

use crate::mesh::{cross, norm, sub, Mesh};
use manifold_rust::{linalg::Vec2, polygon::triangulate_idx, types::PolyVert};
use openrscad_ir::FragmentSpec;
use std::collections::HashMap;
use std::f64::consts::PI;

/// OpenSCAD's `GRID_FINE` threshold below which a primitive collapses to the
/// minimum 3 fragments.
const GRID_FINE: f64 = 0.000_000_953_674_316_406_25;

/// Number of fragments in a full circle of radius `r`, given `$fn/$fa/$fs`.
pub fn fragments(r: f64, f: FragmentSpec) -> u32 {
    if r < GRID_FINE || f.fn_.is_nan() || f.fn_.is_infinite() {
        return 3;
    }
    if f.fn_ > 0.0 {
        return if f.fn_ >= 3.0 { f.fn_ as u32 } else { 3 };
    }
    let n = (360.0 / f.fa).min(r * 2.0 * PI / f.fs).max(5.0).ceil();
    n as u32
}

/// A point on a circle of `n` fragments, `i`-th fragment, radius `r`.
fn circle_point(r: f64, i: u32, n: u32) -> [f64; 2] {
    let phi = (2.0 * PI * i as f64) / n as f64;
    [r * libm::cos(phi), r * libm::sin(phi)]
}

/// Build a mesh from explicit points and (possibly polygonal) faces.
///
/// OpenSCAD orders face vertices clockwise as seen from outside; our mesh
/// convention is counter-clockwise (outward normal by the right-hand rule), so
/// each emitted triangle reverses the face's winding. Convex faces retain the
/// historical fan (and therefore its stable triangle order); simple concave
/// faces are projected to their dominant 2D plane and triangulated with earcut.
/// Invalid indices and degenerate, self-intersecting, or materially non-planar
/// faces are skipped rather than leaving unsafe triangle references in the mesh,
/// unless the surface has gaps without them and [`cover_face`] closes more.
///
/// A closed surface whose faces all look inwards is turned outwards: libraries make one from a
/// profile given in the other direction, and OpenSCAD's booleans treat both alike.
pub fn polyhedron(points: &[[f64; 3]], faces: &[Vec<u32>]) -> Mesh {
    let mut mesh = surface(points, faces);
    // Judged once equal corners are one, so that a surface too small to have a side left is not
    // taken for a closed one.
    if mesh.welded(1e-7).signed_volume() < 0.0 && unpaired_sides(&mesh) == 0 {
        mesh.flip_winding();
    }
    mesh
}

fn surface(points: &[[f64; 3]], faces: &[Vec<u32>]) -> Mesh {
    let mut tris = Vec::new();
    let mut whole = true;
    for face in faces {
        let made = triangulate_face(points, face);
        // Every polygon has two triangles fewer than corners. With less, a side of it is missing.
        whole &= made.len() + 2 == face.len();
        tris.extend(made);
    }
    let mesh = Mesh {
        verts: points.to_vec(),
        tris,
    };
    if whole {
        return mesh;
    }
    let gaps = unpaired_sides(&mesh);
    if gaps == 0 {
        return mesh;
    }
    let covered = Mesh {
        verts: points.to_vec(),
        tris: faces.iter().flat_map(|f| cover_face(points, f)).collect(),
    };
    if unpaired_sides(&covered) < gaps {
        covered
    } else {
        mesh
    }
}

/// Sides of triangles with no triangle on the other side, once equal corners are one.
fn unpaired_sides(mesh: &Mesh) -> usize {
    let mut sides: HashMap<(u32, u32), i32> = HashMap::new();
    for t in mesh.welded(1e-7).tris {
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            *sides.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
        }
    }
    sides.values().filter(|n| **n != 0).count()
}

/// Triangulate a face so that each of its sides belongs to one triangle, whatever its shape: with
/// corners on one line, no area, a bridge to a hole that is walked twice, or slightly bent.
/// Libraries such as BOSL2 make such faces, and a surface that lacks one of them is not a solid.
fn cover_face(points: &[[f64; 3]], face: &[u32]) -> Vec<[u32; 3]> {
    let valid = |id: &u32| {
        points
            .get(*id as usize)
            .is_some_and(|p| p.iter().all(|x| x.is_finite()))
    };
    if face.len() < 3 || !face.iter().all(valid) {
        return Vec::new();
    }
    let at = |i: usize| points[face[i % face.len()] as usize];
    let origin = at(0);
    let normal = (1..face.len() - 1).fold([0.0; 3], |sum, i| {
        let n = cross(sub(at(i), origin), sub(at(i + 1), origin));
        [sum[0] + n[0], sum[1] + n[1], sum[2] + n[2]]
    });
    // Drop the normal's largest coordinate, and keep the winding.
    let size = normal.map(f64::abs);
    let (u, v, flat) = if size[0] >= size[1] && size[0] >= size[2] {
        (1, 2, normal[0])
    } else if size[1] >= size[2] {
        (2, 0, normal[1])
    } else {
        (0, 1, normal[2])
    };
    let mut corners: Vec<PolyVert> = (0..face.len())
        .map(|i| {
            let p = sub(at(i), origin);
            PolyVert {
                pos: Vec2::new(p[u], p[v]),
                idx: i as i32,
            }
        })
        .collect();
    let backwards = flat < 0.0;
    if backwards {
        corners.reverse();
    }
    let mut tris: Vec<[usize; 3]> = triangulate_idx(&vec![corners], -1.0, true)
        .into_iter()
        .map(|t| [t.x, t.y, t.z].map(|i| i as usize))
        .collect();
    let spatial: Vec<[f64; 3]> = (0..face.len()).map(|i| sub(at(i), origin)).collect();
    settle(&spatial, (u, v), backwards, &mut tris);
    // OpenSCAD's winding is opposite ours.
    tris.into_iter()
        .map(|t| {
            let [a, b, c] = t.map(|i| face[i]);
            if backwards {
                [a, b, c]
            } else {
                [a, c, b]
            }
        })
        .collect()
}

/// Turn inner sides of a triangulated face until no corner lies inside another triangle's circle
/// (Delaunay), seen along the axis that was dropped. On a bent face this decides its shape. Where
/// corners share a circle, as on a round end that follows a cylinder, both choices are equally
/// good, and the one that bulges outwards is taken.
fn settle(corners: &[[f64; 3]], (u, v): (usize, usize), forwards: bool, tris: &mut [[usize; 3]]) {
    let size = corners
        .iter()
        .flatten()
        .fold(0.0_f64, |m, x| m.max(x.abs()));
    if size == 0.0 {
        return;
    }
    let flat = |i: usize| [corners[i][u] / size, corners[i][v] / size];
    let turn = |a: usize, b: usize, c: usize| {
        let (a, b, c) = (flat(a), flat(b), flat(c));
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    let in_circle = |a: usize, b: usize, c: usize, d: usize| {
        let d = flat(d);
        let row = |i: usize| {
            let p = flat(i);
            let (x, y) = (p[0] - d[0], p[1] - d[1]);
            [x, y, x * x + y * y]
        };
        let (a, b, c) = (row(a), row(b), row(c));
        let n = cross(b, c);
        a[0] * n[0] + a[1] * n[1] + a[2] * n[2]
    };
    let above = |a: usize, b: usize, c: usize, d: usize| {
        let n = cross(sub(corners[b], corners[a]), sub(corners[c], corners[a]));
        let e = sub(corners[d], corners[a]);
        let height = (n[0] * e[0] + n[1] * e[1] + n[2] * e[2]) / size.powi(3);
        if forwards {
            height
        } else {
            -height
        }
    };
    // Every turn brings the face closer to the end, so few passes are needed; the limit is for
    // rounding errors that would have two sides take turns.
    for _ in 0..corners.len() {
        let mut sides: HashMap<(usize, usize), usize> = HashMap::new();
        for (at, t) in tris.iter().enumerate() {
            for k in 0..3 {
                sides.insert((t[k], t[(k + 1) % 3]), at);
            }
        }
        let mut touched = vec![false; tris.len()];
        let mut settled = true;
        for one in 0..tris.len() {
            for k in 0..3 {
                let t = tris[one];
                let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
                let Some(&other) = sides.get(&(b, a)) else {
                    continue;
                };
                if touched[one] || touched[other] || other == one {
                    continue;
                }
                let Some(&d) = tris[other].iter().find(|&&i| i != a && i != b) else {
                    continue;
                };
                if turn(c, a, d) < 1e-12 || turn(d, b, c) < 1e-12 {
                    continue;
                }
                let inside = in_circle(a, b, c, d);
                if inside > 1e-9 || (inside > -1e-9 && above(a, b, c, d) > 1e-9) {
                    tris[one] = [c, a, d];
                    tris[other] = [d, b, c];
                    touched[one] = true;
                    touched[other] = true;
                    settled = false;
                }
            }
        }
        if settled {
            return;
        }
    }
}

/// Validate and triangulate one polygonal face. An empty result means the face
/// is malformed or geometrically degenerate and should be ignored.
fn triangulate_face(points: &[[f64; 3]], face: &[u32]) -> Vec<[u32; 3]> {
    // Clean only harmless adjacent/closing duplicates. A repeated vertex later
    // in the loop makes the polygon non-simple, so reject it below.
    let mut ids = Vec::with_capacity(face.len());
    for &id in face {
        if id as usize >= points.len() {
            return Vec::new();
        }
        if ids.last() != Some(&id) {
            ids.push(id);
        }
    }
    if ids.len() > 1 && ids.first() == ids.last() {
        ids.pop();
    }
    if ids.len() < 3 {
        return Vec::new();
    }
    for i in 0..ids.len() {
        if ids[..i].contains(&ids[i]) || !points[ids[i] as usize].iter().all(|x| x.is_finite()) {
            return Vec::new();
        }
    }

    let face_points: Vec<[f64; 3]> = ids.iter().map(|&i| points[i as usize]).collect();
    let mut lo = face_points[0];
    let mut hi = face_points[0];
    for p in &face_points[1..] {
        for axis in 0..3 {
            lo[axis] = lo[axis].min(p[axis]);
            hi[axis] = hi[axis].max(p[axis]);
        }
    }
    let extent = (0..3)
        .map(|axis| hi[axis] - lo[axis])
        .fold(0.0_f64, f64::max);
    if !extent.is_finite() || extent <= f64::EPSILON {
        return Vec::new();
    }
    let area_eps = extent * extent * 1e-12;

    // Newell's method gives a stable face normal for convex and concave planar
    // polygons alike. Its direction is the input face winding.
    let mut normal = [0.0; 3];
    for i in 0..face_points.len() {
        let p = face_points[i];
        let q = face_points[(i + 1) % face_points.len()];
        normal[0] += (p[1] - q[1]) * (p[2] + q[2]);
        normal[1] += (p[2] - q[2]) * (p[0] + q[0]);
        normal[2] += (p[0] - q[0]) * (p[1] + q[1]);
    }
    let normal_len = norm(normal);
    if !normal_len.is_finite() || normal_len <= area_eps {
        return Vec::new();
    }
    let unit = [
        normal[0] / normal_len,
        normal[1] / normal_len,
        normal[2] / normal_len,
    ];

    // A general polygon must describe one plane. Triangles are planar by
    // definition, while OpenSCAD commonly accepts warped quads (including the
    // project's curved lamp mesh) and their historical fan unambiguously
    // defines two planar triangles, so retain that compatible behavior.
    let plane_eps = extent * 1e-9 + 1e-12;
    let origin = face_points[0];
    let max_plane_distance = face_points
        .iter()
        .map(|&p| {
            let d = sub(p, origin);
            (d[0] * unit[0] + d[1] * unit[1] + d[2] * unit[2]).abs()
        })
        .fold(0.0_f64, f64::max);
    if face_points.len() > 4 && max_plane_distance > plane_eps {
        return Vec::new();
    }

    // Drop the normal's dominant coordinate. This maximizes projected area and
    // avoids numerical collapse for vertical or steeply slanted faces.
    let drop_axis = if normal[0].abs() >= normal[1].abs() && normal[0].abs() >= normal[2].abs() {
        0
    } else if normal[1].abs() >= normal[2].abs() {
        1
    } else {
        2
    };
    let mut projected: Vec<[f64; 2]> = face_points
        .iter()
        .map(|p| match drop_axis {
            0 => [p[1], p[2]],
            1 => [p[0], p[2]],
            _ => [p[0], p[1]],
        })
        .collect();
    // Work in face-local coordinates. Shoelace/cross products on a small face
    // far from the origin otherwise lose its area to catastrophic cancellation.
    let projected_origin = projected[0];
    for p in &mut projected {
        p[0] -= projected_origin[0];
        p[1] -= projected_origin[1];
    }
    let projected_eps = area_eps;
    let linear_eps = extent * 1e-12;
    let polygon_area2 = signed_area2(&projected).abs();
    if polygon_area2 <= projected_eps || !simple_polygon(&projected, linear_eps, projected_eps) {
        return Vec::new();
    }

    // Keep the exact historical fan for convex inputs. Besides being cheaper,
    // this preserves triangle order for existing primitives and goldens.
    if convex_polygon(&projected, projected_eps) {
        let mut out = Vec::with_capacity(ids.len() - 2);
        for k in 1..ids.len() - 1 {
            let tri = [ids[0], ids[k + 1], ids[k]];
            let a = points[tri[0] as usize];
            let b = points[tri[1] as usize];
            let c = points[tri[2] as usize];
            if norm(cross(sub(b, a), sub(c, a))) > area_eps {
                out.push(tri);
            }
        }
        return out;
    }

    let flat: Vec<f64> = projected.iter().flat_map(|p| [p[0], p[1]]).collect();
    let Ok(local_tris) = earcutr::earcut(&flat, &[], 2) else {
        return Vec::new();
    };
    if local_tris.len() % 3 != 0 {
        return Vec::new();
    }

    let mut covered_area2 = 0.0;
    let mut out = Vec::with_capacity(local_tris.len() / 3);
    for tri in local_tris.chunks_exact(3) {
        if tri.iter().any(|&i| i >= ids.len()) {
            return Vec::new();
        }
        let pa2 = projected[tri[0]];
        let pb2 = projected[tri[1]];
        let pc2 = projected[tri[2]];
        covered_area2 += cross2(pa2, pb2, pc2).abs();

        let a = ids[tri[0]];
        let mut b = ids[tri[1]];
        let mut c = ids[tri[2]];
        let pa = points[a as usize];
        let pb = points[b as usize];
        let pc = points[c as usize];
        let tri_normal = cross(sub(pb, pa), sub(pc, pa));
        if norm(tri_normal) <= area_eps {
            return Vec::new();
        }
        // Earcut may choose either 2D winding depending on the dropped axis.
        // OpenSCAD face winding is opposite ours, so make every triangle point
        // against the input face normal explicitly.
        if tri_normal[0] * normal[0] + tri_normal[1] * normal[1] + tri_normal[2] * normal[2] > 0.0 {
            std::mem::swap(&mut b, &mut c);
        }
        out.push([a, b, c]);
    }
    let coverage_eps = polygon_area2 * 1e-9 + projected_eps;
    if (covered_area2 - polygon_area2).abs() > coverage_eps {
        return Vec::new();
    }
    out
}

fn cross2(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn signed_area2(poly: &[[f64; 2]]) -> f64 {
    (0..poly.len())
        .map(|i| {
            let p = poly[i];
            let q = poly[(i + 1) % poly.len()];
            p[0] * q[1] - q[0] * p[1]
        })
        .sum()
}

fn convex_polygon(poly: &[[f64; 2]], eps: f64) -> bool {
    let mut sign = 0_i8;
    for i in 0..poly.len() {
        let turn = cross2(
            poly[i],
            poly[(i + 1) % poly.len()],
            poly[(i + 2) % poly.len()],
        );
        if turn.abs() <= eps {
            continue;
        }
        let next = if turn > 0.0 { 1 } else { -1 };
        if sign != 0 && sign != next {
            return false;
        }
        sign = next;
    }
    sign != 0
}

/// Reject self-intersections and backtracking edges before handing a face to
/// earcut. Adjacent edges may share their endpoint; no other touching is valid
/// for the simple faces accepted by `polyhedron()`.
fn simple_polygon(poly: &[[f64; 2]], linear_eps: f64, area_eps: f64) -> bool {
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if (b[0] - a[0]).hypot(b[1] - a[1]) <= linear_eps {
            return false;
        }
        let c = poly[(i + 2) % n];
        if cross2(a, b, c).abs() <= area_eps {
            let ab = [b[0] - a[0], b[1] - a[1]];
            let bc = [c[0] - b[0], c[1] - b[1]];
            if ab[0] * bc[0] + ab[1] * bc[1] < 0.0 {
                return false;
            }
        }
        for j in i + 1..n {
            let next_i = (i + 1) % n;
            let next_j = (j + 1) % n;
            if i == j || next_i == j || next_j == i {
                continue;
            }
            if segments_intersect(a, b, poly[j], poly[next_j], linear_eps, area_eps) {
                return false;
            }
        }
    }
    true
}

fn segments_intersect(
    a: [f64; 2],
    b: [f64; 2],
    c: [f64; 2],
    d: [f64; 2],
    linear_eps: f64,
    area_eps: f64,
) -> bool {
    let ab_c = cross2(a, b, c);
    let ab_d = cross2(a, b, d);
    let cd_a = cross2(c, d, a);
    let cd_b = cross2(c, d, b);
    if ((ab_c > area_eps && ab_d < -area_eps) || (ab_c < -area_eps && ab_d > area_eps))
        && ((cd_a > area_eps && cd_b < -area_eps) || (cd_a < -area_eps && cd_b > area_eps))
    {
        return true;
    }
    let on_segment = |p: [f64; 2], q: [f64; 2], r: [f64; 2]| {
        cross2(p, q, r).abs() <= area_eps
            && r[0] >= p[0].min(q[0]) - linear_eps
            && r[0] <= p[0].max(q[0]) + linear_eps
            && r[1] >= p[1].min(q[1]) - linear_eps
            && r[1] <= p[1].max(q[1]) + linear_eps
    };
    on_segment(a, b, c) || on_segment(a, b, d) || on_segment(c, d, a) || on_segment(c, d, b)
}

/// Axis-aligned box.
pub fn cube(size: [f64; 3], center: bool) -> Mesh {
    let (lo, hi) = if center {
        (
            [-size[0] / 2.0, -size[1] / 2.0, -size[2] / 2.0],
            [size[0] / 2.0, size[1] / 2.0, size[2] / 2.0],
        )
    } else {
        ([0.0, 0.0, 0.0], size)
    };
    let v = |x: bool, y: bool, z: bool| {
        [
            if x { hi[0] } else { lo[0] },
            if y { hi[1] } else { lo[1] },
            if z { hi[2] } else { lo[2] },
        ]
    };
    let verts = vec![
        v(false, false, false), // 0
        v(true, false, false),  // 1
        v(true, true, false),   // 2
        v(false, true, false),  // 3
        v(false, false, true),  // 4
        v(true, false, true),   // 5
        v(true, true, true),    // 6
        v(false, true, true),   // 7
    ];
    // Outward-facing (CCW) triangles.
    let tris = vec![
        [0, 3, 2],
        [0, 2, 1], // bottom (z-)
        [4, 5, 6],
        [4, 6, 7], // top (z+)
        [0, 1, 5],
        [0, 5, 4], // front (y-)
        [2, 3, 7],
        [2, 7, 6], // back (y+)
        [1, 2, 6],
        [1, 6, 5], // right (x+)
        [0, 4, 7],
        [0, 7, 3], // left (x-)
    ];
    let mut m = Mesh { verts, tris };
    m.ensure_outward();
    m
}

/// Sphere, tessellated with OpenSCAD's ring topology (flat poles).
pub fn sphere(r: f64, frags: FragmentSpec) -> Mesh {
    let n = fragments(r, frags).max(3);
    let num_rings = n.div_ceil(2);
    if num_rings == 0 || r <= 0.0 {
        return Mesh::new();
    }

    let mut verts: Vec<[f64; 3]> = Vec::with_capacity((num_rings * n) as usize);
    for i in 0..num_rings {
        let phi = (PI * (i as f64 + 0.5)) / num_rings as f64;
        let ring_r = r * libm::sin(phi);
        let z = r * libm::cos(phi);
        for j in 0..n {
            let p = circle_point(ring_r, j, n);
            verts.push([p[0], p[1], z]);
        }
    }

    let mut tris: Vec<[u32; 3]> = Vec::new();
    let idx = |ring: u32, j: u32| ring * n + (j % n);

    // side bands
    for i in 0..num_rings - 1 {
        for j in 0..n {
            let v00 = idx(i, j);
            let v01 = idx(i, j + 1);
            let v10 = idx(i + 1, j);
            let v11 = idx(i + 1, j + 1);
            tris.push([v00, v10, v11]);
            tris.push([v00, v11, v01]);
        }
    }

    // top cap (ring 0, near +z) — fan
    for j in 1..n - 1 {
        tris.push([idx(0, 0), idx(0, j), idx(0, j + 1)]);
    }
    // bottom cap (last ring, near -z) — fan (reversed)
    let last = num_rings - 1;
    for j in 1..n - 1 {
        tris.push([idx(last, 0), idx(last, j + 1), idx(last, j)]);
    }

    let mut m = Mesh { verts, tris };
    m.ensure_outward();
    m
}

/// Cylinder / cone / frustum along +Z.
pub fn cylinder(h: f64, r1: f64, r2: f64, center: bool, frags: FragmentSpec) -> Mesh {
    let n = fragments(r1.max(r2), frags).max(3);
    let (z0, z1) = if center {
        (-h / 2.0, h / 2.0)
    } else {
        (0.0, h)
    };

    let mut verts: Vec<[f64; 3]> = Vec::new();
    let mut tris: Vec<[u32; 3]> = Vec::new();

    let bottom_apex = r1 <= 0.0;
    let top_apex = r2 <= 0.0;

    // Both ends collapsed -> nothing.
    if bottom_apex && top_apex {
        return Mesh::new();
    }

    // Bottom vertices.
    let bottom_start = verts.len() as u32;
    if bottom_apex {
        verts.push([0.0, 0.0, z0]);
    } else {
        for j in 0..n {
            let p = circle_point(r1, j, n);
            verts.push([p[0], p[1], z0]);
        }
    }
    // Top vertices.
    let top_start = verts.len() as u32;
    if top_apex {
        verts.push([0.0, 0.0, z1]);
    } else {
        for j in 0..n {
            let p = circle_point(r2, j, n);
            verts.push([p[0], p[1], z1]);
        }
    }

    let b = |j: u32| bottom_start + (j % n);
    let t = |j: u32| top_start + (j % n);

    // Side walls.
    if bottom_apex {
        let apex = bottom_start;
        for j in 0..n {
            tris.push([apex, t(j + 1), t(j)]);
        }
    } else if top_apex {
        let apex = top_start;
        for j in 0..n {
            tris.push([b(j), b(j + 1), apex]);
        }
    } else {
        for j in 0..n {
            let b0 = b(j);
            let b1 = b(j + 1);
            let t0 = t(j);
            let t1 = t(j + 1);
            tris.push([b0, b1, t1]);
            tris.push([b0, t1, t0]);
        }
    }

    // Bottom cap (facing -Z): fan reversed.
    if !bottom_apex {
        for j in 1..n - 1 {
            tris.push([b(0), b(j + 1), b(j)]);
        }
    }
    // Top cap (facing +Z): fan.
    if !top_apex {
        for j in 1..n - 1 {
            tris.push([t(0), t(j), t(j + 1)]);
        }
    }

    let mut m = Mesh { verts, tris };
    m.ensure_outward();
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(fn_: f64) -> FragmentSpec {
        FragmentSpec {
            fn_,
            fa: 12.0,
            fs: 2.0,
        }
    }

    #[test]
    fn fragment_formula() {
        // $fn wins when >= 3
        assert_eq!(fragments(10.0, spec(6.0)), 6);
        assert_eq!(fragments(10.0, spec(1.0)), 3);
        // default $fa=12, $fs=2: for r=10 -> min(30, 31.4) -> 30
        assert_eq!(fragments(10.0, spec(0.0)), 30);
        // tiny radius collapses to 3
        assert_eq!(fragments(1e-9, spec(0.0)), 3);
        // minimum of 5
        assert_eq!(fragments(0.1, spec(0.0)), 5);
    }

    #[test]
    fn cube_volume_and_outward() {
        let m = cube([2.0, 3.0, 4.0], false);
        assert_eq!(m.tris.len(), 12);
        assert!((m.volume() - 24.0).abs() < 1e-9);
        assert!(m.signed_volume() > 0.0, "cube must be outward-facing");
    }

    #[test]
    fn sphere_outward_and_approx_volume() {
        let m = sphere(10.0, spec(64.0));
        assert!(m.signed_volume() > 0.0, "sphere must be outward-facing");
        let analytic = 4.0 / 3.0 * PI * 1000.0;
        // faceted sphere under-approximates; within ~2%.
        let rel = (m.volume() - analytic).abs() / analytic;
        assert!(rel < 0.02, "sphere volume off by {rel}");
    }

    #[test]
    fn cylinder_outward_and_volume() {
        let m = cylinder(10.0, 5.0, 5.0, false, spec(128.0));
        assert!(m.signed_volume() > 0.0);
        let analytic = PI * 25.0 * 10.0;
        let rel = (m.volume() - analytic).abs() / analytic;
        assert!(rel < 0.01, "cylinder volume off by {rel}");
    }

    #[test]
    fn polyhedron_convex_face_preserves_fan() {
        let pts = vec![[0., 0., 0.], [1., 0., 0.], [1., 1., 0.], [0., 1., 0.]];
        let faces = vec![vec![0u32, 1, 2, 3]]; // one quad -> 2 triangles
        let m = polyhedron(&pts, &faces);
        assert_eq!(m.tris, vec![[0, 2, 1], [0, 3, 2]]);
        assert_eq!(m.verts.len(), 4);
    }

    fn concave_prism() -> (Vec<[f64; 3]>, Vec<Vec<u32>>) {
        // A U outline (area 10, perimeter 22), extruded two units. The first
        // vertex cannot see the whole face, so a fan overlaps the notch.
        let outline = [
            [0.0, 0.0],
            [4.0, 0.0],
            [4.0, 4.0],
            [3.0, 4.0],
            [3.0, 1.0],
            [1.0, 1.0],
            [1.0, 4.0],
            [0.0, 4.0],
        ];
        let mut points = Vec::new();
        for z in [0.0, 2.0] {
            points.extend(outline.iter().map(|p| [p[0], p[1], z]));
        }
        let mut faces = vec![
            vec![0, 1, 2, 3, 4, 5, 6, 7],
            vec![15, 14, 13, 12, 11, 10, 9, 8],
        ];
        for i in 0..8_u32 {
            let j = (i + 1) % 8;
            faces.push(vec![i, i + 8, j + 8, j]);
        }
        (points, faces)
    }

    #[test]
    fn polyhedron_triangulates_concave_faces_without_overlap() {
        let (points, faces) = concave_prism();
        let mesh = polyhedron(&points, &faces);

        // OpenSCAD oracle for the same U prism: 28 triangles, volume 20,
        // surface area 64 (= two 10-unit caps + 22*2 side wall).
        assert_eq!(mesh.tris.len(), 28);
        assert!((mesh.volume() - 20.0).abs() < 1e-9);
        assert!((mesh.surface_area() - 64.0).abs() < 1e-9);
        assert!(mesh.signed_volume() > 0.0);
    }

    #[test]
    fn polyhedron_triangulates_concave_slanted_face() {
        let uv = [
            [0.0, 0.0],
            [4.0, 0.0],
            [4.0, 4.0],
            [3.0, 4.0],
            [3.0, 1.0],
            [1.0, 1.0],
            [1.0, 4.0],
            [0.0, 4.0],
        ];
        // Plane p(u,v) = (u,v,u+2v), whose area scale is |(1,0,1) ×
        // (0,1,2)| = sqrt(6). This exercises dominant-axis projection.
        let points: Vec<_> = uv.iter().map(|p| [p[0], p[1], p[0] + 2.0 * p[1]]).collect();
        let mesh = polyhedron(&points, &[vec![0, 1, 2, 3, 4, 5, 6, 7]]);
        assert_eq!(mesh.tris.len(), 6);
        assert!((mesh.surface_area() - 10.0 * 6.0_f64.sqrt()).abs() < 1e-9);
    }

    #[test]
    fn polyhedron_preserves_small_faces_far_from_origin() {
        let base = 10_000_000_000.0;
        let points = vec![
            [base, base, 0.0],
            [base + 1.0, base, 0.0],
            [base + 1.0, base + 1.0, 0.0],
            [base, base + 1.0, 0.0],
        ];
        let mesh = polyhedron(&points, &[vec![0, 1, 2, 3]]);
        assert_eq!(mesh.tris, vec![[0, 2, 1], [0, 3, 2]]);
        assert!((mesh.surface_area() - 1.0).abs() < 1e-9);
    }

    #[test]
    fn polyhedron_bulges_where_a_round_end_follows_a_cylinder() {
        // A round post whose top follows a cylinder of radius 5 along x.
        let n = 24;
        let ring = |top: bool| {
            (0..n).map(move |i| {
                let (y, x) = (2.0 * PI * i as f64 / n as f64).sin_cos();
                let (x, y) = (3.0 * x, 3.0 * y);
                [x, y, if top { (25.0 - y * y).sqrt() } else { 0.0 }]
            })
        };
        let points: Vec<[f64; 3]> = ring(false).chain(ring(true)).collect();
        let mut faces: Vec<Vec<u32>> = (0..n)
            .map(|i| vec![i, i + n, (i + 1) % n + n, (i + 1) % n])
            .collect();
        faces.push((0..n).collect());
        faces.push((n..2 * n).rev().collect());
        let mesh = polyhedron(&points, &faces);
        assert_eq!(unpaired_sides(&mesh), 0);
        // By slices along x; a hollow top would hold 4 % less.
        let steps = 2000;
        let exact: f64 = (0..steps)
            .map(|i| -3.0 + 6.0 * (i as f64 + 0.5) / steps as f64)
            .map(|y| 2.0 * (9.0 - y * y).sqrt() * (25.0 - y * y).sqrt() * 6.0 / steps as f64)
            .sum();
        assert!(
            (mesh.volume() / exact - 1.0).abs() < 0.02,
            "{} {exact}",
            mesh.volume()
        );
    }

    #[test]
    fn polyhedron_stays_closed_whatever_its_faces() {
        // A box whose top is one bent face with an extra corner in the middle of a side, and whose
        // front has that corner as a face with no area.
        let box_with = |lift: f64| {
            let points = vec![
                [0.0, 0.0, 0.0],
                [4.0, 0.0, 0.0],
                [4.0, 4.0, 0.0],
                [0.0, 4.0, 0.0],
                [0.0, 0.0, 2.0],
                [4.0, 0.0, 2.0],
                [4.0, 4.0, 2.0 + lift],
                [0.0, 4.0, 2.0],
                [2.0, 0.0, 2.0],
            ];
            let faces = vec![
                vec![0, 1, 2, 3],
                vec![4, 7, 6, 5, 8],
                vec![0, 4, 5, 1],
                vec![4, 8, 5],
                vec![1, 5, 6, 2],
                vec![2, 6, 7, 3],
                vec![3, 7, 4, 0],
            ];
            polyhedron(&points, &faces)
        };
        for lift in [0.0, 1e-6, 0.1] {
            let mesh = box_with(lift);
            assert_eq!(unpaired_sides(&mesh), 0, "lift {lift}");
            assert!((mesh.signed_volume() - 32.0).abs() < 0.6, "lift {lift}");
        }
    }

    #[test]
    fn polyhedron_covers_a_face_with_a_bridged_hole() {
        // A square tube. Each end is one face that walks the bridge between its outlines twice.
        let mut points = Vec::new();
        for z in [0.0, 3.0] {
            for (lo, hi) in [(0.0, 6.0), (2.0, 4.0)] {
                points.extend([[lo, lo, z], [hi, lo, z], [hi, hi, z], [lo, hi, z]]);
            }
        }
        let mut faces = vec![
            vec![0, 1, 2, 3, 0, 4, 7, 6, 5, 4],
            vec![8, 12, 13, 14, 15, 12, 8, 11, 10, 9],
        ];
        for i in 0..4_u32 {
            let j = (i + 1) % 4;
            faces.push(vec![i, i + 8, j + 8, j]);
            faces.push(vec![i + 4, j + 4, j + 12, i + 12]);
        }
        let mesh = polyhedron(&points, &faces);
        assert_eq!(unpaired_sides(&mesh), 0);
        assert!((mesh.signed_volume() - 96.0).abs() < 1e-9);
    }

    #[test]
    fn polyhedron_does_not_turn_a_triangle_too_thin_to_weld() {
        let points = [[0.0, 0.0, 1.0], [1e-8, 0.0, 1.0], [0.0, 1.0, 1.0]];
        assert_eq!(polyhedron(&points, &[vec![0, 1, 2]]).tris, vec![[0, 2, 1]]);
    }

    #[test]
    fn polyhedron_skips_invalid_degenerate_and_nonplanar_faces() {
        let points = vec![
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
            [1.0, 0.0, 0.0], // collinear with points 0 and 1
            [1.0, 3.0, 0.1], // visibly off the other points' plane
        ];
        let mesh = polyhedron(
            &points,
            &[
                vec![0, 1, 99],      // out-of-range index
                vec![0, 4, 1],       // zero-area face
                vec![0, 1, 2, 5, 3], // materially non-planar n-gon
                vec![0, 1, 2, 1, 3], // repeated/non-simple index
                vec![0, 1, 2],       // one valid face remains
            ],
        );
        assert_eq!(mesh.tris, vec![[0, 2, 1]]);
    }

    #[test]
    fn cone_is_manifold_shape() {
        let m = cylinder(10.0, 5.0, 0.0, false, spec(32.0));
        assert!(m.signed_volume() > 0.0);
        assert!(!m.verts.is_empty());
    }
}
