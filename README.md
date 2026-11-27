# honeycomb-wall

A planner for a Honeycomb Storage Wall of arbitrary shape (an attic wall, say):
draw the wall in 2D, get printable plates that follow its outline and accept
the standard inserts, hooks and shelves.

Rust, native and WebAssembly. No Node toolchain.

## Layout

- `hsw-core` — geometry with no UI: the standard's dimensions (`dims`), the
  cell lattice (`hex`), polygons (`polygon`), the wall document and its JSON
  file (`wall`), the cells a wall has and which of them it cuts (`layout`),
  their split into plates that fit a printer (`plates`), each plate as a
  watertight solid (`solid`, `mesh`), STL and 3MF files and the numbered
  assembly plan (`stl`, `export`), outlines read from SVG and DXF (`import`).
- `hsw-app` — the planner itself, in egui: one program for the desktop and
  for the browser.

## Commands

```sh
cargo test
cargo clippy --all-targets
cargo run -p hsw-app                 # desktop
trunk serve --config hsw-app         # browser, on http://127.0.0.1:8080
```

## Compatibility

The dimensions in `hsw-core/src/dims.rs` are what make a plate compatible with
the published accessories. `hsw-core/tests/reference.rs` re-measures every one
of them from the original meshes in `hsw-core/tests/fixtures/`, and proves from
the insert which face of a plate goes against the wall.

Those three STL files are the work of the Honeycomb Storage Wall's designer
([Printables model 152592](https://www.printables.com/model/152592)). Check
that listing's licence before publishing this repository with them in it.

## Roadmap

0. Measured foundation: dimensions, lattice, reference tests. **Done.**
1. 2D editor for the wall outline (egui): polygon, typed lengths, holes.
   **Done.**
2. The honeycomb inside the outline: whole, cut and outside cells.
   **Done.**
3. Splitting into plates that fit a printer bed. **Done.**
4. Watertight meshes, STL and 3MF export. **Done.**
5. 3D view, display only. **Done.**
6. A photograph to trace over, outlines imported from SVG and DXF, a
   numbered assembly plan. **Done.**
