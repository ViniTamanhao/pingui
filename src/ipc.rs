use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use calloop::channel::{self, Channel, SyncSender};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct Window {
    pub id: u64,
    pub workspace_id: Option<u64>,
    pub is_focused: bool,
    pub is_fullscreen: Option<bool>,
    pub layout: Layout,
}

#[derive(Debug, Deserialize)]
pub struct Layout {
    pub tile_size: (f64, f64),
    pub tile_pos_in_workspace_view: Option<(f64, f64)>,
}

#[derive(Debug, Deserialize)]
pub struct Workspace {
    pub id: u64,
    pub output: Option<String>,
    pub is_active: bool,
}

#[derive(Debug, Deserialize)]
pub enum Event {
    WindowsChanged {
        windows: Vec<Window>,
    },
    WindowOpenedOrChanged {
        window: Window,
    },
    WindowClosed {
        id: u64,
    },
    WindowFocusChanged {
        id: Option<u64>,
    },
    WindowLayoutsChanged {
        changes: Vec<(u64, Layout)>,
    },
    WorkspacesChanged {
        workspaces: Vec<Workspace>,
    },
    WorkspaceActivated {
        id: u64,
    },
    OverviewOpenedOrClosed {
        is_open: bool,
    },
    #[serde(other)]
    Other,
}

pub enum Message {
    Reset,
    Event(Event),
}

pub fn start() -> Result<Channel<Message>> {
    let original = PathBuf::from(env::var_os("NIRI_SOCKET").context("NIRI_SOCKET is unset")?);
    let (tx, rx) = channel::sync_channel(128);
    thread::Builder::new()
        .name("niri-ipc".into())
        .spawn(move || {
            let mut delay = Duration::from_millis(250);
            loop {
                let result = stream(&socket_path(&original), &tx, &mut delay);
                if tx.send(Message::Reset).is_err() {
                    break;
                }
                if let Err(error) = result {
                    tracing::warn!(%error, ?delay, "Niri IPC disconnected");
                }
                thread::sleep(delay);
                delay = (delay * 2).min(Duration::from_secs(5));
            }
        })?;
    Ok(rx)
}

fn socket_path(original: &Path) -> PathBuf {
    if original.exists() {
        return original.to_owned();
    }
    // Niri names its socket niri.<Wayland display>.<PID>.sock.
    let Some((parent, display)) = original.parent().zip(env::var("WAYLAND_DISPLAY").ok()) else {
        return original.to_owned();
    };
    let prefix = format!("niri.{display}.");
    fs::read_dir(parent)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            entry.file_type().is_ok_and(|kind| {
                use std::os::unix::fs::FileTypeExt;
                kind.is_socket()
            }) && entry.file_name().to_str().is_some_and(|name| {
                name.strip_prefix(&prefix)
                    .and_then(|suffix| suffix.strip_suffix(".sock"))
                    .is_some_and(|pid| pid.parse::<u32>().is_ok())
            })
        })
        .max_by_key(|entry| entry.metadata().and_then(|meta| meta.modified()).ok())
        .map_or_else(|| original.to_owned(), |entry| entry.path())
}

fn stream(path: &Path, tx: &SyncSender<Message>, delay: &mut Duration) -> Result<()> {
    let mut socket = UnixStream::connect(path).with_context(|| path.display().to_string())?;
    socket.write_all(b"\"EventStream\"\n")?;
    // The server reads one newline-terminated request. Keep the read half open.
    let mut reader = BufReader::new(socket);
    let mut line = String::new();
    reader.read_line(&mut line)?;
    if serde_json::from_str::<serde_json::Value>(&line)?
        .get("Ok")
        .is_none()
    {
        bail!("Niri rejected EventStream");
    }
    tracing::debug!(socket = %path.display(), "connected to Niri IPC");
    reader.get_mut().shutdown(Shutdown::Write)?;
    *delay = Duration::from_millis(250);
    while {
        line.clear();
        reader.read_line(&mut line)? != 0
    } {
        match serde_json::from_str(&line) {
            Ok(Event::Other) => {}
            Ok(event) => {
                if tx.send(Message::Event(event)).is_err() {
                    return Ok(());
                }
            }
            Err(error) => tracing::debug!(%error, "skipping unrecognized Niri event"),
        }
    }
    bail!("event stream ended")
}
