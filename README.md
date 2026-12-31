<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/logo-dark.png">
    <img src="docs/logo.png" alt="Textura — procedural PBR textures" width="520">
  </picture>
</p>

<p align="center">
  <a href="https://crates.io/crates/textura"><img src="https://img.shields.io/crates/v/textura.svg" alt="crates.io" height="20"></a>
  <a href="https://github.com/fabian-becker/textura/releases"><img src="https://img.shields.io/github/v/release/fabian-becker/textura?label=binaries" alt="Release binaries" height="20"></a>
  <a href="https://registry.modelcontextprotocol.io"><img src="https://img.shields.io/badge/MCP_Registry-textura-5a4fe8" alt="Official MCP Registry" height="20"></a>
  <a href="https://glama.ai/mcp/servers/fabian-becker/textura"><img src="https://glama.ai/mcp/servers/fabian-becker/textura/badges/score.svg" alt="Textura MCP server on Glama" height="20"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-blue" alt="MIT or Apache-2.0" height="20"></a>
</p>

**Seamless PBR textures from a few lines of code.** Textura is a CPU-only Rust CLI
and stdio MCP server: a material is a small program, rendered in a single call into
albedo, normal, height, roughness, metallic and optional AO, emission and opacity maps. It needs no GPU,
Godot, Python or background service at runtime.

```text
seed = 42
brick = bricks(8, 4, 0.065, 0.085)
grain = fbm(48, 3)
wear = fbm(5, 5)
mask = smoothstep(0.02, 0.42, brick + (grain - 0.5) * 0.16)
clay = mix("#783726", "#cb7650", brick.id)
stone = mix("#82796b", "#c3b9a5", grain)
face = clay * (0.62 + 0.45 * grain + 0.28 * wear)
relief = brick * 0.70 + grain * 0.13 + wear * 0.12
pbr(albedo=mix(stone, face, mask), height=relief,
    roughness=0.56 + grain * 0.32, strength=0.015)
```

<sub>[`examples/brick.tex`](examples/brick.tex) → `preview.png`:</sub>

<img src="docs/brick.png" alt="Brick contact sheet: lit sphere, 2×2 tile, then albedo, normal, height, roughness and metallic" width="636">

## Gallery

Every sphere below is Textura's own preview of a recipe in [`examples/`](examples).
Click one to open its source, or see the [function gallery](docs/functions.md) to write
your own.

