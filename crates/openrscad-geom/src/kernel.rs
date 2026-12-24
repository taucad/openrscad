//! The geometry `Kernel` trait and its backends.
//!
//! The kernel bake-off (per the plan) is realized as two backends behind one
//! trait:
//!
//! * [`ManifoldKernel`] — the C++ Manifold library via `manifold-csg`. Behind
//!   the `cpp-relation` feature: it is native-only (no `wasm32-unknown-unknown`
//!   target) and is built from source, so it needs cmake and a C++ toolchain.
//!   Battle-tested and fast.
//! * [`RustManifoldKernel`] — the pure-Rust port of Manifold. Builds
//!   everywhere, including wasm, and is the default backend in the browser.
//!
//! Both are differential-tested against each other whenever `cpp-relation` is on.

use crate::mesh::Mesh;
use crate::GeomError;
use manifold_rust::cancel::CancelToken;
use manifold_rust::types::OpType;

/// A constructive-solid-geometry kernel over triangle meshes.
pub trait Kernel {
    /// Stable identity of the backend, part of every persisted cache blob's
    /// envelope: meshes from different backends are never interchangeable. Name
    /// the generation too, so a fix to the backend refuses meshes made without it.
    fn id(&self) -> &'static str;
    fn union(&self, meshes: Vec<Mesh>) -> Result<Mesh, GeomError>;
    fn difference(&self, base: Mesh, tools: Vec<Mesh>) -> Result<Mesh, GeomError>;
    fn intersection(&self, meshes: Vec<Mesh>) -> Result<Mesh, GeomError>;
    /// Convex hull of all vertices in the given meshes.
    fn hull(&self, meshes: Vec<Mesh>) -> Result<Mesh, GeomError>;
    /// The token that stops this kernel, if it can be stopped. A render checks
    /// it between nodes and gives up with [`GeomError::Cancelled`].
    fn cancel_token(&self) -> Option<&CancelToken> {
        None
    }
}

/// Collect every vertex from a set of meshes.
fn all_points(meshes: &[Mesh]) -> Vec<[f64; 3]> {
    meshes
        .iter()
        .flat_map(|m| m.verts.iter().copied())
        .collect()
}

/// Combine items pairwise in a balanced (divide-and-conquer) tree rather than a
/// linear fold. For an associative+commutative op like union/intersection this
/// keeps intermediate operands small — O(log n) boolean "depth" instead of one
/// accumulator that grows with every operand — which is much faster for the
/// many-operand unions typical of `for`-generated geometry.
#[cfg(feature = "cpp-relation")]
fn balanced_reduce<T>(
    mut items: Vec<T>,
    combine: impl Fn(&T, &T) -> Result<T, GeomError>,
) -> Result<Option<T>, GeomError> {
    if items.is_empty() {
        return Ok(None);
    }
    while items.len() > 1 {
        let mut next = Vec::with_capacity(items.len().div_ceil(2));
        let mut iter = items.into_iter();
        while let Some(a) = iter.next() {
            match iter.next() {
                Some(b) => next.push(combine(&a, &b)?),
                None => next.push(a),
            }
        }
        items = next;
    }
    Ok(items.into_iter().next())
}

// ===================================================================
// Pure-Rust backend: Manifold
// ===================================================================

/// Pure-Rust Manifold CSG backend. Available on all targets.
#[derive(Default)]
pub struct RustManifoldKernel {
    cancel: Option<CancelToken>,
}

impl RustManifoldKernel {
    pub fn new() -> Self {
        Self::default()
    }

    /// A kernel that stops, inside a boolean too, once `token` is cancelled.
    /// The render then fails with [`GeomError::Cancelled`] and caches nothing
    /// from the interrupted nodes.
    pub fn with_cancel(token: CancelToken) -> Self {
        Self {
            cancel: Some(token),
        }
    }
}

/// Backward-compatible name for the former browser kernel.
pub type BoolmeshKernel = RustManifoldKernel;

pub(crate) mod rust_manifold {
    use super::*;
    use manifold_rust::csg_tree::CsgNode;
    use manifold_rust::manifold::Manifold;
    use manifold_rust::types::{Error, MeshGL64, OpType};

