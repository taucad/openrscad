//! 3D convex hull of a point cloud.

use crate::kernel::rust_manifold;
use crate::mesh::Mesh;
use manifold_rust::{linalg::Vec3, manifold::Manifold};

type P = [f64; 3];

/// Convex hull of a point cloud, or an empty mesh when the points lie in one plane.
///
/// The kernel's hull decides which side of a face a point is on exactly. That
/// matters for the clouds that models make: two outlines one above the other
/// have many points that are almost, but not quite, in one plane, and a
/// tolerance there folds the hull.
pub fn convex_hull(pts: &[P]) -> Mesh {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for p in pts {
        for axis in 0..3 {
            lo[axis] = lo[axis].min(p[axis]);
            hi[axis] = hi[axis].max(p[axis]);
        }
    }
    let size = (0..3).fold(0.0_f64, |m, axis| m.max(hi[axis] - lo[axis]));
    // Not a number, or a single place.
    if !(size.is_finite() && size > 0.0) {
        return Mesh::new();
    }
    let points: Vec<Vec3> = pts.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect();
    let hull = rust_manifold::from_manifold(&Manifold::hull(&points));
    // Points in one plane still get a sliver.
    if hull.volume() <= size.powi(3) * 1e-12 {
        return Mesh::new();
    }
    hull
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::{cross, norm, sub};

    #[test]
    fn hull_of_cube_corners() {
        let mut pts = Vec::new();
        for x in [0.0, 2.0] {
            for y in [0.0, 2.0] {
                for z in [0.0, 2.0] {
                    pts.push([x, y, z]);
                }
            }
        }
        // add an interior point that must be excluded
        pts.push([1.0, 1.0, 1.0]);
        let m = convex_hull(&pts);
        assert!((m.volume() - 8.0).abs() < 1e-6, "hull vol {}", m.volume());
        assert!(m.signed_volume() > 0.0);
    }

    #[test]
    fn hull_of_two_outlines_is_convex() {
        // An ellipse and the outline 2 outside it, 3 above: long thin faces
        // between corners that are almost in one plane.
        let mut points = Vec::new();
        for (extra, z) in [(0.0, 0.0), (0.0, 0.01), (2.0, 3.0), (2.0, 3.01)] {
            for step in 0..64 {
                let (sin, cos) = libm::sincos(f64::from(step) * std::f64::consts::TAU / 64.0);
                let normal = [cos / 24.0, sin / 6.0];
                let far = extra / normal[0].hypot(normal[1]);
                points.push([24.0 * cos + normal[0] * far, 6.0 * sin + normal[1] * far, z]);
            }
        }
        let hull = convex_hull(&points);
        for t in &hull.tris {
            let [a, b, c] = t.map(|i| hull.verts[i as usize]);
            let n = cross(sub(b, a), sub(c, a));
            for p in &points {
                let d = sub(*p, a);
                assert!((n[0] * d[0] + n[1] * d[1] + n[2] * d[2]) <= 1e-9 * norm(n).max(1.0));
            }
        }
        let volume = hull.volume();
        assert!((volume - 1682.5).abs() < 1.0, "{volume}");
    }

    /// The triangle order of a hull reaches serialized output, so it must come
    /// from the geometry. An earlier hull kept its faces in a `HashSet`, and a
    /// long-lived worker wrote two different GLBs for the same document.
    #[test]
    fn convex_hull_triangle_order_is_deterministic() {
        let mut points: Vec<[f64; 3]> = Vec::new();
        for (cx, cy) in [(0.0, 0.0), (60.0, 0.0), (0.0, 30.0), (60.0, 30.0)] {
            for step in 0..32 {
                let angle = f64::from(step) * std::f64::consts::TAU / 32.0;
                for z in [0.0f64, 6.0] {
                    points.push([cx + 6.0 * libm::cos(angle), cy + 6.0 * libm::sin(angle), z]);
                }
            }
        }
        let orders: std::collections::BTreeSet<Vec<[u32; 3]>> =
            (0..20).map(|_| super::convex_hull(&points).tris).collect();
        assert_eq!(
            orders.len(),
            1,
            "{} distinct hull triangle orders in 20 calls",
            orders.len()
        );
    }
}
