# Textura function gallery

Every building block, rendered by Textura as `pbr(albedo=…)` at 192 px with `seed = 7`.
All fields tile seamlessly. Signatures, ranges and limits are in the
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
  </tr>
</table>

## Masks

<table>
  <tr>
    <td width="33%" valign="top"><img src="functions/smoothstep.png" width="192" alt="smoothstep(0.45, 0.55, fbm(6, 5))"><br><code>smoothstep(0.45, 0.55, fbm(6, 5))</code><br>Soft 0→1 ramp between <code>low</code> and <code>high</code>.</td>
    <td width="33%" valign="top"><img src="functions/threshold.png" width="192" alt="threshold(0.5, fbm(6, 5))"><br><code>threshold(0.5, fbm(6, 5))</code><br>Hard cut: 1 where <code>x &gt;= cut</code>.</td>
  </tr>
</table>

Regenerate these images with `cargo test --release -- --ignored docs_images`.
