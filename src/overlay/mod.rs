mod render;

use std::{collections::HashMap, io::ErrorKind, time::Instant};

use anyhow::{Context, Result, ensure};
use calloop::{EventLoop, channel};
use calloop_wayland_source::WaylandSource;
use memmap2::{MmapMut, MmapOptions};
use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, ftruncate, memfd_create};
use wayland_client::{
    Connection, Dispatch, QueueHandle,
    backend::WaylandError,
    delegate_noop,
    protocol::{
        wl_buffer, wl_callback, wl_compositor, wl_output, wl_region, wl_registry, wl_shm,
        wl_shm_pool, wl_surface,
    },
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{self, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, Anchor, ZwlrLayerSurfaceV1},
};

use crate::{
    animation::{Fade, Rect, Spring},
    config::{Config, SettleBehavior},
    ipc,
    state::{Focus, State},
};
use render::{Frame, draw};

pub fn run(config: Config) -> Result<()> {
    if !config.focus_ring.enabled && !config.scrim.enabled {
        tracing::info!("both visual effects are disabled");
    }
    let connection = Connection::connect_to_env().context("connecting to Wayland")?;
    let mut queue = connection.new_event_queue();
    let qh = queue.handle();
    let _registry = connection.display().get_registry(&qh, ());
    let mut app = App {
        config,
        state: State::default(),
        globals: Globals::default(),
        outputs: HashMap::new(),
        targets_dirty: true,
    };
    queue.roundtrip(&mut app)?;
    app.globals.required()?;
    let mut event_loop = EventLoop::try_new()?;
    event_loop
        .handle()
        .insert_source(ipc::start()?, |event, _, app: &mut App| {
            if let channel::Event::Msg(message) = event {
                app.state.apply(message);
                app.targets_dirty = true;
            }
        })
        .map_err(|error| error.error)?;
    WaylandSource::new(connection.clone(), queue).insert(event_loop.handle())?;
    loop {
        event_loop.dispatch(None, &mut app)?;
        app.update(&qh)?;
        match connection.flush() {
            Ok(()) => {}
            Err(WaylandError::Io(error)) if error.kind() == ErrorKind::WouldBlock => {}
            Err(error) => return Err(error).context("flushing Wayland requests"),
        }
    }
}

#[derive(Default)]
struct Globals {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    shell: Option<ZwlrLayerShellV1>,
}

impl Globals {
    fn required(
        &self,
    ) -> Result<(
        &wl_compositor::WlCompositor,
        &wl_shm::WlShm,
        &ZwlrLayerShellV1,
    )> {
        Ok((
            self.compositor
                .as_ref()
                .context("wl_compositor v4 is unavailable")?,
            self.shm.as_ref().context("wl_shm is unavailable")?,
            self.shell
                .as_ref()
                .context("zwlr_layer_shell_v1 is unavailable")?,
        ))
    }
}

struct App {
    config: Config,
    state: State,
    globals: Globals,
    outputs: HashMap<u32, Output>,
    targets_dirty: bool,
}

struct Output {
    proxy: wl_output::WlOutput,
    name: String,
    layer: Option<Layer>,
    closed: bool,
    focus: Option<Focus>,
}

impl App {
    fn update(&mut self, qh: &QueueHandle<Self>) -> Result<()> {
        let (compositor, shm, shell) = self.globals.required()?;
        let config = &self.config;
        if !config.focus_ring.enabled && !config.scrim.enabled {
            return Ok(());
        }
        for (&id, output) in &mut self.outputs {
            if output.layer.is_none() && !output.closed && !output.name.is_empty() {
                output.layer = Some(Layer::new(compositor, shell, &output.proxy, qh, id));
            }
            let Some(layer) = &mut output.layer else {
                continue;
            };
            if self.targets_dirty {
                let focus = layer
                    .size
                    .and_then(|size| self.state.focus(&output.name, size, &config.layout));
                if output.focus != focus {
                    if let Some(Focus {
                        id,
                        bounds:
                            Rect {
                                x,
                                y,
                                width,
                                height,
                            },
                    }) = focus
                    {
                        tracing::info!(output = %output.name, window = id, x, y, width, height, "focus target updated");
                    } else {
                        tracing::info!(output = %output.name, "focus target cleared");
                    }
                    output.focus = focus;
                }
            }
            layer.update(shm, qh, id, output.focus, config)?;
        }
        self.targets_dirty = false;
        Ok(())
    }
}

