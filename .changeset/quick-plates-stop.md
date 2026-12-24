---
"openrscad-release-root": minor
---

Fix wrong solids from subtracting many parts, build such models about twice as fast, and let a host stop a render part-way.

The pure-Rust geometry kernel moves from `manifold-rust` 0.9 to 0.19. The old version could leave walls inside a plate with a grid of holes and get its volume wrong, with no error; the result now matches the C++ kernel. Operands that do not touch are joined without a boolean, so a plate with 144 holes costs one subtraction. Meshes can also have fewer triangles on flat faces.

`RustManifoldKernel::with_cancel` takes a `CancelToken`: cancelling it stops the render, inside a boolean too, with `GeomError::Cancelled`, and nothing unfinished is cached. The new `parallel` feature of `openrscad-geom` runs these booleans on several threads. Saved geometry caches from earlier versions are refused, so a wrong solid cannot come back from one. Rust hosts create the kernel with `RustManifoldKernel::new()`; it is no longer a unit struct.