<table>
  <tr>
    <td align="center"><a href="examples/brick.tex"><img src="docs/gallery/brick.png" width="170" alt="Weathered red brick" title="Weathered red brick"></a><br><b>brick</b></td>
    <td align="center"><a href="examples/slate.tex"><img src="docs/gallery/slate.png" width="170" alt="Slate paving on sand" title="Slate paving on sand"></a><br><b>slate</b></td>
    <td align="center"><a href="examples/foundry.tex"><img src="docs/gallery/foundry.png" width="170" alt="Pressed steel plates with rust" title="Pressed steel plates with rust"></a><br><b>foundry</b></td>
    <td align="center"><a href="examples/rust.tex"><img src="docs/gallery/rust.png" width="170" alt="Oxidized steel" title="Oxidized steel"></a><br><b>rust</b></td>
  </tr>
  <tr>
    <td align="center"><a href="examples/marble.tex"><img src="docs/gallery/marble.png" width="170" alt="Veined limestone" title="Veined limestone"></a><br><b>marble</b></td>
    <td align="center"><a href="examples/paint.tex"><img src="docs/gallery/paint.png" width="170" alt="Worn enamel over brushed metal" title="Worn enamel over brushed metal"></a><br><b>paint</b></td>
    <td align="center"><a href="examples/pavers.tex"><img src="docs/gallery/pavers.png" width="170" alt="Eroded aggregate pavers" title="Eroded aggregate pavers"></a><br><b>pavers</b></td>
    <td align="center"><a href="examples/old_brick.tex"><img src="docs/gallery/old_brick.png" width="170" alt="Old hand-made brick" title="Old hand-made brick"></a><br><b>old_brick</b></td>
  </tr>
  <tr>
    <td align="center"><a href="examples/lava.tex"><img src="docs/gallery/lava.png" width="170" alt="Cooling lava with a glowing emission map" title="Cooling lava with a glowing emission map"></a><br><b>lava</b></td>
    <td align="center"><a href="examples/grate.tex"><img src="docs/gallery/grate.png" width="170" alt="Perforated painted steel with an opacity cutout" title="Perforated painted steel with an opacity cutout"></a><br><b>grate</b></td>
    <td align="center"><a href="examples/azulejo.tex"><img src="docs/gallery/azulejo.png" width="170" alt="Hand-painted glazed tiles" title="Hand-painted glazed tiles"></a><br><b>azulejo</b></td>
    <td align="center"><a href="examples/leaf_litter.tex"><img src="docs/gallery/leaf_litter.png" width="170" alt="Autumn leaves over twigs and soil" title="Autumn leaves over twigs and soil"></a><br><b>leaf_litter</b></td>
  </tr>
  <tr>
    <td align="center"><a href="examples/pebbles.tex"><img src="docs/gallery/pebbles.png" width="170" alt="River pebbles in wet sand" title="River pebbles in wet sand"></a><br><b>pebbles</b></td>
    <td align="center"><a href="examples/parquet.tex"><img src="docs/gallery/parquet.png" width="170" alt="Oak parquet in a herringbone" title="Oak parquet in a herringbone"></a><br><b>parquet</b></td>
    <td align="center"><a href="examples/tomettes.tex"><img src="docs/gallery/tomettes.png" width="170" alt="Old hexagonal terracotta tiles" title="Old hexagonal terracotta tiles"></a><br><b>tomettes</b></td>
    <td align="center"><a href="examples/hex_deck.tex"><img src="docs/gallery/hex_deck.png" width="170" alt="Spaceship deck with light in the seams" title="Spaceship deck with light in the seams"></a><br><b>hex_deck</b></td>
  </tr>
  <tr>
    <td align="center"><a href="examples/mossy_cobbles.tex"><img src="docs/gallery/mossy_cobbles.png" width="170" alt="Cobbles overgrown with moss" title="Cobbles overgrown with moss"></a><br><b>mossy_cobbles</b></td>
    <td align="center"><a href="examples/mosaic.tex"><img src="docs/gallery/mosaic.png" width="170" alt="Floor mosaic laid after a picture" title="Floor mosaic laid after a picture"></a><br><b>mosaic</b></td>
    <td align="center"><a href="examples/trim.tex"><img src="docs/gallery/trim.png" width="170" alt="Trim sheet with panels, vents, lamps and a pipe" title="Trim sheet with panels, vents, lamps and a pipe"></a><br><b>trim</b></td>
    <td align="center"><a href="examples/roof.tex"><img src="docs/gallery/roof.png" width="170" alt="Mossy roof of round clay tiles" title="Mossy roof of round clay tiles"></a><br><b>roof</b></td>
  </tr>
</table>

## Install