struct Layer {
    role: ZwlrLayerSurfaceV1,
    surface: wl_surface::WlSurface,
    size: Option<(i32, i32)>,
    buffers: Vec<Buffer>,
    pending: Option<wl_callback::WlCallback>,
    last_frame: Option<Frame>,
    last_size: Option<(i32, i32)>,
    motion: Option<Motion>,
}

impl Layer {
    fn new(
        compositor: &wl_compositor::WlCompositor,
        shell: &ZwlrLayerShellV1,
        output: &wl_output::WlOutput,
        qh: &QueueHandle<App>,
        id: u32,
    ) -> Self {
        let surface = compositor.create_surface(qh, ());
        let region = compositor.create_region(qh, ());
        surface.set_input_region(Some(&region));
        region.destroy();
        let role = shell.get_layer_surface(
            &surface,
            Some(output),
            zwlr_layer_shell_v1::Layer::Overlay,
            "pingui".into(),
            qh,
            id,
        );
        role.set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
        role.set_size(0, 0);
        role.set_exclusive_zone(-1);
        role.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::None);
        surface.commit();
        Self {
            role,
            surface,
            size: None,
            buffers: Vec::new(),
            pending: None,
            last_frame: None,
            last_size: None,
            motion: None,
        }
    }

    fn update(
        &mut self,
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<App>,
        id: u32,
        focus: Option<Focus>,
        config: &Config,
    ) -> Result<()> {
        let Some(size) = self.size else {
            return Ok(());
        };
        if self.pending.is_some() {
            return Ok(());
        }
        self.buffers
            .retain(|buffer| buffer.busy || buffer.size == size);

        // Map the first configure with transparent pixels and no frame callback.
        if self.last_size.is_none() {
            self.present(shm, qh, id, Frame::TRANSPARENT, config, false)?;
        }
        if let Some(focus) = focus.filter(|_| self.motion.is_none()) {
            self.motion = Some(Motion::new(focus, config));
        }
        let (frame, active) = if let Some(motion) = &mut self.motion {
            motion.retarget(focus, config);
            motion.advance(config);
            let frame = motion.frame(config);
            if focus.is_none() && !motion.active() {
                self.motion = None;
                (Frame::TRANSPARENT, false)
            } else {
                (frame, motion.active())
            }
        } else {
            (Frame::TRANSPARENT, false)
        };

        if !active && self.last_size == Some(size) && self.last_frame == Some(frame) {
            if self.buffers.len() > 1 {
                if let Some(index) = self.buffers.iter().position(|buffer| !buffer.busy) {
                    self.buffers.swap_remove(index);
                }
            }
            return Ok(());
        }
        self.present(shm, qh, id, frame, config, active)
    }

    fn present(
        &mut self,
        shm: &wl_shm::WlShm,
        qh: &QueueHandle<App>,
        id: u32,
        frame: Frame,
        config: &Config,
        active: bool,
    ) -> Result<()> {
        let Some(size) = self.size else { return Ok(()) };
        let changed_size = self.last_size != Some(size);
        let free = self
            .buffers
            .iter()
            .position(|buffer| !buffer.busy && buffer.size == size);
        if free.is_none() && self.buffers.len() >= 2 {
            return Ok(());
        }
        let index = if let Some(index) = free {
            index
        } else {
            self.buffers.push(Buffer::new(shm, qh, id, size)?);
            self.buffers.len() - 1
        };
        let buffer = &mut self.buffers[index];
        // mmap is page-aligned, and ARGB8888 occupies four bytes per pixel.
        let (head, pixels, tail) = unsafe { buffer.map.align_to_mut::<u32>() };
        ensure!(head.is_empty() && tail.is_empty(), "unaligned SHM buffer");
        for damage in frame.damage(buffer.frame, size, &config.focus_ring) {
            draw(pixels, size, damage, frame, &config.focus_ring);
        }
        buffer.frame = Some(frame);
        buffer.busy = true;
        self.surface.attach(Some(&buffer.proxy), 0, 0);
        if changed_size {
            self.surface.damage_buffer(0, 0, size.0, size.1);
        } else {
            for damage in frame.damage(self.last_frame, size, &config.focus_ring) {
                self.surface.damage_buffer(
                    damage.left,
                    damage.top,
                    damage.right - damage.left,
                    damage.bottom - damage.top,
                );
            }
        }
        if active {
            self.pending = Some(self.surface.frame(qh, id));
        }
        self.surface.commit();
        self.last_size = Some(size);
        self.last_frame = Some(frame);
        tracing::trace!(output_id = id, active, "committed Wayland frame");
        Ok(())
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        self.role.destroy();
        self.surface.destroy();
    }
}

