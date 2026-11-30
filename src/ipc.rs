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
    pub pos_in_scrolling_layout: Option<(usize, usize)>,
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
    WindowsChanged { windows: Vec<Window> },
    WindowOpenedOrChanged { window: Window },
    WindowClosed { id: u64 },
    WindowFocusChanged { id: Option<u64> },
    WindowLayoutsChanged { changes: Vec<(u64, Layout)> },
    WorkspacesChanged { workspaces: Vec<Workspace> },
    WorkspaceActivated { id: u64 },
    OverviewOpenedOrClosed { is_open: bool },
}

fn parse_event(line: &str) -> Result<Option<Event>> {
    let value: serde_json::Value = serde_json::from_str(line)?;
    if value.as_str().is_some() {
        tracing::trace!(event = value.as_str(), "ignoring Niri event");
        return Ok(None);
    }
    let Some(object) = value.as_object().filter(|object| object.len() == 1) else {
        bail!("expected a Niri event with one top-level key");
    };
    let key = object.keys().next().context("missing Niri event key")?;
    match key.as_str() {
        "WorkspacesChanged"
        | "WorkspaceActivated"
        | "WindowsChanged"
        | "WindowOpenedOrChanged"
        | "WindowClosed"
        | "WindowFocusChanged"
        | "WindowLayoutsChanged"
        | "OverviewOpenedOrClosed" => Ok(Some(serde_json::from_value(value)?)),
        _ => {
            tracing::trace!(event = key, "ignoring Niri event");
            Ok(None)
        }
    }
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
                let result = stream(&original, &tx, &mut delay);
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

fn replacement_socket(original: &Path) -> Option<PathBuf> {
    // Niri names its socket niri.<Wayland display>.<PID>.sock.
    let parent = original.parent()?;
    let display = env::var("WAYLAND_DISPLAY").ok()?;
    let prefix = format!("niri.{display}.");
    let is_niri_socket = |name: &str| {
        name.strip_prefix(&prefix)
            .and_then(|suffix| suffix.strip_suffix(".sock"))
            .is_some_and(|pid| pid.parse::<u32>().is_ok())
    };
    if !is_niri_socket(original.file_name()?.to_str()?) {
        return None;
    }
    fs::read_dir(parent)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            use std::os::unix::fs::FileTypeExt;
            entry.path() != original
                && entry.file_type().is_ok_and(|kind| kind.is_socket())
                && entry.file_name().to_str().is_some_and(is_niri_socket)
        })
        .max_by_key(|entry| entry.metadata().and_then(|meta| meta.modified()).ok())
        .map(|entry| entry.path())
}

fn stream(path: &Path, tx: &SyncSender<Message>, delay: &mut Duration) -> Result<()> {
    let (mut socket, path) = match UnixStream::connect(path) {
        Ok(socket) => (socket, path.to_owned()),
        Err(error) => match replacement_socket(path) {
            Some(replacement) => (
                UnixStream::connect(&replacement)
                    .with_context(|| format!("connecting to {}", replacement.display()))?,
                replacement,
            ),
            None => return Err(error).with_context(|| format!("connecting to {}", path.display())),
        },
    };
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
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
    tracing::info!(socket = %path.display(), "connected to Niri IPC");
    reader.get_mut().shutdown(Shutdown::Write)?;
    reader.get_mut().set_read_timeout(None)?;
    *delay = Duration::from_millis(250);
    while {
        line.clear();
        reader.read_line(&mut line)? != 0
    } {
        match parse_event(&line) {
            Ok(None) => {}
            Ok(Some(event)) => {
                if tx.send(Message::Event(event)).is_err() {
                    return Ok(());
                }
            }
            Err(error) => tracing::debug!(%error, "skipping malformed Niri event"),
        }
    }
    bail!("event stream ended")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_unknown_events_and_checks_known_payloads() -> Result<()> {
        for line in [
            r#""ConfigLoaded""#,
            r#"{"ConfigLoaded":{"failed":false}}"#,
            r#"{"KeyboardLayoutsChanged":{"keyboard_layouts":{"names":["English"],"current_idx":0}}}"#,
            r#"{"WindowFocusTimestampChanged":{"id":7,"focus_timestamp":null}}"#,
        ] {
            assert!(parse_event(line)?.is_none());
        }
        assert!(matches!(
            parse_event(r#"{"WindowFocusChanged":{"id":7}}"#)?,
            Some(Event::WindowFocusChanged { id: Some(7) })
        ));
        assert!(parse_event(r#"{"WindowFocusChanged":{"id":"7"}}"#).is_err());
        Ok(())
    }
}
