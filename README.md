# pingui

pingui is a small Rust daemon that draws a spring-animated focus ring on Niri.
It follows focus and layout changes, adds a soft halo, and can dim the focused
monitor around a moving cutout. The Wayland overlay is click-through. Once an
animation settles, pingui stops requesting frames and waits for events.

## Requirements

- Arch Linux with a running Niri Wayland session.
- [mise](https://mise.jdx.dev/) and the Arch C toolchain (`base-devel`).
  mise installs the pinned Rust toolchain.
- Your Niri build must expose `layout.tile_pos_in_workspace_view` for the
  windows you want to highlight. Niri 26.04 supplies positions for floating
  windows. Visible tiled windows require a build containing
  [Niri PR #4711](https://github.com/niri-wm/niri/pull/4711).

## Install and run

From this checkout, run:

```sh
mise trust
mise install
mise run install
~/.cargo/bin/pingui --init-config
~/.cargo/bin/pingui --validate-config
~/.cargo/bin/pingui
```

Run from a terminal inside Niri so the process inherits `NIRI_SOCKET` and
`WAYLAND_DISPLAY`. The default configuration path is
`~/.config/pingui/config.toml`. The daemon uses built-in defaults if this file
is absent. Use `--config /path/to/config.toml` to select another file.

To replace Niri's focus ring, add `off` to the existing `focus-ring` block inside
`layout` in `~/.config/niri/config.kdl`.

```kdl
layout {
    focus-ring {
        off
    }
}
```

On a build that only reports floating coordinates, keep the native focus ring
as a fallback for tiled windows. You can also keep the native ring and use
pingui for the scrim alone with `focus_ring.enabled = false`.

## Autostart with systemd

Install the unit and import the current session variables from a terminal
inside Niri. The unit expects the default Cargo installation path
`~/.cargo/bin/pingui`.

```sh
install -Dm644 contrib/pingui.service ~/.config/systemd/user/pingui.service
systemctl --user import-environment NIRI_SOCKET WAYLAND_DISPLAY
systemctl --user daemon-reload
systemctl --user enable --now pingui.service
```

On subsequent logins, start Niri in session mode so its environment reaches
the systemd user manager and the session starts `graphical-session.target`.
The unit stops with the target.

## Minimal configuration

```toml
[focus_ring]
color = "#7dd3fc"
width = 3.0

[scrim]
enabled = true
dim_opacity = 0.15
```

See the [configuration reference](docs/configuration.md),
[architecture](docs/architecture.md), and [troubleshooting](docs/troubleshooting.md).
