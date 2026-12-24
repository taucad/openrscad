---
"openrscad-release-root": patch
---

Cutting one more feature into a large part is about twice as fast with the pure-Rust geometry kernel: the last hole in a plate with 144 holes takes about 60 ms instead of 124 ms on a four-core machine with threads on. The result is the same to the last bit. The kernel, `manifold-rust` 0.19.10, is now built from `third_party/manifold-rust`, which holds its published source and our speed changes.