struct Buffer {
    proxy: wl_buffer::WlBuffer,
    map: MmapMut,
    size: (i32, i32),
    busy: bool,
    frame: Option<Frame>,
}

impl Buffer {
    fn new(shm: &wl_shm::WlShm, qh: &QueueHandle<App>, id: u32, size: (i32, i32)) -> Result<Self> {
        let (width, height) = size;
        let stride = width.checked_mul(4).context("SHM stride overflow")?;
        let bytes = stride.checked_mul(height).context("SHM size overflow")?;
        ensure!(
            bytes > 0 && bytes <= 128 * 1024 * 1024,
            "unsupported output size {width}x{height}"
        );
        let fd = memfd_create("pingui", MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING)?;
        ftruncate(&fd, bytes as u64)?;
        fcntl_add_seals(&fd, SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL)?;
        // The sealed file cannot shrink. The map is written only before attach or after release.
        let map = unsafe { MmapOptions::new().len(bytes as usize).map_mut(&fd)? };
        let pool = shm.create_pool(fd.as_fd(), bytes, qh, ());
        let proxy = pool.create_buffer(0, width, height, stride, wl_shm::Format::Argb8888, qh, id);
        pool.destroy();
        Ok(Self {
            proxy,
            map,
            size,
            busy: false,
            frame: None,
        })
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        self.proxy.destroy();
    }
}

use std::os::fd::AsFd;

struct Motion {
    focus: Option<Focus>,
    geometry: Spring<5>,
    ring: Fade,
    scrim: Fade,
    tick: Option<Instant>,
    fade_after_settle: bool,
    hold: f64,
}

impl Motion {
    fn geometry(focus: Focus, config: &Config) -> [f64; 5] {
        let Rect {
            x,
            y,
            width,
            height,
        } = focus.bounds;
        [
            x,
            y,
            width,
            height,
            config.focus_ring.corner_radius.min(width.min(height) / 2.),
        ]
    }

    fn new(focus: Focus, config: &Config) -> Self {
        Self {
            focus: None,
            geometry: Spring::new(Self::geometry(focus, config)),
            ring: Fade::new(),
            scrim: Fade::new(),
            tick: None,
            fade_after_settle: false,
            hold: 0.,
        }
    }

    fn retarget(&mut self, focus: Option<Focus>, config: &Config) {
        if self.focus == focus {
            return;
        }
        if !self.active() {
            self.tick = None;
        }
        self.focus = focus;
        if let Some(focus) = focus {
            self.geometry.retarget(Self::geometry(focus, config));
        }
        self.ring.retarget(f64::from(u8::from(
            focus.is_some() && config.focus_ring.enabled,
        )));
        self.scrim
            .retarget(if focus.is_some() && config.scrim.enabled {
                config.scrim.dim_opacity
            } else {
                0.
            });
        self.fade_after_settle = focus.is_some()
            && config.focus_ring.enabled
            && matches!(config.focus_ring.settle_behavior, SettleBehavior::FadeOut);
        self.hold = if self.fade_after_settle { 0.06 } else { 0. };
    }

    fn active(&self) -> bool {
        (self.focus.is_some() && self.geometry.moving)
            || self.ring.moving()
            || self.scrim.moving()
            || self.fade_after_settle
    }

