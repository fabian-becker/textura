# Textura function gallery

Every building block, rendered by Textura as `pbr(albedo=…)` at 192 px with `seed = 7`.
All fields tile seamlessly, also on maps that are not square. Signatures, ranges and limits are in the
[language reference](language.md); combine fields with `mix`, `min`, `max`, `abs`,
`clamp` and `+ - * /`.

## Noise

<table>
  <tr>
    <td width="33%" valign="top"><img src="functions/noise.png" width="192" alt="noise(8)"><br><code>noise(8)</code><br>Smooth value noise. Integer scale 1..4096.</td>
    <td width="33%" valign="top"><img src="functions/fbm.png" width="192" alt="fbm(6, 5)"><br><code>fbm(6, 5)</code><br>Fractal noise: <code>fbm(scale, octaves)</code>, octaves 1..10.</td>
    <td width="33%" valign="top"><img src="functions/directional_noise.png" width="192" alt="directional_noise(5, 128)"><br><code>directional_noise(5, 128)</code><br>Independent cell counts per axis. Brushed metal, wood grain.</td>
  </tr>
</table>

## Patterns

<table>
  <tr>
    <td width="33%" valign="top"><img src="functions/bricks.png" width="192" alt="bricks(8, 4, 0.065, 0.085)"><br><code>bricks(8, 4, 0.065, 0.085)</code><br><code>bricks(evenRows, columns, gap, bevel)</code>: relief, 0 in the mortar.</td>
    <td width="33%" valign="top"><img src="functions/bricks_id.png" width="192" alt="bricks(8, 4, 0.065, 0.085).id"><br><code>bricks(8, 4, 0.065, 0.085).id</code><br>A seeded value per brick, for color and height variation.</td>
    <td width="33%" valign="top"><img src="functions/voronoi.png" width="192" alt="voronoi(8)"><br><code>voronoi(8)</code><br>F2−F1 in cell units: zero on cell borders. Optional <code>dx, dy</code> UV offsets.</td>
  </tr>
  <tr>
    <td width="33%" valign="top"><img src="functions/voronoi_id.png" width="192" alt="voronoi(8).id"><br><code>voronoi(8).id</code><br>A seeded value per cell.</td>
    <td width="33%" valign="top"><img src="functions/voronoi_distance.png" width="192" alt="voronoi(8).distance"><br><code>voronoi(8).distance</code><br>Distance to the nearest site.</td>
    <td width="33%" valign="top"><img src="functions/checker.png" width="192" alt="checker(8, 8)"><br><code>checker(8, 8)</code><br><code>checker(evenColumns, evenRows)</code>.</td>
  </tr>
  <tr>
    <td width="33%" valign="top"><img src="functions/dots.png" width="192" alt="dots(6, 6, 0.3, 0.12)"><br><code>dots(6, 6, 0.3, 0.12)</code><br><code>dots(columns, rows, radius, feather)</code> in cell units.</td>
    <td width="33%" valign="top"><img src="functions/wave.png" width="192" alt="wave(3, 2, 0)"><br><code>wave(3, 2, 0)</code><br><code>wave(x, y, phase)</code>: integer frequencies, phase in turns.</td>
    <td width="33%" valign="top"><img src="functions/scratches.png" width="192" alt="scratches(9, 0.04, 30)"><br><code>scratches(9, 0.04, 30)</code><br><code>scratches(n, width, degrees)</code>: n×n tapered lines.</td>
  </tr>
  <tr>
    <td width="33%" valign="top"><img src="functions/hexagons.png" width="192" alt="hexagons(7, 0.06, 0.1)"><br><code>hexagons(7, 0.06, 0.1)</code><br><code>hexagons(n, gap, bevel)</code>: about n across, rounded so that they stay regular.</td>
    <td width="33%" valign="top"><img src="functions/herringbone.png" width="192" alt="herringbone(1, 4, 0.06, 0.1)"><br><code>herringbone(1, 4, 0.06, 0.1)</code><br><code>herringbone(n, ratio, gap, bevel)</code>: planks <code>ratio</code> times as long as wide.</td>
    <td width="33%" valign="top"><img src="functions/zigzag.png" width="192" alt="herringbone turned by 45 degrees"><br><code>rotate(herringbone(1, 6, 0, 0.1), 1, 1).id</code><br>Turned by 45 degrees: the usual parquet. Both have <code>.id</code>, <code>.x</code> and <code>.y</code>.</td>
  </tr>
</table>

## Coordinates and math

Every brick, tile and cell has its own coordinates, so shapes drawn with them tile by
construction.

