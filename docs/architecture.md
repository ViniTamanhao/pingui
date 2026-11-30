# Architecture

## IPC and focus

A reader thread connects to the Unix socket in `NIRI_SOCKET`, sends Niri's
newline-delimited JSON `EventStream` request and blocks on incoming lines. It
forwards focus, window, layout, workspace, and overview events through a
bounded channel. On disconnect it clears cached state and backs off from 250 ms
to 5 seconds between reconnect attempts. The next connection supplies fresh
window and workspace snapshots. If the original socket becomes unreachable, pingui can
find a replacement for the same Wayland display in the same directory.

The main thread applies queued events and resolves the global focused window
against its active workspace and named Wayland output. When Niri supplies the
tile position, pingui uses its output-local logical coordinates directly.
Otherwise, pingui estimates tiled coordinates from the window sizes and
scrolling indices, the Wayland layer's configured logical size, and the
configured gaps and struts. The camera offset is tracked per workspace.
The estimate can differ from Niri after manual scrolling or with layout
features such as tabbed columns. When geometry is unavailable or fullscreen,
focus is empty, or overview opens, the affected overlay fades away.

## Motion and frame pacing

The geometry solver integrates a damped harmonic oscillator analytically for
under-, critical, and over-damping. It carries velocity through retargets and
snaps once the displacement and velocity are within tolerance, or the
configured duration expires. The rounded radius follows the same spring.
Ring and scrim opacity use independent smoothstep fades. In `fade_out` mode
the ring holds briefly after settling, then fades out.

calloop waits indefinitely on the Wayland connection and the IPC channel.
A state change starts an animation and commits its first frame. Subsequent
commits request at most one outstanding compositor frame callback, only while
there is work to advance. If two buffers are busy, buffer release wakes the
renderer. Settled surfaces commit their final state and stop scheduling
frames entirely. Connected idle operation has no timer or polling loop.

## Wayland and rendering

pingui binds a layer-shell overlay to the output identified by `wl_output`
name. The surface fills the output, uses an exclusive zone of -1 to ignore
reserved areas, and requests no keyboard interactivity. An empty input region
lets pointer events reach surfaces underneath it. Outputs have independent
surfaces, so a monitor switch fades out the old surface and fades in the new
one. Output removal destroys its surface.

Each named output gets a layer surface and an initial transparent commit.
The main loop flushes the Wayland connection after processing updates.

The CPU renderer writes premultiplied ARGB8888 pixels to sealed
`memfd`-backed shared buffers. It shades the rounded-rectangle boundary with a
signed distance, anti-aliases the edge, then applies a finite Gaussian falloff
outside the ring. The scrim clears the same animated rounded cutout. The
renderer uses one buffer pixel per logical pixel to bound SHM usage on HiDPI
displays. Wayland scales the result to the physical output.

Each output uses at most two SHM buffers and reuses a buffer only after the
compositor releases it. The renderer tracks previous content per buffer and
previous damage per surface. With the scrim off it writes and damages the old
and new ring bands. A change to global scrim alpha refreshes the entire
output. Settling trims spare released storage. When focus clears, the surface stays
mapped with transparent pixels until the next target or output removal.