    fn advance(&mut self, config: &Config) {
        let now = Instant::now();
        let dt = self
            .tick
            .replace(now)
            .map_or(1. / 240., |then| (now - then).as_secs_f64());
        self.geometry.advance(dt, config.animation.physics());
        self.ring.advance(dt, 0.12);
        self.scrim.advance(dt, config.scrim.fade_ms as f64 / 1000.);
        if self.fade_after_settle && !self.geometry.moving && !self.ring.moving() {
            self.hold -= dt;
            if self.hold <= 0. {
                self.fade_after_settle = false;
                self.ring.retarget(0.);
            }
        }
    }

    fn frame(&self, config: &Config) -> Frame {
        let [x, y, width, height, radius] = self.geometry.value;
        let width = width.max(1.);
        let height = height.max(1.);
        Frame {
            bounds: Rect {
                x,
                y,
                width,
                height,
            },
            radius: radius.clamp(0., width.min(height) / 2.),
            ring_alpha: if config.focus_ring.enabled {
                self.ring.value
            } else {
                0.
            },
            scrim: (self.scrim.value * 255.).round() as u8,
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for App {
    fn event(
        app: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } => match interface.as_str() {
                "wl_compositor" if version >= 4 && app.globals.compositor.is_none() => {
                    app.globals.compositor = Some(registry.bind(name, 4, qh, ()));
                }
                "wl_shm" if app.globals.shm.is_none() => {
                    app.globals.shm = Some(registry.bind(name, 1, qh, ()));
                }
                "zwlr_layer_shell_v1" if app.globals.shell.is_none() => {
                    app.globals.shell = Some(registry.bind(name, 1, qh, ()));
                }
                "wl_output" if version >= 4 => {
                    let proxy = registry.bind(name, 4, qh, name);
                    app.outputs.insert(
                        name,
                        Output {
                            proxy,
                            name: String::new(),
                            layer: None,
                            closed: false,
                            focus: None,
                        },
                    );
                }
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(mut output) = app.outputs.remove(&name) {
                    output.layer = None;
                    output.proxy.release();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, u32> for App {
    fn event(
        app: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let (wl_output::Event::Name { name }, Some(output)) = (event, app.outputs.get_mut(id)) {
            output.name = name;
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, u32> for App {
    fn event(
        app: &mut Self,
        role: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(output) = app.outputs.get_mut(id) else {
            return;
        };
        let Some(layer) = output.layer.as_mut().filter(|layer| &layer.role == role) else {
            return;
        };
        match event {
            zwlr_layer_surface_v1::Event::Configure {
                serial,
                width,
                height,
            } => {
                role.ack_configure(serial);
                if let (Ok(w @ 1..), Ok(h @ 1..)) = (i32::try_from(width), i32::try_from(height)) {
                    let size = Some((w, h));
                    if layer.size != size {
                        layer.size = size;
                        app.targets_dirty = true;
                        tracing::info!(output = %output.name, width, height, "Wayland overlay configured");
                    } else {
                        layer.surface.commit();
                    }
                }
            }
            zwlr_layer_surface_v1::Event::Closed => {
                tracing::debug!(output = %output.name, "layer surface closed");
                output.layer = None;
                output.closed = true;
                output.focus = None;
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_callback::WlCallback, u32> for App {
    fn event(
        app: &mut Self,
        callback: &wl_callback::WlCallback,
        _: wl_callback::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Some(layer) = app.outputs.get_mut(id).and_then(|out| out.layer.as_mut()) {
            if layer.pending.as_ref() == Some(callback) {
                layer.pending = None;
            }
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, u32> for App {
    fn event(
        app: &mut Self,
        proxy: &wl_buffer::WlBuffer,
        _: wl_buffer::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let Some(layer) = app.outputs.get_mut(id).and_then(|out| out.layer.as_mut()) {
            if let Some(buffer) = layer
                .buffers
                .iter_mut()
                .find(|buffer| &buffer.proxy == proxy)
            {
                buffer.busy = false;
            }
        }
    }
}

delegate_noop!(App: ignore wl_compositor::WlCompositor);
delegate_noop!(App: ignore wl_surface::WlSurface);
delegate_noop!(App: ignore wl_region::WlRegion);
delegate_noop!(App: ignore wl_shm::WlShm);
delegate_noop!(App: ignore wl_shm_pool::WlShmPool);
delegate_noop!(App: ignore ZwlrLayerShellV1);