<table>
  <tr>
    <td width="33%" valign="top"><img src="functions/grid.png" width="192" alt="grid(4, 4, 0.06, 0.12)"><br><code>grid(4, 4, 0.06, 0.12)</code><br><code>grid(columns, rows, gap, bevel)</code>: aligned tiles. Gap and bevel are optional.</td>
    <td width="33%" valign="top"><img src="functions/grid_x.png" width="192" alt="grid(4, 4).x + 0.5"><br><code>grid(4, 4).x + 0.5</code><br><code>.x</code> and <code>.y</code> run from −0.5 to 0.5 in each unit; the other patterns have them too. A count of 0 is one tile across the whole map.</td>
    <td width="33%" valign="top"><img src="functions/flower.png" width="192" alt="a flower on every tile"><br><code>smoothstep(0, 0.03, 0.3 + 0.1 * cos(atan2(p.y, p.x) * 6) - sqrt(p.x * p.x + p.y * p.y))</code><br>With <code>p = grid(3, 3)</code>. Also <code>pow</code>, <code>mod</code>, <code>floor</code>, <code>fract</code>, <code>sin</code> and <code>pi</code>.</td>
  </tr>
  <tr>
    <td width="33%" valign="top"><img src="functions/at.png" width="192" alt="separate grain along every brick"><br><code>at(directional_noise(3, 40), b.x + b.id * 9, b.y * 0.4)</code><br><code>at(field, x, y)</code>: samples a field at a point, here in the coordinates of <code>b = bricks(6, 2, 0.05, 0.08)</code>.</td>
    <td width="33%" valign="top"><img src="functions/bricks_row.png" width="192" alt="every third course of bricks is dark"><br><code>b * mix("#a5503a", "#40302c", threshold(mod(b.row, 3), 0))</code><br>With <code>b = bricks(6, 3, 0.05, 0.08)</code>. <code>.col</code> and <code>.row</code> count bricks, tiles, hexagons and scattered pieces from the top left.</td>
  </tr>
</table>

## Scattered shapes

`scatter` strews copies of a stamp over the tile. A stamp is one of these shapes or any
field that you draw around the middle of the tile.

<table>
  <tr>
    <td width="33%" valign="top"><img src="functions/disc.png" width="192" alt="disc(0.42, 0.2)"><br><code>disc(0.42, 0.2)</code><br><code>disc(radius, bevel)</code>: 1 inside, falling to 0 over the bevel.</td>
    <td width="33%" valign="top"><img src="functions/box.png" width="192" alt="box(0.8, 0.4, 0.1)"><br><code>box(0.8, 0.4, 0.1)</code><br><code>box(width, height, bevel)</code>: twigs, planks, bricks.</td>
    <td width="33%" valign="top"><img src="functions/polygon.png" width="192" alt="polygon(5, 0.45, 0.15)"><br><code>polygon(5, 0.45, 0.15)</code><br><code>polygon(sides, radius, bevel)</code>: 3..32 sides, chips and shards.</td>
  </tr>
  <tr>
    <td width="33%" valign="top"><img src="functions/leaf.png" width="192" alt="leaf(0.5, 0.12)"><br><code>leaf(0.5, 0.12)</code><br><code>leaf(width, bevel)</code>: tip up, with a stem.</td>
    <td width="33%" valign="top"><img src="functions/scatter.png" width="192" alt="leaves lying on each other"><br><code>scatter(leaf(0.5, 0.12), 5, size=1..1.6, layers=3)</code><br><code>scatter(stamp, n, ...)</code>: n×n random places per layer. Pieces lie on each other.</td>
    <td width="33%" valign="top"><img src="functions/scatter_id.png" width="192" alt="a random value per leaf"><br><code>scatter(leaf(0.5, 0.12), 5, size=1..1.6, layers=3).id</code><br>A value per piece. <code>.x</code> and <code>.y</code> are the coordinates in its stamp, <code>.mask</code> the coverage.</td>
  </tr>
  <tr>
    <td width="33%" valign="top"><img src="functions/scatter_lumps.png" width="192" alt="overlapping stones"><br><code>scatter(disc(0.5, 0.5), 7, size=0.4..1.8, layers=3, stack=0)</code><br>With <code>stack=0</code> the highest point wins: stones and gravel.</td>
    <td width="33%" valign="top"><img src="functions/scatter_chance.png" width="192" alt="clusters of shards"><br><code>scatter(polygon(3, 0.5, 0.2), 20, size=0.4..1.2, value=0.5..1, chance=smoothstep(0.45, 0.6, noise(4)))</code><br>A field as <code>chance</code> gathers the pieces in clusters.</td>
    <td width="33%" valign="top"><img src="functions/scatter_rows.png" width="192" alt="overlapping fish scales"><br><code>s * (0.6 + 0.4 * s.id)</code><br>With <code>s = scatter(disc(0.5, 0.2), 4, rows=16, stagger=0.5, order=1, jitter=0, turn=0)</code>: each row lies on the one above it, for fish scales. With <code>order=-1</code> it lies under it, for shingles.</td>
  </tr>
</table>

## Moving fields

