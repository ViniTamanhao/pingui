# Troubleshooting

## The overlay does not appear

Run these from inside the Niri session.

```sh
printf 'NIRI_SOCKET=%s\nWAYLAND_DISPLAY=%s\n' "$NIRI_SOCKET" "$WAYLAND_DISPLAY"
test -S "$NIRI_SOCKET"
niri msg --json focused-window
niri msg --json layers
```

On Niri 26.04, tiled windows can report `layout.tile_pos_in_workspace_view: null`.
pingui estimates their coordinates from the workspace's column and row indices.
If the ring is offset, match `layout.gaps`, `layout.center_focused_column`, and
`layout.struts` to the compositor and any reserved panel space. A newer build
with [Niri PR #4711](https://github.com/niri-wm/niri/pull/4711) can supply the
position directly for visible tiles. A window with neither coordinates nor
scrolling layout indices has no position to draw.
Overview, absent focus, and fullscreen all hide the overlay. When IPC has no
explicit fullscreen field, pingui treats an output-sized tile as fullscreen.
A normal window configured to fill the exact output dimensions can trigger
that check as well.

For service failures, check the journal and the systemd user environment.

```sh
journalctl --user -u pingui.service -b
systemctl --user show-environment | grep -E '^(NIRI_SOCKET|WAYLAND_DISPLAY)='
```

Set `RUST_LOG=info` when running in a terminal to log the IPC connection,
output dimensions, and focus targets. If direct launch works and the service lacks the two
variables above, import them from a Niri terminal and restart the service.

## Multiple monitors and resource usage

pingui follows global focus and uses the workspace's output name. When focus
crosses to another monitor the effects fade between surfaces. Each ring
stays in the logical coordinate space of its own monitor. Only the focused
monitor is dimmed once the animation settles.

```sh
ps -C pingui -o pid,stat,%cpu,rss,etime,args
```

RSS is in KiB. `ps` reports lifetime CPU average, so look at two readings
taken during a quiet interval or watch the process in `top`. Each ARGB8888
buffer is four bytes per logical pixel. A 1920 × 1080 buffer spans roughly
8 MiB. Ring-only drawing touches bands around the tile, while a scrim can
touch the entire buffer. High logical resolutions, scrim fades, and
monitor transitions can exceed 15 MiB RSS.

## Native opacity, glow, and blur

The glow comes from pixels pingui draws itself. Layer shell supplies surface
placement and input behavior. Access to other clients' pixels and any
background blur are controlled by the compositor.

Niri can apply opacity per window. For example, dim inactive terminals at the
compositor level with the following `config.kdl` rule. This opacity affects the
whole matching window and can compound with the scrim.
See [Niri window rules](https://github.com/niri-wm/niri/wiki/configuration%3A-window-rules).

```kdl
window-rule {
    match app-id="^kitty$" is-active=false
    opacity 0.90
}
```

To reduce the strength of the entire pingui overlay at the compositor level,
match its layer-shell namespace. The rule multiplies both ring and scrim
alpha. See [Niri layer rules](https://github.com/niri-wm/niri/wiki/configuration%3A-layer-rules).

```kdl
layer-rule {
    match namespace="^pingui$"
    opacity 0.90
}
```

Validate your Niri configuration with `niri validate` after editing it.
