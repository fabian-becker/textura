# Textura quick reference

Send a complete program each time. Example:

```text
seed = 12
h = fbm(6, 5)
base = surface(albedo="#b8bac0", roughness=0.25, metallic=1)
coat = surface(albedo="#995228", height=h, roughness=0.85)
pbr(layer(base, coat, smoothstep(0.45, 0.52, h)), strength=0.01)
```

Optional seed (u32), then immutable assignments and functions in dependency order, then one
pbr.
No semicolons. Use // comments, "#RRGGBB" colors, 0.5 not .5, + - * / and parentheses.
Scalar fields broadcast to RGB; operators are component-wise and RGB math uses the
encoded color numbers. Generator counts and settings are literal constants or
variables bound to literals, or math on them. Noise and pattern fields repeat across the
UV tile.

## Recipe: avoid flat, plastic results

One color, one noise and constant roughness look like plastic. Build up in this order:

```text
seed = 4
wobble = (fbm(30, 3) - 0.5) * 0.012
b = warp(bricks(12, 4, 0.09, 0.09), wobble, wobble)   // 1. uneven outlines
grain = warp(fbm(12, 6), b.id * 9, b.id * 5)          // 2. different grain per brick
pick = fract(b.id * 97)                               //    second random value per brick
h = b * (0.5 + pick * 0.15 + grain * 0.3)
clay = ramp(b.id, 0, "#402a28", 0.15, "#74382b", 0.6, "#a04c34", 1, "#c98d62")  // 3.
face = mix("#9a8f7e", clay * ramp(grain, 0.25, 0.65, 0.75, 1.25), b)
wear = smoothstep(0.54, 0.66, curvature(h, 0.006))    // 4. edges chip and lighten
open = occlusion(h, 0.02, 0.03)                       // 5. dirt gathers in recesses
dirt = (1 - open) * 0.6 + smoothstep(0.45, 0.7, fbm(3, 5)) * 0.4
pbr(albedo=mix(mix(face, "#cf9a78", wear * 0.6), "#2b2622", dirt), height=h,
    roughness=ramp(grain, 0.3, 0.65, 0.7, 0.92) - wear * 0.12,   // 6. never constant
    ao=open, strength=0.016)
```

- Vary each unit (brick, plank, tile) in color, height and grain. A few clear outliers
  read better than an even spread.
- Work at three scales: stains across the tile, variation per unit, fine grain.
- Judge contrast at game distance: the small ALBEDO panel must still show units and
  stains. If it reads as one flat color, widen the ramps; do not add finer noise.
- If the engine multiplies albedo by a material color, set preview_tint to that color.
  One tint only darkens and shifts a pale map, so keep strong value contrast in it or
  bake the full color.
- Always pass ao and a varying roughness, and connect those maps in the engine.

## Recipe: scatter shapes

```text
seed = 3
s = scatter(leaf(0.5, 0.1), 7, size=1..1.6, layers=3)
rib = 1 - smoothstep(0.004, 0.02, abs(s.x))             // details follow each leaf
spots = at(fbm(5, 4), s.x + s.id * 7, s.y)
soil = fbm(30, 5)
ground = surface(albedo=soil * "#6a5238", height=soil * 0.15, roughness=0.9)
leaves = surface(albedo=ramp(s.id, 0, "#5a3018", 0.5, "#a8652a", 1, "#c9a145")
    * (0.45 + spots) + rib * 0.1, height=0.2 + s * 0.6, roughness=0.5 + spots * 0.3)
floor = layer(ground, leaves, s.mask)
pbr(floor, ao=occlusion(floor.height, 0.02, 0.08), strength=0.03)
```

## Reference