<table>
  <tr>
    <td width="33%" valign="top"><img src="functions/warp.png" width="192" alt="bricks bent by noise"><br><code>warp(bricks(8, 4, 0.065, 0.085), (noise(9) - 0.5) * 0.03, (noise(8) - 0.5) * 0.03)</code><br><code>warp(field, dx, dy)</code>: samples any field at an offset in tile widths.</td>
    <td width="33%" valign="top"><img src="functions/brick_offset.png" width="192" alt="separate noise on every brick"><br><code>warp(fbm(12, 5), bricks(8, 4, 0.065, 0.085).id * 9, 0)</code><br>An <code>.id</code> as offset gives every brick or cell its own grain.</td>
    <td width="33%" valign="top"><img src="functions/rotate.png" width="192" alt="bricks turned by 45 degrees"><br><code>rotate(bricks(4, 2, 0.065, 0.085), 1, 1)</code><br><code>rotate(field, x, y)</code>: points the horizontal axis along whole-number (x, y), so it still tiles.</td>
  </tr>
</table>

## Images

<table>
  <tr>
    <td width="33%" valign="top"><img src="functions/image.png" width="192" alt="a picture of a fish"><br><code>image("images/fish.png")</code><br>A PNG over the whole tile. <code>image("photo.png", 0.2)</code> blends edges that do not match.</td>
    <td width="33%" valign="top"><img src="functions/image_tiles.png" width="192" alt="the picture in small squares"><br><code>at(fish, u.x - g.x / 28, u.y - g.y / 28)</code><br>With <code>u = grid(1, 1)</code> and <code>g = grid(28, 28)</code>: each tile takes the mean color under it.</td>
    <td width="33%" valign="top"><img src="functions/image_scatter.png" width="192" alt="scattered pictures"><br><code>at(fish, s.x, s.y)</code><br>With <code>s = scatter(box(1, 1, 0.01), 3, layers=2)</code>: a picture on every piece. Its <code>.gray</code> and <code>.alpha</code> are fields too.</td>
  </tr>
</table>

## Filters

<table>
  <tr>
    <td width="33%" valign="top"><img src="functions/erode.png" width="192" alt="erode(fbm(6, 5), 0.03)"><br><code>erode(fbm(6, 5), 0.03)</code><br>Shrinks peaks. Radius in tile widths, 0 &lt; r ≤ 0.25.</td>
    <td width="33%" valign="top"><img src="functions/slope_blur.png" width="192" alt="slope_blur(fbm(6, 5), fbm(3, 2), 0.04)"><br><code>slope_blur(fbm(6, 5), fbm(3, 2), 0.04)</code><br>Smears the field uphill along a guide.</td>
    <td width="33%" valign="top"><img src="functions/curvature.png" width="192" alt="curvature(voronoi(6), 0.02)"><br><code>curvature(voronoi(6), 0.02)</code><br>0.5 on flats, brighter on ridges, darker in creases.</td>
  </tr>
  <tr>
    <td width="33%" valign="top"><img src="functions/occlusion.png" width="192" alt="occlusion(voronoi(6), 0.04, 0.6)"><br><code>occlusion(voronoi(6), 0.04, 0.6)</code><br>Estimated ambient visibility; white is open. Use as <code>pbr(..., ao=...)</code>.</td>
    <td width="33%" valign="top"><img src="functions/blur.png" width="192" alt="blur(voronoi(6), 0.05)"><br><code>blur(voronoi(6), 0.05)</code><br>Soft average, close to a Gaussian that ends at the radius.</td>
    <td width="33%" valign="top"><img src="functions/distance.png" width="192" alt="distance to scattered triangles"><br><code>distance(scatter(polygon(3, 0.5, 0.01), 3, chance=0.6).mask) * 5</code><br>Distance in tile widths to where a mask reaches 0.5: outlines, halos and worn edges.</td>
  </tr>
</table>

## Ramps and masks

<table>
  <tr>
    <td width="33%" valign="top"><img src="functions/smoothstep.png" width="192" alt="smoothstep(0.45, 0.55, fbm(6, 5))"><br><code>smoothstep(0.45, 0.55, fbm(6, 5))</code><br>Soft 0→1 ramp between <code>low</code> and <code>high</code>.</td>
    <td width="33%" valign="top"><img src="functions/threshold.png" width="192" alt="threshold(0.5, fbm(6, 5))"><br><code>threshold(0.5, fbm(6, 5))</code><br>Hard cut: 1 where <code>x &gt;= cut</code>.</td>
    <td width="33%" valign="top"><img src="functions/ramp.png" width="192" alt="fbm colored by a three-stop ramp"><br><code>ramp(fbm(6, 5), 0.3, "#402a28", 0.5, "#9c4a33", 0.7, "#c98d62")</code><br><code>ramp(x, pos, value, ...)</code>: color palette, or levels with scalar values.</td>
  </tr>
</table>

Regenerate these images with `cargo test --release -- --ignored docs_images`.
