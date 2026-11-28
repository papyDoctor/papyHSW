# papyHSW

[![Publish to GitHub Pages](https://github.com/papyDoctor/papyHSW/actions/workflows/pages.yml/badge.svg)](https://github.com/papyDoctor/papyHSW/actions/workflows/pages.yml)
[![Open the planner](https://img.shields.io/badge/open-the_planner-2ea44f.svg)](https://papydoctor.github.io/papyHSW/)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2024_edition-orange.svg?logo=rust)](https://www.rust-lang.org)
[![WebAssembly](https://img.shields.io/badge/runs_in-WebAssembly-654ff0.svg?logo=webassembly&logoColor=white)](https://webassembly.org)
[![Built with egui](https://img.shields.io/badge/built_with-egui-4a90d9.svg)](https://github.com/emilk/egui)

A planner for a
[Honeycomb Storage Wall](https://www.printables.com/model/152592-honeycomb-storage-wall)
of any shape: an attic wall under a sloping roof, a wall round a window.
Draw the wall, and get printable plates that follow its outline and accept
the standard inserts, hooks and shelves.

**[Open the planner in your browser](https://papydoctor.github.io/papyHSW/)**: nothing to install.

Rust, for the desktop and, as WebAssembly, for the browser. No Node toolchain.

## What it does

1. **Draw the wall** in 2D: an outline of straight edges and arcs of a
   circle, with holes of the same kind or simply round. Drag points and
   edges, bend an edge into an arc, or type lengths, angles and radii. Trace
   over a photograph, or import the outline from an SVG or DXF drawing.
2. **Lay the honeycomb** over it. Cells wholly on the wall are standard
   cells; cells the wall cuts are shown apart. Slide the honeycomb under the
   outline to choose what gets cut.
3. **Split it into plates** that fit your printer's bed (250 × 250 mm unless
   you say otherwise). Plates join along the same zigzag as the original
   ones.
4. **Look at it** in 3D.
5. **Export** one STL or 3MF file per plate, and a numbered plan of where
   each one goes.

### What comes out

- A whole cell has the standard stepped bore, measured from the designer's
  own meshes, so it takes the standard inserts.
- A cell the wall cuts cannot take an insert. It gets a plain opening, with
  a 1.6 mm wall left along the edge of the wall.
- A piece holding less wall than one cell is a scrap and is left out: that
  corner of the wall stays bare.
- Every plate is a closed solid, exported lying on the bed, room face down,
  as the original plates are printed.

### The Voronoi decoration

The same wall can be covered with a decoration instead of storage cells: a
flat web of struts between scattered points, chosen under *Pattern* in the
side panel. Set the size of its cells, the width of its struts, its thickness,
and a seed that picks one scattering among all the possible ones.

It has no frame: the struts stop at the edge of the wall and round its holes,
with nothing drawn along them. It is split into plates, shown in 3D and
exported exactly as the honeycomb is. Plates join along struts, each carrying
half the width of the struts on its edge.

### What it does not do

- Curves other than arcs of a circle: ellipses and Bézier curves in an
  imported SVG become runs of short straight edges, and the splines and
  ellipses of a DXF are not read.
- The photograph is not saved with the wall, and its perspective is not
  corrected.
- Mounting hardware and inserts are not part of it: use the original ones.

## Using it

| To | Do |
|---|---|
| Move a point, an edge or a hole | Drag it |
| Add a point | Double-click an edge |
| Bend an edge into an arc | Drag the diamond in its middle |
| Set a length, an angle, a bulge or a radius | Click an edge and type in the side panel |
| Set the diameter of a round hole | Click inside it and type in the side panel |
| Remove a point or a hole | Select it and press Delete |
| Nudge the selection | Arrow keys |
| Slide the honeycomb | Shift + drag, or the two offsets in the side panel |
| Move the view | Drag empty space |
| Zoom | Wheel or pinch |
| Undo, redo | Ctrl/Cmd + Z, Shift + Ctrl/Cmd + Z |

In 3D: drag to turn, Shift + drag to move, wheel to zoom, double-click to
face the wall again.

A wall is saved as a small JSON file (File > Save). The last wall is also
kept and reopened at the next launch.

## Building

```sh
cargo test
cargo clippy --all-targets
cargo run --release -p hsw-app       # desktop
trunk serve --config hsw-app         # browser, on http://127.0.0.1:8080
```

The browser version needs [trunk](https://trunkrs.dev) and the
`wasm32-unknown-unknown` target. `eframe` is held at 0.35, the last version
that builds with Rust 1.92.

### Publishing on GitHub Pages

`.github/workflows/pages.yml` tests, builds and publishes the browser version
on every push to `main`. Once, in the repository's settings: Pages > Source >
**GitHub Actions**.

To build the same files by hand, into `hsw-app/dist`:

```sh
trunk build --release --config hsw-app --public-url ./
```

## Layout

- `hsw-core` — geometry with no UI: the standard's dimensions (`dims`), the
  cell lattice (`hex`), polygons (`polygon`), outlines with arcs and their
  tracing into polygons (`ring`), the wall document and its JSON file
  (`wall`), the cells a wall has and which of them it cuts (`layout`),
  their split into plates that fit a printer (`plates`), each plate as a
  watertight solid (`solid`, `mesh`), the Voronoi decoration (`voronoi`),
  what the two have in common once worked out (`plan`), STL and 3MF files
  and the numbered assembly plan (`stl`, `export`), outlines read from SVG
  and DXF (`import`).
- `hsw-app` — the planner itself, in egui: one program for the desktop and
  for the browser.

## Compatibility

The dimensions in `hsw-core/src/dims.rs` are what make a plate compatible with
the published accessories. `hsw-core/tests/reference.rs` re-measures every one
of them from the original meshes in `hsw-core/tests/fixtures/`, proves from
the insert which face of a plate goes against the wall, and checks that a
generated plate has the size and the volume of the designer's own.

## Credits

The Honeycomb Storage Wall is the work of **RostaP**:
[Honeycomb Storage Wall on Printables](https://www.printables.com/model/152592-honeycomb-storage-wall).
The system, its dimensions and every insert, hook and shelf that fits it are
theirs. This program only works out plates of other shapes that stay
compatible with them.

## Licence

The code of this repository is under the [MIT licence](LICENSE).

That does not cover the three STL files in `hsw-core/tests/fixtures/`. They
are RostaP's meshes, kept here as the reference the tests measure against,
and they are under
[Creative Commons Attribution-NonCommercial 4.0](https://creativecommons.org/licenses/by-nc/4.0/),
the licence of the Printables listing above.

The same licence governs the Honeycomb Storage Wall design itself. A plate
this program generates reproduces that design's cell, so treat what you
print as a remix of RostaP's work: credit them, and do not sell it.
