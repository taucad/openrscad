---
"openrscad-release-root": patch
---

Many models that came out wrong now match OpenSCAD, above all those that use BOSL2:

- A `for`, `if` or `let` inside `difference()`, `intersection()` or `minkowski()` is one operand, so the copies a loop makes are no longer cut from each other, and one that makes nothing still takes its place.
- A module named like a built-in one, such as a library's own `cube()`, replaces it. A `use`d file no longer sees the main file's variables and definitions, files that `use` each other see each other's, and `$children` belongs to the module it is written in.
- `rotate_extrude()` keeps holes in its profile open and accepts a profile that was cut at the axis.
- `hull()` no longer folds when many points are almost in one plane.
- `polyhedron()` keeps a closed surface closed whatever the shape of its faces, bends a face that is not flat the way OpenSCAD does, and turns a surface that is inside out.
- `linear_extrude()` takes outlines that touch themselves, such as gear teeth.
- `[for (; condition; step) …]` parses, adding vectors of different lengths keeps the shorter length, and `search()` finds a vector in the first column of a table.
