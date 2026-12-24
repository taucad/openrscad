# manifold-rust, with changes

The library source of [manifold-rust](https://github.com/larsbrubaker/manifold-rust)
0.19.10, as published on crates.io (upstream commit `9e398434aaa6`), by Lars
Brubaker, under Apache-2.0 (`LICENSE`). `openrscad-geom` uses it for booleans.

## What we changed

Only speed: every output bit is the published crate's. The first commit
to touch this folder holds the original source, so `git diff <that commit> --
third_party/manifold-rust/src` is the patch.

| File | Change |
| --- | --- |
| `src/polygon_earclip.rs` | The search tree forgets clipped vertices and skips nodes that cannot raise an ear's cost, so filling a face with many holes no longer costs its size squared |
| `src/face_op.rs`, `src/polygon.rs` | A sorted list and a faster hash map in place of per-vertex allocations |
| `src/face_op_triangulate.rs` | Each large face is a parallel task of its own |
| `src/csg_tree.rs` | A boolean borrows its operands instead of copying them |
| `src/sort.rs`, `src/edge_op_flag_passes.rs` | Passes run in parallel from 10,000 elements, not 100,000 |

`Cargo.toml` is cut down to what the library needs. The published crate leaves
out the test data, so its own tests do not run from here: apply the patch to an
upstream checkout and run them there.

## Updating

Replace `src` with a newer release in one commit and reapply the patch in the
next. Once a release carries these changes, delete this folder and depend on
crates.io again.