    pub(super) fn to_manifold(m: &Mesh) -> Result<Manifold, GeomError> {
        // Weld coincident-but-unshared vertices first, matching the C++ backend:
        // many BOSL2 primitives emit revolution seams and cap rings as duplicate
        // vertices, leaving the mesh manifold by position but not by index. The
        // kernel needs shared edges, so without this the pure-Rust (wasm) path
        // would reject a lot of geometry the native path accepts.
        let welded = m.welded(1e-7);
        let m = &welded;
        let mut vert_properties = Vec::with_capacity(m.verts.len() * 3);
        for v in &m.verts {
            vert_properties.extend_from_slice(v);
        }
        let tri_verts = m
            .tris
            .iter()
            .flat_map(|t| [t[0] as u64, t[1] as u64, t[2] as u64])
            .collect();
        let mesh = MeshGL64 {
            num_prop: 3,
            vert_properties,
            tri_verts,
            ..MeshGL64::default()
        };
        let man = Manifold::from_mesh_gl64(&mesh);
        check(man)
    }

    pub(super) fn from_manifold(man: &Manifold) -> Mesh {
        let mesh = man.get_mesh_gl64(-1);
        let num_prop = (mesh.num_prop as usize).max(3);
        let verts = mesh
            .vert_properties
            .chunks(num_prop)
            .map(|p| [p[0], p[1], p[2]])
            .collect();
        let tris = mesh
            .tri_verts
            .chunks(3)
            .map(|t| [t[0] as u32, t[1] as u32, t[2] as u32])
            .collect();
        Mesh { verts, tris }
    }

    /// Combine `mans` with one operation. For `Subtract` the first is the base.
    ///
    /// The CSG tree joins operands whose bounding boxes are apart without a
    /// boolean, so a plate of separate holes costs one subtraction instead of
    /// one union per hole.
    pub(crate) fn combine(
        op: OpType,
        mans: Vec<Manifold>,
        cancel: Option<&CancelToken>,
    ) -> Result<Manifold, GeomError> {
        let leaves = mans
            .into_iter()
            .map(|man| CsgNode::leaf(man.into_impl()))
            .collect();
        check(Manifold::from_impl(
            CsgNode::op_n(op, leaves).evaluate_with_token(cancel),
        ))
    }

    pub(super) fn check(man: Manifold) -> Result<Manifold, GeomError> {
        match man.status() {
            Error::NoError => Ok(man),
            Error::Cancelled => Err(GeomError::Cancelled),
            status => Err(GeomError::Kernel(status.to_string())),
        }
    }
}

impl Kernel for RustManifoldKernel {
    fn id(&self) -> &'static str {
        "manifold-rust-0.19"
    }
    fn union(&self, meshes: Vec<Mesh>) -> Result<Mesh, GeomError> {
        let mans = meshes
            .iter()
            .filter(|m| !m.is_empty())
            .map(rust_manifold::to_manifold)
            .collect::<Result<Vec<_>, _>>()?;
        if mans.is_empty() {
            return Ok(Mesh::new());
        }
        let result = rust_manifold::combine(OpType::Add, mans, self.cancel.as_ref())?;
        Ok(rust_manifold::from_manifold(&result))
    }

    fn difference(&self, base: Mesh, tools: Vec<Mesh>) -> Result<Mesh, GeomError> {
        if base.is_empty() {
            return Ok(Mesh::new());
        }
        let mans = std::iter::once(&base)
            .chain(tools.iter().filter(|t| !t.is_empty()))
            .map(rust_manifold::to_manifold)
            .collect::<Result<Vec<_>, _>>()?;
        let result = rust_manifold::combine(OpType::Subtract, mans, self.cancel.as_ref())?;
        Ok(rust_manifold::from_manifold(&result))
    }

    fn intersection(&self, meshes: Vec<Mesh>) -> Result<Mesh, GeomError> {
        if meshes.is_empty() || meshes.iter().any(|m| m.is_empty()) {
            return Ok(Mesh::new());
        }
        let mans = meshes
            .iter()
            .map(rust_manifold::to_manifold)
            .collect::<Result<Vec<_>, _>>()?;
        let result = rust_manifold::combine(OpType::Intersect, mans, self.cancel.as_ref())?;
        Ok(rust_manifold::from_manifold(&result))
    }

    fn hull(&self, meshes: Vec<Mesh>) -> Result<Mesh, GeomError> {
        Ok(crate::hull::convex_hull(&all_points(&meshes)))
    }

    fn cancel_token(&self) -> Option<&CancelToken> {
        self.cancel.as_ref()
    }
}

// ===================================================================
// C++ backend: manifold-csg (native only)
// ===================================================================