Limits: source up to 64 KiB, 1024 graph nodes including constants and defaults.
The same operation on the same inputs counts once, however often it is written.
Sizes: 16..4096 pixels, square by default (256); use a few pixels per smallest feature.
Noise calls with identical inputs share the same pattern. Values clamp to 0..1
at export.
Longer maps: --size 1024x512, over MCP size and height, one side up to 16 times the other.
All counts and lengths ("tile width") refer to the shorter side, and the longer side shows
more of the same: nothing is stretched, counts are rounded so that it tiles. Hexagons,
herringbones and patterns turned by rotate cannot be rounded that way: they are stretched by
at most 4 %, and if that is not enough, the error names a size that fits. Whole squares (2:1,
3:1) always do.
A count of 0 in grid is one tile across the whole map: for a trim sheet, select strips with
v = grid(0, 0).y + 0.5 and put parts along them with grid(12, 0). Give meshes UVs with the
proportions of the map.

- pbr(albedo=color, height=0, roughness=0.5, metallic=0, strength=0.01).
  Only albedo is required. Strength scales normals, not height, in 0..1.
- Optional ao=occlusion(h, 0.03, 0.02) on pbr writes ao.png. White is open.
- Optional emission=color writes emission.png. emission_strength=1 (0..100) on pbr is the
  brightness engines multiply it by; keep the color itself dark where nothing glows.
- Optional opacity=field (1 solid, 0 clear) writes opacity.png and adds it to albedo.png as
  alpha. Engines blend it; cutout=0.5 on pbr makes hard-edged holes instead (grates, leaves).
- Optional preview_tint="#RRGGBB" on pbr multiplies the lit preview panels by an engine
  material color. The exported maps, the channel panels and material.tres stay untinted.
- surface(...) takes the channels albedo, height, roughness, metallic, emission and opacity.
  Read them back as s.albedo, s.height and so on. layer(base, coat, mask) mixes all of
  them (0 base, 1 coat). Nest layers or name them. surface(s, roughness=0.9) copies s with
  other values for some channels. Finish with pbr(s), pbr(s, strength=0.02) or
  pbr(s, opacity=holes). Normals derive from the final height.
- preset("steel"), preset("rust"), preset("concrete") return surfaces.
- fn name(a, b) { c = a * b  return c + 1 } defines a function. Arguments and result can be
  fields, constants or surfaces, so a whole layer is reusable:
  fn aged(base, amount) { m = fbm(5,5) * amount  return layer(base, preset("rust"), m) }
  and later pbr(aged(stone, 0.8)). It sees the names above it, not itself, and its nodes count
  again for each call with other arguments.
- include "lib/aging.tex" inserts the definitions in another file, which has no seed or pbr.
  Paths start at the file they are in (over MCP: at the output root) and stay below it. The
  exported material.tex contains the included text, so it works alone.
- Variants: eval and check take --seed 7 and any number of --set name=value, MCP eval and export
  take seed and set ({"clay": "#a04c34", "rows": 8}). set replaces a top-level constant (a
  number, a color or math on them) with a number or color, so name what may vary:
  clay = "#783726". Fields, names inside a fn and names from included files cannot be set. The
  exported material.tex is the changed program. It also contains the included text, so there
  those names can be set. MCP eval makes the variant the active source; export leaves it alone.
- image("photo.png") is a color field: the picture once over the whole tile, on longer maps
  as often as its proportions fit. Its .gray and
  .alpha are scalars, so image("relief.png").gray is a height map. Paths are as for include;
  PNG only, up to 4096x4096 pixels, 16 files. If opposite edges do not continue each other,
  image("photo.png", 0.2) blends a strip that wide (0..0.5) at each edge; 0 keeps them, for a
  picture on each unit p or piece s: at(image("logo.png", 0), p.x, p.y). An export keeps copies
  in its folder inputs/; over MCP, use them as image("my-out/inputs/photo.png").
- noise(scale), fbm(scale, octaves): integer scale 1..4096, octaves 1..10.
- directional_noise(xCells,yCells): independent counts 1..4096. Try (5,128)
  for brushed metal.
- scratches(n,width,degrees): n×n tapered lines. n=1..512, half-width
  0.001..0.25 cell, -360..360 clockwise degrees. Try scratches(9,0.04,30).
