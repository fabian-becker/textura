# Textura

<p align="center">
  <img src="docs/logo.png" alt="Textura — procedural PBR textures" width="600">
</p>

A CPU-only Rust CLI and stdio MCP server for authoring seamless PBR textures in a single call.
A material is a small program, not a series of editor commands. No Godot,
Python, GPU or background service is required at runtime.

![Brick: shaded sphere, tiling, albedo, normal, roughness, height](docs/brick.png)

## Install

Download a prebuilt binary for Windows, Linux or macOS from
[GitHub releases](https://github.com/fabian-becker/textura/releases) — no Rust
toolchain needed. Unzip it and put `textura` (`textura.exe`) on PATH. Each
archive also contains `examples/`, `docs/language.md` and the licenses.

With a Rust toolchain: `cargo install textura` (add `--no-default-features`
for a CLI-only build without the MCP server).

## Try it

Or build with stable Rust (edition 2024). From a checkout:

```sh
cargo build --release --locked
cargo run --release -- check examples/brick.tex
cargo run --release -- eval examples/brick.tex --size 256 --out out
```

The standalone executable is `target/release/textura` (`.exe` on Windows).
With the binary on PATH, an agent can render without writing an input file:

```sh
echo 'pbr(albedo=mix("#493529", "#ab8361", fbm(5, 6)))' | textura eval - --out walnut
```

Open `out/preview.png`: top row is a lit sphere, a 2×2 repeat and albedo;
bottom row is the normal map, roughness and height. Lighting is an approximation.
Edit `out/material.tex` and rerun with a **new output directory**. For example:

```sh
textura eval out/material.tex --size 2048 --out brick-final
```

The parent directory must exist. Textura refuses to reuse an output directory.
Read outputs only after exit code 0; a failed bake or write may leave an incomplete
directory. `textura example` prints a working script. `textura check FILE` checks
syntax and types without sampling; field-dependent errors such as division by
zero are caught during rendering. Run tests with `cargo test --locked`.

## One-call MCP workflow

Listed in the [Official MCP Registry](https://registry.modelcontextprotocol.io)
as `io.github.fabian-becker/textura` — MCP Registry name:
`mcp-name: io.github.fabian-becker/textura`.

<a href="https://glama.ai/mcp/servers/fabian-becker/textura"><img src="https://glama.ai/mcp/servers/fabian-becker/textura/badges/score.svg" alt="Textura MCP server on Glama" height="20"></a>

On [Glama](https://glama.ai/mcp/servers/fabian-becker/textura) you can browse the
server's tools and check its quality score, and test it online with the
[MCP Inspector](https://glama.ai/mcp/inspector) before installing it.

The server accepts both discovery-first (`server/discover` with request metadata)
and initialize-first clients. Hermes can use its default `protocol: auto`; no
legacy override is required. Restart the server after rebuilding the binary.

The default build includes the server. For the smaller CLI-only executable use
`cargo build --release --locked --no-default-features` instead. To run the server,
create an empty output root once, then configure the client to launch the default
binary with `mcp` and that existing directory. Replace `<repo>` with the absolute
path to your checkout and drop `.exe` on other platforms. Example configuration:

```json
{
  "mcpServers": {
    "textura": {
      "command": "<repo>/target/release/textura.exe",
      "args": ["mcp", "<repo>/out"]
    }
  }
}
```

Call `eval` with these arguments to get an inline PNG **and** write a complete
material in one request. Omit `out` for a memory-only preview.

```json
{
  "code": "seed = 7 h = voronoi(8) pbr(albedo=mix(\"#534844\", \"#dbceae\", h), height=h)",
  "size": 256,
  "out": "stone-v1"
}
```

| Tool | Arguments and behavior |
|---|---|
| `eval` | `code`, optional `size` (256), optional `out`. Only successful renders replace the active source. |
| `inspect` | No arguments. Returns the active program and [language reference](docs/language.md). |
| `export` | `out`, optional `size` (2048). Re-bakes the active program and returns a preview. |
| `tx` | `action`: `checkpoint`, `rollback`, `undo` (8 prior sources), or `reset`. Never modifies exported files. |

Each stdio process has its own in-memory history and one checkpoint. Sequential
calls only: a concurrent render can return a busy error. Restarting clears state.
`out` must be a new single folder name (1–80 ASCII letters, digits, `_` or `-`).

## Godot, ORM and Sculta

Bake a **UV-mapped Sculta model and a Godot 4 material in one call** from the
repository root (the example uses a small real Sculta export):

```sh
textura eval examples/foundry.tex --size 1024 --out panel-v1 --target godot --mesh tests/fixtures/panel.glb --slot panel
```

All targets retain the source, preview, individual maps and optional AO.

| Option | Additional output |
|---|---|
| `--target maps` (default) | None. |
| `--target orm` | `orm.png`: linear RGB8, red = ambient visibility (255 if omitted), green = roughness, blue = metallic. |
| `--target godot` | `orm.png` and `material.tres`, a Godot 4 `ORMMaterial3D`. |
| `--mesh path.glb` | `orm.png` and `textured.glb` with embedded albedo, OpenGL normal and ORM textures, regardless of target. |
| `--slot name` | Only replace primitives using this exact **material name**, not the mesh or node name. Requires `--mesh`. |

For Godot, copy `material.tres`, `albedo.png`, `normal.png` and `orm.png` together
anywhere inside the project, then assign the resource to a mesh. Alternatively,
drop **only** `textured.glb` into the project. Height stays separate: neither
output enables parallax or displacement. The preview shows the material, not
the supplied geometry.

### Sculta handoff

1. Finalize geometry in Sculta and use `| unwrap() | mat("panel")` as in
   [panel.sculta](examples/panel.sculta). Export as a binary glTF 2.0 file.
2. Run Textura last. Sculta's re-export can discard PBR maps. Textura doesn't
   invoke Sculta or modify the input. It replaces the **whole** material on
   all selected primitives with one opaque PBR material; omit `--slot` to
   select everything. Unselected materials and the original UVs are retained.
3. Use a self-contained GLB with one embedded BIN buffer (≤256 MiB) and
   `TEXCOORD_0` on selected primitives. External images, missing UVs and
   unmatched slots are rejected before creating the destination.
   [The test fixture](tests/fixtures/panel.glb) was exported by Sculta 0.4.8-dev.

MCP `eval` and `export` take the same optional `target`, `mesh` and `slot` fields.
For MCP, put the input GLB **directly under the configured output root** and
pass its filename, not a path. Use a new `out` folder for every bake. Example
`eval` arguments:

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

To repeat the engine check, use a fresh directory, e.g. `target/godot-test`.
Copy [the smoke script](tests/godot_smoke.gd) there as `check.gd` and create
`project.godot` containing `config_version=5`. From the repository root:

```sh
textura eval examples/foundry.tex --size 256 --out target/godot-test/foundry --target godot --mesh tests/fixtures/panel.glb --slot panel
godot --headless --path target/godot-test --import
godot --headless --path target/godot-test --script res://check.gd
```

## Material layers

![Slate over sand, using a warped Voronoi mask](docs/slate.png)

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
once from the combined height; set `strength` on `pbr`, not `surface`.

## Height effects and presets

![Foundry: edge-polished plates with scratched steel and rust](docs/foundry.png)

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
filters (`erode`, `slope_blur`, `curvature`, `occlusion`) are ordinary functions:
see the [language reference](docs/language.md) for signatures, ranges and limits.

Set `ao=...` on the final `pbr` (not `surface`) to export an AO map and modulate
ambient lighting in the preview. The albedo remains unshaded. Without `ao` the
original five-map output is unchanged.

## Worked example

```text
seed = 91
fine = fbm(40, 3)
rust = smoothstep(0.46, 0.54, fbm(5, 5) + (fine - 0.5) * 0.28)
oxide = mix("#582410", "#cf742e", fine)
base = mix("#616d79", "#a1abb0", fine)
pbr(albedo=mix(base, oxide, rust), height=0.4 + rust * fine * 0.35,
    roughness=0.27 + rust * 0.60, metallic=1 - rust, strength=0.009)
```

The [language reference](docs/language.md) lists every expression, channel
default, operator rule and script limit. The MCP `inspect` tool returns the same
reference together with the active source.

## Output

| File | Encoding |
|---|---|
| albedo.png | RGB8; use as sRGB color |
| normal.png | RGB8 tangent-space, OpenGL +Y, wrapped central differences |
| height.png | Grayscale 16-bit, white is high |
| ao.png | Optional grayscale 8-bit ambient visibility |
| roughness.png, metallic.png | Grayscale 8-bit, white is rough / metallic |
| preview.png | Six-panel contact sheet |
| material.tex | Input source for further edits |

Treat all maps except albedo as non-color data. Recipes: [brick](examples/brick.tex),
[marble](examples/marble.tex), [rusted steel](examples/rust.tex), [slate paving](examples/slate.tex),
[worn enamel](examples/paint.tex), [foundry steel](examples/foundry.tex)
and [eroded paving](examples/pavers.tex). Textura does not import graphs from other texture editors.

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your
option.