#[cfg(feature = "cpp-relation")]
pub use manifold_backend::ManifoldKernel;

#[cfg(feature = "cpp-relation")]
mod manifold_backend {
    use super::*;
    use manifold_csg::{Manifold, MeshGL64};

    /// C++ Manifold backend.
    #[derive(Default)]
    pub struct ManifoldKernel;

    impl ManifoldKernel {
        pub fn new() -> Self {
            ManifoldKernel
        }
    }

    fn to_manifold(m: &Mesh) -> Result<Manifold, GeomError> {
        // Weld coincident-but-unshared vertices first: many BOSL2 primitives emit
        // revolution seams and cap rings as duplicate vertices, leaving the mesh
        // manifold by position but not by index. The kernel needs shared edges.
        let welded = m.welded(1e-7);
        let m = &welded;
        let mut props: Vec<f64> = Vec::with_capacity(m.verts.len() * 3);
        for v in &m.verts {
            props.extend_from_slice(v);
        }
        let tris: Vec<u64> = m
            .tris
            .iter()
            .flat_map(|t| [t[0] as u64, t[1] as u64, t[2] as u64])
            .collect();
        let mesh = MeshGL64::new(&props, 3, &tris)
            .map_err(|e| GeomError::Kernel(format!("MeshGL64::new: {e:?}")))?;
        let man = Manifold::from_meshgl64(&mesh)
            .map_err(|e| GeomError::Kernel(format!("from_meshgl64: {e:?}")))?;
        man.status()
            .map_err(|e| GeomError::NonManifold(format!("{e:?}")))?;
        Ok(man)
    }

    fn from_manifold(man: &Manifold) -> Mesh {
        let mg = man.to_meshgl64();
        let np = mg.num_prop().max(3);
        let props = mg.vert_properties();
        let verts: Vec<[f64; 3]> = props.chunks(np).map(|c| [c[0], c[1], c[2]]).collect();
        let tv = mg.tri_verts();
        let tris: Vec<[u32; 3]> = tv
            .chunks(3)
            .map(|c| [c[0] as u32, c[1] as u32, c[2] as u32])
            .collect();
        Mesh { verts, tris }
    }

    impl Kernel for ManifoldKernel {
        fn id(&self) -> &'static str {
            "manifold-cpp"
        }
        fn union(&self, meshes: Vec<Mesh>) -> Result<Mesh, GeomError> {
            let mans = meshes
                .iter()
                .filter(|m| !m.is_empty())
                .map(to_manifold)
                .collect::<Result<Vec<_>, _>>()?;
            let r = super::balanced_reduce(mans, |a, b| Ok(a + b))?;
            Ok(r.map(|m| from_manifold(&m)).unwrap_or_default())
        }

        fn difference(&self, base: Mesh, tools: Vec<Mesh>) -> Result<Mesh, GeomError> {
            if base.is_empty() {
                return Ok(Mesh::new());
            }
            // base - t1 - t2 - ... == base - (t1 ∪ t2 ∪ ...): one subtraction
            // after a balanced union of the tools.
            let tool_mans = tools
                .iter()
                .filter(|t| !t.is_empty())
                .map(to_manifold)
                .collect::<Result<Vec<_>, _>>()?;
            let base_man = to_manifold(&base)?;
            let result = match super::balanced_reduce(tool_mans, |a, b| Ok(a + b))? {
                None => base_man,
                Some(tools_union) => &base_man - &tools_union,
            };
            Ok(from_manifold(&result))
        }

        fn intersection(&self, meshes: Vec<Mesh>) -> Result<Mesh, GeomError> {
            if meshes.is_empty() || meshes.iter().any(|m| m.is_empty()) {
                return Ok(Mesh::new());
            }
            let mans = meshes
                .iter()
                .map(to_manifold)
                .collect::<Result<Vec<_>, _>>()?;
            let r = super::balanced_reduce(mans, |a, b| Ok(a ^ b))?;
            Ok(r.map(|m| from_manifold(&m)).unwrap_or_default())
        }

