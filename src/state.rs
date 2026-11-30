use std::collections::HashMap;

use crate::{
    animation::Rect,
    ipc::{Event, Message, Window, Workspace},
};

#[derive(Default)]
pub struct State {
    windows: HashMap<u64, Window>,
    workspaces: HashMap<u64, Workspace>,
    focused: Option<u64>,
    overview: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Focus {
    pub id: u64,
    pub bounds: Rect,
}

impl State {
    pub fn apply(&mut self, message: Message) {
        let event = match message {
            Message::Reset => {
                *self = Self::default();
                return;
            }
            Message::Event(event) => event,
        };
        match event {
            Event::WindowsChanged { windows } => {
                self.focused = windows.iter().find(|win| win.is_focused).map(|win| win.id);
                self.windows = windows.into_iter().map(|win| (win.id, win)).collect();
            }
            Event::WindowOpenedOrChanged { window } => {
                if window.is_focused {
                    self.focused = Some(window.id);
                } else if self.focused == Some(window.id) {
                    self.focused = None;
                }
                self.windows.insert(window.id, window);
            }
            Event::WindowClosed { id } => {
                self.windows.remove(&id);
                if self.focused == Some(id) {
                    self.focused = None;
                }
            }
            Event::WindowFocusChanged { id } => self.focused = id,
            Event::WindowLayoutsChanged { changes } => {
                for (id, layout) in changes {
                    if let Some(window) = self.windows.get_mut(&id) {
                        window.layout = layout;
                    }
                }
            }
            Event::WorkspacesChanged { workspaces } => {
                self.workspaces = workspaces.into_iter().map(|ws| (ws.id, ws)).collect();
            }
            Event::WorkspaceActivated { id } => {
                if let Some(output) = self.workspaces.get(&id).and_then(|ws| ws.output.clone()) {
                    for ws in self
                        .workspaces
                        .values_mut()
                        .filter(|ws| ws.output.as_ref() == Some(&output))
                    {
                        ws.is_active = ws.id == id;
                    }
                }
            }
            Event::OverviewOpenedOrClosed { is_open } => self.overview = is_open,
            Event::Other => {}
        }
    }

    fn window_on(&self, output: &str) -> Option<&Window> {
        let window = self.windows.get(&self.focused?)?;
        let workspace = self.workspaces.get(&window.workspace_id?)?;
        (!self.overview && workspace.is_active && workspace.output.as_deref() == Some(output))
            .then_some(window)
    }

    pub fn has_position_on(&self, output: &str) -> bool {
        self.window_on(output).is_some_and(|window| {
            window.is_fullscreen != Some(true) && window.layout.tile_pos_in_workspace_view.is_some()
        })
    }

    pub fn focus(&self, output: &str, surface: (i32, i32)) -> Option<Focus> {
        let window = self.window_on(output)?;
        let (width, height) = window.layout.tile_size;
        // Niri 26.04 exposes fullscreen tile dimensions, but has no explicit flag.
        let fills_output = (width - f64::from(surface.0)).abs() <= 1.
            && (height - f64::from(surface.1)).abs() <= 1.;
        if window.is_fullscreen.unwrap_or(fills_output) {
            return None;
        }
        let (x, y) = window.layout.tile_pos_in_workspace_view?;
        if ![x, y, width, height].iter().all(|v| v.is_finite())
            || width <= 0.
            || height <= 0.
            || x >= f64::from(surface.0)
            || y >= f64::from(surface.1)
            || x + width <= 0.
            || y + height <= 0.
        {
            return None;
        }
        Some(Focus {
            id: window.id,
            bounds: Rect {
                x,
                y,
                width,
                height,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(state: &mut State, json: &str) {
        state.apply(Message::Event(
            serde_json::from_str(json).expect("test event"),
        ));
    }

    #[test]
    fn tracks_focus_geometry_overview_workspace_and_fullscreen() {
        let mut state = State::default();
        apply(
            &mut state,
            r#"{"WorkspacesChanged":{"workspaces":[{"id":1,"output":"DP-1","is_active":true},{"id":2,"output":"DP-1","is_active":false}]}}"#,
        );
        apply(
            &mut state,
            r#"{"WindowsChanged":{"windows":[{"id":7,"workspace_id":1,"is_focused":true,"layout":{"tile_size":[400,300],"tile_pos_in_workspace_view":[10,20]}}]}}"#,
        );
        let screen = (1200, 800);
        assert_eq!(state.focus("DP-1", screen).map(|f| f.bounds.x), Some(10.));
        assert!(state.focus("DP-2", screen).is_none());
        apply(&mut state, r#"{"OverviewOpenedOrClosed":{"is_open":true}}"#);
        assert!(state.focus("DP-1", screen).is_none());
        apply(
            &mut state,
            r#"{"OverviewOpenedOrClosed":{"is_open":false}}"#,
        );
        apply(
            &mut state,
            r#"{"WorkspaceActivated":{"id":2,"focused":true}}"#,
        );
        assert!(state.focus("DP-1", screen).is_none());
        apply(
            &mut state,
            r#"{"WorkspaceActivated":{"id":1,"focused":true}}"#,
        );
        apply(
            &mut state,
            r#"{"WindowLayoutsChanged":{"changes":[[7,{"tile_size":[1200,800],"tile_pos_in_workspace_view":[0,0]}]]}}"#,
        );
        assert!(state.focus("DP-1", screen).is_none());
        apply(
            &mut state,
            r#"{"WindowLayoutsChanged":{"changes":[[7,{"tile_size":[400,300],"tile_pos_in_workspace_view":null}]]}}"#,
        );
        assert!(state.focus("DP-1", screen).is_none());
        apply(
            &mut state,
            r#"{"WindowLayoutsChanged":{"changes":[[7,{"tile_size":[400,300],"tile_pos_in_workspace_view":[40,20]}]]}}"#,
        );
        assert_eq!(state.focus("DP-1", screen).map(|f| f.bounds.x), Some(40.));
        apply(&mut state, r#"{"WindowFocusChanged":{"id":null}}"#);
        assert!(state.focus("DP-1", screen).is_none());
        apply(&mut state, r#"{"WindowFocusChanged":{"id":7}}"#);
        apply(&mut state, r#"{"WindowClosed":{"id":7}}"#);
        assert!(state.focus("DP-1", screen).is_none());
    }
}
