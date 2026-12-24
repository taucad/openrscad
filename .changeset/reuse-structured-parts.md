---
"openrscad-release-root": minor
---

GLB previews are up to 20 times faster after a slider change, with the same bytes out. Finished booleans are now kept between renders with the colours and owners of their faces, so an edit cuts only the parts it reaches. A polyhedron's triangles find their authored face without searching every face, which was most of the time for a sampled surface: a 41,000-triangle vase went from 1.4 seconds to under 0.1. Writing the file does its bookkeeping per surface instead of per triangle.

`renderToGlb` takes `measure: false` to leave out the volume and area. The parts are then never fused into one solid, which is often most of a render and changes nothing on screen; `volume` and `area` are NaN, and the counts are those of the separate parts. The default still measures. Rust callers: `render_structured_cached_diag` takes the same choice, and `ExportOptions` has a `measure` field.