        fn hull(&self, meshes: Vec<Mesh>) -> Result<Mesh, GeomError> {
            let points = super::all_points(&meshes);
            if points.len() < 4 {
                return Ok(Mesh::new());
            }
            Ok(from_manifold(&Manifold::hull_pts(&points)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cube, cylinder, render_cached, GeomCache};
    use openrscad_ir::Node;

    fn shifted(mut mesh: Mesh, x: f64) -> Mesh {
        for v in &mut mesh.verts {
            v[0] += x;
        }
        mesh
    }

    #[test]
    fn separate_and_overlapping_tools_cut_the_right_volume() {
        let kernel = RustManifoldKernel::new();
        let slab = cube([100.0, 10.0, 2.0], false);
        // Three apart from each other, and a fourth overlapping the third by half.
        let tools = [5.0, 25.0, 45.0, 47.0]
            .map(|x| shifted(cube([4.0, 4.0, 2.0], false), x))
            .to_vec();
        let cut = kernel.difference(slab, tools).unwrap();
        assert!((cut.volume() - (2000.0 - 2.0 * 4.0 * 14.0)).abs() < 1e-9);
    }

    /// `manifold-rust` 0.9 left walls inside this plate and got its volume wrong
    /// by 1.2%, as a closed mesh with no error.
    #[test]
    fn a_grid_of_holes_is_cut_exactly() {
        let hole = Node::Cylinder {
            h: 8.0,
            r1: 1.5,
            r2: 1.5,
            center: false,
            frags: openrscad_ir::FragmentSpec {
                fn_: 48.0,
                fa: 12.0,
                fs: 2.0,
            },
        };
        let mut parts = vec![Node::Cube {
            size: [130.0, 130.0, 6.0],
            center: false,
        }];
        for x in 0..4 {
            for y in 0..4 {
                parts.push(Node::Translate {
                    v: [5.0 + f64::from(x) * 10.5, 5.0 + f64::from(y) * 10.5, -1.0],
                    child: Box::new(hole.clone()),
                });
            }
        }
        let plate = Node::Difference(parts);
        let kernel = RustManifoldKernel::new();
        let mesh = render_cached(&plate, &kernel, &mut GeomCache::new()).unwrap();
        let structured =
            crate::render_structured_rust_cached(&plate, &kernel, &mut GeomCache::new()).unwrap();

        let circle = 24.0 * 1.5 * 1.5 * (std::f64::consts::TAU / 48.0).sin();
        let expected = 130.0 * 130.0 * 6.0 - 16.0 * 6.0 * circle;
        assert!((mesh.volume() - expected).abs() < 1e-3);
        assert!((structured.exact.mesh.volume() - expected).abs() < 1e-3);
    }

    #[test]
    fn a_cancelled_render_fails_and_caches_nothing() {
        let token = CancelToken::new();
        let node = Node::Difference(vec![
            Node::Cube {
                size: [10.0; 3],
                center: true,
            },
            Node::Cube {
                size: [2.0, 2.0, 20.0],
                center: true,
            },
        ]);
        let mut cache = GeomCache::new();
        let kernel = RustManifoldKernel::with_cancel(token.clone());
        token.cancel();
        let stopped = render_cached(&node, &kernel, &mut cache);
        assert!(matches!(stopped, Err(GeomError::Cancelled)));
        assert_eq!(cache.stats().entries, 0);

        let whole = render_cached(&node, &RustManifoldKernel::new(), &mut cache).unwrap();
        assert!((whole.volume() - 960.0).abs() < 1e-9);

        // Every entry point answers the same way, with the mesh cached too.
        let square = Node::Square {
            size: [1.0, 1.0],
            center: false,
        };
        let warm = render_cached(&node, &kernel, &mut cache);
        assert!(matches!(warm, Err(GeomError::Cancelled)));
        let structured = crate::render_structured_rust_cached(&node, &kernel, &mut cache);
        assert!(matches!(structured, Err(GeomError::Cancelled)));
        let contours = crate::render_contours_cached(&square, &kernel, &mut cache);
        assert!(matches!(contours, Err(GeomError::Cancelled)));
    }

    #[test]
    fn a_boolean_stops_while_it_runs() {
        // Every operand overlaps its neighbour, so nothing is joined for free.
        let frags = openrscad_ir::FragmentSpec {
            fn_: 256.0,
            fa: 12.0,
            fs: 2.0,
        };
        let meshes: Vec<_> = (0..400)
            .map(|i| shifted(cylinder(4.0, 3.0, 3.0, true, frags), f64::from(i)))
            .collect();
        let token = CancelToken::new();
        let stopper = token.clone();
        let result = std::thread::scope(|scope| {
            scope.spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(20));
                stopper.cancel();
            });
            RustManifoldKernel::with_cancel(token).union(meshes)
        });
        assert!(matches!(result, Err(GeomError::Cancelled)));
    }
}