- warp(field, dx, dy): the field sampled at an offset in tile widths. Constants shift it,
  noise bends it, an id gives every unit its own part. rotate(field, x, y): turns the
  field's horizontal axis to point along (x right, y down) and shrinks it by
  sqrt(x*x+y*y); integers -16..16, so (0,1) is 90 degrees and (1,1) 45 degrees. Both take
  any scalar or color expression, keep it tileable and keep .id and .distance usable.
  They copy the generators they move (counted as nodes) and reject filter results: move
  the filter's input instead.
- Wrapped scalar filters: blur(h,r) softens; erode(h,r) shrinks peaks; slope_blur(h,guide,r)
  smears uphill; curvature(h,r) is 0.5 on flats, higher on ridges;
  occlusion(h,r,depth) estimates visibility with depth 0..1. Constant radius
  0 < r <= 0.25 in tile widths; below one pixel it loses detail.
  distance(mask) is the distance in tile widths to where mask reaches 0.5: 0 inside, 1 or
  more if it never does. glow = 1 - smoothstep(0, 0.03, distance(1 - tiles)) is a halo around the gaps.
  At most 16 filtered fields or 512 MiB with scatters and images (a 4096² field takes 64 MiB).
  eval works on a small map even if a large one would exceed this, but then warns and names the
  largest size that works.
- bricks(evenRows, columns, gap, bevel): relief of staggered bricks.
  grid(columns, rows, gap, bevel): aligned tiles.
  hexagons(n, gap, bevel): about n across, corner up. n is rounded to a count that tiles and
  stays regular: 5, 7, 9, 10, 12, 14, 16 and so on.
  herringbone(n, ratio, gap, bevel): planks 2..16 times as long as wide, 2*ratio*n widths
  across the tile. rotate(herringbone(1, 6, 0.03, 0.07), 1, 1) is the usual zigzag floor; on
  wide maps, 1, -1 fits every size.
  Counts 1..512 (herringbone 1..64); gap >= 0, bevel > 0, gap + 2*bevel <= 1, in row heights,
  shorter tile sides or widths. Without gap and bevel, all but bricks slope from each edge to
  the center.
- voronoi(scale) or voronoi(scale, dx, dy) with scalar UV offsets. Returns
  F2-F1 in cell units (zero on borders); c.distance is distance to nearest site.
  Scale 1..4096.
- Each brick, tile, hexagon, plank or cell has p.id, a random 0..1, and its own coordinates
  p.x (right, or along the plank) and p.y (down), -0.5..0.5 from its center (p.y of hexagons
  -0.58..0.58, as they are taller than wide; voronoi: cell units from the site). Shapes drawn
  with them always tile; there is no raw UV. Example, a flower on every tile:
  p = grid(4,4)  r = sqrt(p.x*p.x + p.y*p.y)  a = atan2(p.y, p.x)
  flower = smoothstep(0, 0.02, 0.3 + 0.1*cos(a*6) - r)
- Bricks, tiles, hexagons and scattered pieces also have p.col and p.row, whole numbers from 0 at
  the top left, for what differs by row: stripe = mod(p.row, 2) tiles with an even number of rows.
  A brick that crosses the edge has the same numbers on both sides. tone = fract(sin(p.row*127.1)*43758.5) is a random value
  for each row; grid(6,0).id is one for each of 6 columns. Turned by rotate on maps that are not
  square, columns that continue each other across an edge share a number.
- at(field, x, y): the field at that point, counted from the tile center in tile widths.
  at(fbm(6,4), p.x*0.5 + p.id*9, p.y*0.5) gives every unit its own grain along its own axes.
