# Configuration reference

The default file is `~/.config/pingui/config.toml`. Missing keys take their
defaults. A missing default file also uses defaults. An explicitly selected
file must exist. Unknown keys and out-of-range values are errors.

Use `pingui --init-config` to write the commented [example](config.example.toml)
without overwriting an existing file. Check edits with
`pingui --validate-config`, optionally with `--config PATH`.
Restart pingui to apply changes.

| Key | TOML type | Default | Effect |
| --- | --- | --- | --- |
| `focus_ring.enabled` | Boolean | `true` | Draw the animated ring and halo. |
| `focus_ring.width` | Number | `3.0` | Stroke width outside the tile, in logical pixels. Range 0.25–64. |
| `focus_ring.corner_radius` | Number | `10.0` | Corner radius in logical pixels for the ring and scrim cutout. Range 0–256. Small bounds cap the radius at half the shorter side. |
| `focus_ring.color` | String | `"#7dd3fc"` | Solid ring and halo color. Accepts `#RRGGBB` or `#RRGGBBAA`. |
| `focus_ring.gradient` | Array of two color strings | Omitted | Left-to-right ring and halo colors. Replaces the solid color. |
| `focus_ring.glow_radius` | Number | `9.0` | Distance the halo extends past the stroke in logical pixels. Range 0–64. Zero disables the halo. |
| `focus_ring.glow_opacity` | Number | `0.24` | Halo strength. Range 0–1. |
| `focus_ring.settle_behavior` | String | `"stay_visible"` | Keep the ring visible after settling, or use `"fade_out"` for a short hold and fade after motion ends. |
| `animation.stiffness` | Number | `420.0` | Spring stiffness with unit mass. Higher values respond faster. Range 1–10,000. |
| `animation.damping_ratio` | Number | `0.9` | Below 1 can overshoot, 1 is critically damped, above 1 settles without oscillating. Range 0.05–4. |
| `animation.epsilon` | Number | `0.15` | Positional convergence tolerance in logical pixels. Velocity tolerance is scaled by the natural frequency. Range 0.001–2. |
| `animation.max_duration_ms` | Integer | `700` | Cap on spring motion after each retarget, in milliseconds. Range 1–5,000. |
| `scrim.enabled` | Boolean | `false` | Tint the output outside the animated rounded cutout. |
| `scrim.dim_opacity` | Number | `0.15` | Maximum alpha of the black tint. Range 0–1. |
| `scrim.fade_ms` | Integer | `150` | Duration of scrim opacity transitions, in milliseconds. Range 1–5,000. |

## Tiled geometry fallback

These options apply when Niri reports a scrolling-layout index and omits the
tile's position. Match the gaps and effective reserved space on your monitor.
The layer-shell configure supplies the output's logical size. Niri's camera
position is unavailable in this case, so the fallback estimates it from focus
changes. Manual scrolling and tabbed columns can cause misalignment.

| Key | TOML type | Default | Effect |
| --- | --- | --- | --- |
| `layout.gaps` | Number | `16.0` | Gap between columns and stacked tiles, and minimum edge inset in logical pixels. |
| `layout.center_focused_column` | String | `"never"` | `"always"` centers the focused column. `"never"` and `"on-overflow"` move the camera only as far as needed to reveal the column. |
| `layout.struts.top` | Number | `0.0` | Reserve space at the top, for example for Waybar. |
| `layout.struts.bottom` | Number | `0.0` | Reserve space at the bottom. |
| `layout.struts.left` | Number | `0.0` | Reserve space on the left. |
| `layout.struts.right` | Number | `0.0` | Reserve space on the right. |

You can use `[layout.outer_gaps]` as an alias for `[layout.struts]`.
All gap and strut values accept 0–4096 logical pixels.