- **Prebuilt binary** for Windows, Linux or macOS from
  [GitHub releases](https://github.com/fabian-becker/textura/releases). No Rust
  toolchain needed. Unzip it and put `textura` (`textura.exe`) on PATH. Each archive
  also contains `examples/`, `docs/language.md` and the licenses.
- **With Rust:** `cargo install textura`. Add `--no-default-features` for a CLI-only
  build without the MCP server.

## Quick start

```sh
textura check examples/brick.tex
textura eval examples/brick.tex --size 256 --out brick-v1
```

Open `brick-v1/preview.png`. Its top row is a lit sphere and a lit 2×2 repeat for
spotting seams. Below them is a captioned strip of every exported channel. A constant
channel shows its value, e.g. `METALLIC 0.00`, and a normal map without relief reads
`FLAT`. The lighting is an approximation: roughness sets the size and brightness of the
highlight, and AO darkens the soft light but not the direct key light.

An agent can render without writing an input file:

```sh
echo 'pbr(albedo=mix("#493529", "#ab8361", fbm(5, 6)))' | textura eval - --out walnut
```

Iterate by editing `brick-v1/material.tex` and rerunning into a **new** directory:

```sh
textura eval brick-v1/material.tex --size 2048 --out brick-final
```

- `--seed` and `--set` render [variants](#variants) without editing the source.
- `--size 1024x512` renders a map that is [not square](#maps-that-are-not-square).
- The parent directory must exist. Textura refuses to reuse an output directory.
- The output directory appears once it is complete. A failed bake or write leaves none, so
  the same name can be used again. Only a killed process can leave a `.textura-*` directory
  beside it.
- A program with many filters can take too much memory at 4096 but not on a small preview.
  `eval` then prints a warning that names the largest size that works, also over MCP.
- `textura example` prints a working script.
- `check` validates syntax and types without sampling. Field-dependent errors such
  as division by zero are caught during rendering.

<details>
<summary><b>Build from a checkout</b></summary>

Stable Rust (edition 2024):

```sh
cargo build --release --locked
cargo run --release -- eval examples/brick.tex --size 256 --out out/brick
cargo test --locked
```

The executable is `target/release/textura` (`.exe` on Windows). To regenerate the
README images, gallery, icon source and function thumbnails, run
`cargo test --release -- --ignored docs_images`.

</details>

<details>
<summary><b>Use it as a Rust library</b></summary>

The crate is also a library, with the same functions that the command line and the MCP
server use. Leave out the server's dependencies with `default-features = false`:

```rust
use textura::{Options, Size, compile, evaluate};

let program = compile("h = fbm(5, 6) pbr(albedo=h, height=h)", &())?;
let (preview, _) = evaluate(&program, Size::new(256, None)?, None, Options::default())?;
```

`preview` is a PNG. Pass a folder in place of the first `None` to write the maps, and a
`Folder` in place of `&()` for programs that include files or name images.

</details>

## MCP server

One `eval` call returns an inline contact sheet **and** writes the complete material.

```json
{
  "code": "seed = 7 h = voronoi(8) pbr(albedo=mix(\"#534844\", \"#dbceae\", h), height=h)",
  "size": 256,
  "out": "stone-v1"
}
```

Omit `out` for a memory-only preview.

| Tool | Arguments and behavior |
|---|---|
| `eval` | `code`, optional `size` (256), optional `height` for maps that are not square, optional `out`, optional `seed` and `set` for a [variant](#variants), which becomes the active program. Only successful renders replace the active source. |
| `inspect` | No arguments. Returns the active program and the [language reference](docs/language.md). |
| `export` | `out`, optional `size` (2048) and `height`. Re-bakes the active program and returns a preview. Optional `seed` and `set` bake a variant and leave the active program as it is. |
| `tx` | `action`: `checkpoint`, `rollback`, `undo` (8 prior sources), or `reset`. Never modifies exported files. |

Images and included files are read from the output root and nowhere else.

Each stdio process has its own in-memory history and one checkpoint. Calls run one after
another in the order they arrive. A call that is cancelled while it waits is skipped; a
render that has started runs to its end. Restarting clears state.
`out` must be a new single folder name (1–80 ASCII letters, digits, `_` or `-`).

<details>
<summary><b>Client configuration</b></summary>

Create an empty output root once, then configure the client to launch the binary with
`mcp` and that existing directory:

```json
{
  "mcpServers": {
    "textura": {
      "command": "textura",
      "args": ["mcp", "/absolute/path/to/textura-out"]
    }
  }
}
```

Use an absolute path to `textura.exe` (or `target/release/textura.exe`) if it isn't on
PATH. The default build includes the server.

The server accepts both discovery-first (`server/discover` with request metadata) and
initialize-first clients. Hermes can use its default `protocol: auto`; no legacy
override is required. Restart the server after rebuilding the binary.

</details>

Textura is listed in the [Official MCP Registry](https://registry.modelcontextprotocol.io)
and on [Glama](https://glama.ai/mcp/servers/fabian-becker/textura). On Glama you can
browse the tools and try them in the [MCP Inspector](https://glama.ai/mcp/inspector)
before installing.
<sub>mcp-name: io.github.fabian-becker/textura</sub>

## Writing materials

### Layers

<img src="docs/slate.png" alt="Slate contact sheet: worn slate paving on sand" width="636">

```text
seed = 12
h = fbm(6, 5)
base = surface(albedo="#b8bac0", roughness=0.25, metallic=1)
coat = surface(albedo="#995228", height=h, roughness=0.85)
pbr(layer(base, coat, smoothstep(0.45, 0.52, h)), strength=0.01)
```

`surface` bundles albedo, height, roughness and metallic. `layer(base, coat, mask)`
blends all four using one clamped mask: 0 selects base and 1 selects coat. Nest
layers or read a named surface's fields (e.g. `base.height`). Normals are derived
once from the combined height, so set `strength` on `pbr`, not on `surface`.

### Rich color and uneven edges

<img src="docs/old_brick.png" alt="Old brick contact sheet: uneven, individually colored bricks with worn edges, soot and lime" width="636">

[`examples/old_brick.tex`](examples/old_brick.tex) builds on three general functions:

```text
b = warp(bricks(12, 4, 0.09, 0.09), dx, dy)
face = warp(fbm(12, 6), b.id * 9, b.id * 5)
clay = ramp(b.id, 0, "#402a28", 0.12, "#74382b", 0.45, "#9c4a33", 0.8, "#b8623f", 1, "#c98d62")
```

- `warp(field, dx, dy)` moves any expression by an offset: a constant shifts it, noise
  bends it, and an `.id` gives every brick or cell its own grain.
- `rotate(field, x, y)` turns a pattern along a whole-number direction, so it still tiles.
- `ramp(x, position, value, ...)` maps a field to a palette. With scalar values it works
  as levels.

If your engine multiplies the texture by a material color, add
`preview_tint="#b34f3d"` to `pbr`. The sphere and the 2×2 tile then show the tinted
result. The exported maps and `material.tres` stay untinted.

The [language reference](docs/language.md) starts with a recipe for materials that do
not look like plastic.

### Shapes from coordinates

```text
tile = grid(3, 3, 0.012, 0.022)
r = sqrt(tile.x * tile.x + tile.y * tile.y)
petals = smoothstep(0, 0.02, 0.28 + 0.08 * cos(atan2(tile.y, tile.x) * 8) - r)
glaze = mix("#f0ece0", "#2a55ae", petals)
```

`grid`, `bricks`, `hexagons`, `herringbone` and `voronoi` give each unit a random `.id` and
its own `.x` and `.y` from the center, -0.5 to 0.5, or a little more in hexagons and Voronoi
cells. What you draw with them tiles by construction. The first three also count their units
in `.col` and `.row`, for courses of another color: `mix(red, dark, threshold(mod(b.row, 6), 0))`.
[`azulejo.tex`](examples/azulejo.tex) paints its whole ornament this way. To let grain
follow each unit, sample it at those coordinates: `at(fbm(6, 4), b.x + b.id * 9, b.y)`. That is how
the grain runs along every plank of [`parquet.tex`](examples/parquet.tex).

### Scattered shapes

<img src="docs/leaf_litter.png" alt="Leaf litter contact sheet: beech and maple leaves lying on each other" width="636">

```text
s = scatter(leaf(0.46, 0.08), 8, size=1.1..1.8, layers=4)
rib = 1 - smoothstep(0.004, 0.016, abs(s.x))
leaves = surface(albedo=ramp(s.id, 0, "#4b2a17", 1, "#c99b45") + rib * 0.1, height=0.2 + s * 0.6)
floor = layer(ground, leaves, s.mask)
```

`scatter(stamp, n, ...)` strews copies of a shape over the tile, with random place, turn,
size, height and presence. `disc`, `box`, `polygon` and `leaf` are ready to use; any scalar
field drawn around the middle of the tile works as a stamp too, like the maple leaf in
[`leaf_litter.tex`](examples/leaf_litter.tex). `s.id`, `s.x` and `s.y` belong to the piece
on top, so its color and veins follow it. Flat pieces lie on each other; with `stack=0`
they merge like the stones in [`pebbles.tex`](examples/pebbles.tex).

`rows`, `stagger` and `order` lay the pieces in overlapping rows instead, mostly with `jitter=0` and `turn=0`:

```text
scales = scatter(disc(0.5, 0.2), 8, rows=32, stagger=0.5, order=1, jitter=0, turn=0)
```

`order=1` puts each row on the one above it, for fish scales or waves, and `order=-1` under it,
like the tiles of [`roof.tex`](examples/roof.tex).

### Height effects and presets

<img src="docs/foundry.png" alt="Foundry contact sheet: edge-polished plates with scratched steel and rust" width="636">

```text
seed = 23
bare = preset("steel")
oxide = preset("rust")
wear = scratches(9, 0.045, -25)
mask = smoothstep(0.42, 0.56, fbm(5, 5)) * (1 - wear)
panel = layer(bare, oxide, mask)
pbr(panel, strength=0.015, ao=occlusion(panel.height, 0.035, 0.02))
```

Presets `"steel"`, `"rust"` and `"concrete"` return regular surfaces. Use them
directly, layer them, or read their channels to build a new surface. All random
variation uses the program seed. `directional_noise`, `scratches` and the wrapped
filters (`blur`, `erode`, `slope_blur`, `curvature`, `occlusion`, `distance`) are ordinary
functions. `distance(mask)` measures how far each point is from a mask, for halos, outlines
and worn edges as in [`hex_deck.tex`](examples/hex_deck.tex).

Set `ao=...` on the final `pbr` (not `surface`) to export an AO map and modulate
ambient lighting in the preview. The albedo stays unshaded. Without `ao`, the output
is the original five maps.

`emission=color` adds a glow map, with `emission_strength=3` on `pbr` as its brightness in
the engine. `opacity=field` adds an opacity map and the alpha channel of the albedo. It
blends by default; `cutout=0.5` on `pbr` cuts hard-edged holes. Both belong to a surface
like the other channels, so `layer` mixes them, or go last: `pbr(s, opacity=holes)`. See
[`lava.tex`](examples/lava.tex), [`hex_deck.tex`](examples/hex_deck.tex) and
[`grate.tex`](examples/grate.tex).

### Functions and shared files

```text
fn dusty(base, amount) {
  recess = 1 - occlusion(base.height, 0.04, 0.08)
  return layer(base, surface(base, albedo="#a89a82", roughness=0.95), recess * amount)
}
pbr(dusty(stone, 0.7))
```

A function takes and returns fields or surfaces, so an aging effect works on every material.
Collect your functions in a file and share them:

```text
include "lib/aging.tex"
pbr(moss(stone, 0.5))
```

[`examples/lib/aging.tex`](examples/lib/aging.tex) has `moss`, `worn` and `trodden`;
[`mossy_cobbles.tex`](examples/mossy_cobbles.tex) and [`parquet.tex`](examples/parquet.tex) use
it. An included file holds definitions only. Its path starts at the file that includes it, or
at the working directory for a program from standard input, and cannot leave that folder. The
exported `material.tex` contains the included text and needs no other file.

### Variants

Give the values that may vary a name, and change them from outside:

```text
clay = "#783726"
rows = 8
b = bricks(rows, 4, 0.065, 0.085)
pbr(albedo=clay * (0.6 + b.id * 0.4), height=b)
```

```sh
textura eval wall.tex --out wall-blue --seed 7 --set clay=#34567a --set rows=12
```

`--set` replaces a constant that the program defines outside of functions with a number or a
`#RRGGBB` color. `--seed` replaces the seed or adds one. `check` takes both, too, and over MCP
they are the fields `"seed": 7` and `"set": {"clay": "#34567a", "rows": 12}`. The exported
`material.tex` is the changed program and gives the same maps without any options. Constants
from included files cannot be set, except in an exported `material.tex`, which contains them.

### Images

```text
fish = image("images/fish.png")
g = grid(56, 56, 0.05, 0.12)
u = grid(1, 1)
stone = at(fish, u.x - g.x / 56, u.y - g.y / 56)
```

`image` reads a PNG as a color field, with `.gray` and `.alpha` as scalars, for example for a
height map. It works with everything else: here each stone of [`mosaic.tex`](examples/mosaic.tex)
takes the mean color of the picture under it. A photo rarely tiles, so
`image("photo.png", 0.2)` blends its edges, and `image("logo.png", 0)` keeps them for pictures
on single tiles or scattered pieces. The rules for paths are those of `include`; an export
contains copies of the images in `inputs/`.

### Maps that are not square

<img src="docs/trim.png" alt="Trim sheet contact sheet: strips with panels, hazard stripes, vents, lamps, a beam, a pipe and tread plate" width="636">

```sh
textura eval examples/trim.tex --size 1024x512 --out trim
```

One side can be up to 16 times the other. Counts, radii and offsets refer to the shorter side,
and the longer one shows more of the same, so a brick keeps its shape and the edges still meet.
Hexagons, herringbones and patterns turned by `rotate` are stretched by at most 4 % to fit. If
that is not enough, the error names a size that works; whole squares such as 2:1 always do.
For a trim sheet, a count of 0 makes a `grid` span the whole map: [`trim.tex`](examples/trim.tex)
picks its strips by `grid(0, 0).y` and lines up rivets with `grid(12, 0)`. A map covers the UV
range 0 to 1 once, so the UVs of a mesh need the same proportions.

### One mask, four channels

```text
seed = 91
fine = fbm(40, 3)
rust = smoothstep(0.46, 0.54, fbm(5, 5) + (fine - 0.5) * 0.28)
oxide = mix("#582410", "#cf742e", fine)
base = mix("#616d79", "#a1abb0", fine)
pbr(albedo=mix(base, oxide, rust), height=0.4 + rust * fine * 0.35,
    roughness=0.27 + rust * 0.60, metallic=1 - rust, strength=0.009)
```

**Reference:** the [function gallery](docs/functions.md) shows every generator and
filter as a picture. The [language reference](docs/language.md) lists every
expression, channel default, operator rule and script limit. The MCP `inspect` tool
returns the same reference together with the active source.

## Game engines and Sculta

Bake a **UV-mapped Sculta model and a Godot 4 material in one call** from the
repository root (the example uses a small real Sculta export):

```sh
textura eval examples/foundry.tex --size 1024 --out panel-v1 --target godot --mesh tests/fixtures/panel.glb --slot panel
```

All targets retain the source, preview and individual maps. Emission, its strength and
transparency (blended or cut out) carry over into `material.tres` and `textured.glb`.

| Option | Additional output |
|---|---|
| `--target maps` (default) | None. |
| `--target orm` | `orm.png`: linear RGB8, red = ambient visibility (255 if omitted), green = roughness, blue = metallic. |
| `--target godot` | `orm.png` and `material.tres`, a Godot 4 `ORMMaterial3D`. |
| `--target unreal` | `orm.png`; `normal.png` is in the DirectX convention (-Y, green flipped). |
| `--target unity` | `mask.png`: linear RGBA8, red = metallic, green = ambient visibility (255 if omitted), blue = detail mask (always 255), alpha = smoothness (1 - roughness). |
| `--mesh path.glb` | `orm.png` and `textured.glb` with embedded albedo, OpenGL normal and ORM textures. Works with every target but `unreal`, because glTF needs OpenGL normals. |
| `--slot name` | Only replace primitives using this exact **material name**, not the mesh or node name. Requires `--mesh`. |

For Godot, copy `material.tres`, `albedo.png`, `normal.png`, `orm.png` and, if present,
`emission.png` together anywhere inside the project, then assign the resource to a mesh. Alternatively, drop
**only** `textured.glb` into the project. Height stays separate: neither output
enables parallax or displacement. The preview shows the material, not the supplied
geometry, and always OpenGL normals.

For **Unreal**, turn sRGB off for `orm.png` and connect red to Ambient Occlusion, green to
Roughness and blue to Metallic. Import `normal.png` as a normal map and leave Flip Green
Channel off.

For **Unity**, import `normal.png` as a normal map and turn sRGB off for `mask.png` and the
other data maps. In HDRP, `mask.png` is the Mask Map; its white detail mask lets a detail
map act everywhere. In URP Lit, use `mask.png` as both the Metallic Map and the Occlusion
Map, with Smoothness 1 and Metallic Alpha as its source.

### Sculta handoff

1. Finalize geometry in Sculta and use `| unwrap() | mat("panel")` as in
   [panel.sculta](examples/panel.sculta). Export as a binary glTF 2.0 file.
2. Run Textura last, because Sculta's re-export can discard PBR maps. Textura doesn't
   invoke Sculta or modify the input. It replaces the **whole** material on all
   selected primitives with one PBR material; omit `--slot` to select
   everything. Unselected materials and the original UVs are retained.
3. Use a self-contained GLB with one embedded BIN buffer (≤256 MiB) and
   `TEXCOORD_0` on selected primitives. External images, missing UVs and unmatched
   slots are rejected before creating the destination.
   [The test fixture](tests/fixtures/panel.glb) was exported by Sculta 0.4.8-dev.

MCP `eval` and `export` take the same optional `target`, `mesh` and `slot` fields.
For MCP, put the input GLB **directly under the configured output root** and pass its
filename, not a path. Use a new `out` folder for every bake.

```json
{
  "code": "seed = 3 pbr(preset(\"steel\"))",
  "out": "panel-v1",
  "size": 1024,
  "target": "godot",
  "mesh": "panel.glb",
  "slot": "panel"
}
```

<details>
<summary><b>Repeat the Godot engine check</b></summary>

Use a fresh directory, e.g. `target/godot-test`. Copy
[the smoke script](tests/godot_smoke.gd) there as `check.gd` and create
`project.godot` containing `config_version=5`. From the repository root:

```sh
textura eval examples/foundry.tex --size 256 --out target/godot-test/foundry --target godot --mesh tests/fixtures/panel.glb --slot panel
godot --headless --path target/godot-test --import
godot --headless --path target/godot-test --script res://check.gd
```

</details>

## Output

| File | Encoding |
|---|---|
| albedo.png | RGB8, or RGBA8 with the opacity as alpha; use as sRGB color |
| normal.png | RGB8 tangent-space, OpenGL +Y (DirectX -Y with `--target unreal`), wrapped central differences |
| height.png | Grayscale 16-bit, white is high |
| ao.png | Optional grayscale 8-bit ambient visibility |
| emission.png | Optional RGB8; use as sRGB color |
| opacity.png | Optional grayscale 8-bit, white is solid |
| roughness.png, metallic.png | Grayscale 8-bit, white is rough / metallic |
| preview.png | Captioned contact sheet |
| material.tex | Input source for further edits, with all included files |
| inputs/ | Only with images: copies of the files that material.tex reads |

Treat all maps except albedo and emission as non-color data. Textura does not import graphs from
other texture editors.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your
option.