- scatter(stamp, n, options): copies of a stamp on n×n random places (1..256). A stamp is any
  scalar field, seen on one whole tile: draw it around the center with grid(1,1).x and .y, 0
  or less where it is empty. Or take a shape, 1 inside and falling to 0 over the bevel:
  disc(radius, bevel), box(width, height, bevel), polygon(sides, radius, bevel) or
  leaf(width, bevel), tip up. Options, where a..b draws a random value for each piece:
  size=1 (cells, 0.05..4), turn=0..360 (degrees clockwise), value=1 (height 0..1 of the largest
  pieces; each is value*size/largest size high), jitter=1 (0: in the middle of its cell),
  chance=1 (share of the pieces; a field makes clusters), layers=1 (1..16; 3 or more cover the
  ground), seed=0 (0..9999, other places than another call), stack=0.5 (share of the height that
  is the order in the pile, for flat pieces lying on each other; at 0 the highest point wins,
  for stones). s is the height, 0 between the pieces. s.mask is the coverage; s.id, s.x and s.y
  belong to the piece on top, in stamp coordinates. s.col and s.row tell which cell it is from.
  For overlapping rows, three more options: rows=n (1..256, cells down the tile; size still counts
  in columns), stagger=0 (0..1, how far every other row is moved to the right, in cells; needs
  even rows) and order=0 (1: each row lies on the one above it, as fish scales and waves do; -1:
  on the one below it, as shingles do; the right piece of a row is on top). With order, pieces
  hide what they cover and keep the height of the stamp, so there is no stack. Fish scales, and
  arcs drawn on each of them:
  s = scatter(disc(0.5,0.02), 6, rows=24, stagger=0.5, order=1, jitter=0, turn=0)
  arcs = smoothstep(0.3, 0.4, abs(fract(sqrt(s.x*s.x + s.y*s.y)*6) - 0.5))
  At most 16 calls; layers*size*size*rows/n <= 64 in each and <= 256 in all, where every warp,
  rotate and at() of a scatter counts again. Stamps and chances made of many slow nodes are
  refused if they take too long.
- pow(x,y), sqrt(x), floor(x), fract(x), mod(x,y), sin(x), cos(x), atan2(y,x), pi. Angles are
  radians. A negative x counts as 0 in pow and sqrt; mod(x,0) and pow(0,-1) are 0.
- checker(evenColumns, evenRows), dots(columns, rows, radius, feather):
  counts 1..4096, 0 < feather <= radius <= 0.5 in cell units.
- wave(x, y, phase): integer frequencies -4096..4096, scalar phase in turns.
- ramp(x, pos0, value0, pos1, value1, ...): linear between two or more stops, flat
  outside. Positions are increasing constants; values are colors or scalars. Use it for
  palettes, and as levels: ramp(x, 0.3, 0, 0.7, 1) stretches contrast.
- mix(a,b,mask), smoothstep(low,high,x) with low < high, threshold(cut,x)
  (1 if x >= cut), min(a,b), max(a,b), abs(x), clamp(x). Mix clamps its scalar mask.
- Preview: lit sphere and lit 2x2 repeat (longer maps: repeated along the shorter side, ends
  joined in the middle), then every map with a caption. Constant channels
  print their value. AO darkens only the soft light, as in engines. Emission glows, and
  transparent areas show a checker behind the lit panels.
- Maps: albedo.png RGB8 sRGB; normal.png RGB8 tangent-space OpenGL +Y
(DirectX -Y with target "unreal"); height.png
grayscale 16-bit, white high; roughness.png, metallic.png and optional ao.png and
opacity.png grayscale 8-bit; optional emission.png RGB8 sRGB; preview.png; material.tex,
the input source, and inputs/ with the images it uses. All but albedo and emission are
non-color data.
- MCP eval/export: give out a new folder name. target "orm" adds orm.png
  (R=AO, G=roughness, B=metallic); "godot" also adds material.tres; "unreal" adds orm.png and
  writes normal.png as DirectX -Y; "unity" adds mask.png (R=metallic, G=AO, B=detail mask,
  always white, A=smoothness), the mask map of HDRP and the metallic and occlusion map of
  URP. The preview always shows OpenGL normals. Emission, alpha and
  cutout are set up in material.tres and textured.glb. To produce
  textured.glb, set mesh to a UV-mapped Sculta GLB filename under the MCP root.
  Set slot to an exact material name or omit it to replace all materials. mesh does not
  work with target "unreal", because glTF needs OpenGL normals.
