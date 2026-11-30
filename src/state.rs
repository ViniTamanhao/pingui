use std::collections::HashMap;

use crate::{
    animation::Rect,
    config::{CenterFocusedColumn, Layout},
    ipc::{Event, Message, Window, Workspace},
};

#[derive(Default)]
pub struct State {
    windows: HashMap<u64, Window>,
    workspaces: HashMap<u64, Workspace>,
    focused: Option<u64>,
    overview: bool,
    scroll_x: HashMap<u64, f64>,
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
                self.scroll_x
                    .retain(|id, _| self.workspaces.contains_key(id));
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
        }
    }

    fn window_on(&self, output: &str) -> Option<&Window> {
        let window = self.windows.get(&self.focused?)?;
        let workspace = self.workspaces.get(&window.workspace_id?)?;
        (!self.overview && workspace.is_active && workspace.output.as_deref() == Some(output))
            .then_some(window)
    }

    pub fn focus(&mut self, output: &str, surface: (i32, i32), layout: &Layout) -> Option<Focus> {
        let window = self.window_on(output)?;
        let id = window.id;
        let (width, height) = window.layout.tile_size;
        // Niri 26.04 exposes fullscreen tile dimensions, but has no explicit flag.
        let fills_output = (width - f64::from(surface.0)).abs() <= 1.
            && (height - f64::from(surface.1)).abs() <= 1.;
        if window.is_fullscreen.unwrap_or(fills_output) {
            return None;
        }
        let (x, y) = match window.layout.tile_pos_in_workspace_view {
            Some(position) => position,
            None => {
                let workspace = window.workspace_id?;
                let index = window.layout.pos_in_scrolling_layout?;
                let scroll = self.scroll_x.get(&workspace).copied().unwrap_or_default();
                let (position, scroll) =
                    self.tiled_position(workspace, index, surface, layout, scroll)?;
                self.scroll_x.insert(workspace, scroll);
                position
            }
        };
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
            id,
            bounds: Rect {
                x,
                y,
                width,
                height,
            },
        })
    }

    fn tiled_position(
        &self,
        workspace: u64,
        (focused_column, focused_row): (usize, usize),
        surface: (i32, i32),
        layout: &Layout,
        scroll: f64,
    ) -> Option<((f64, f64), f64)> {
        let struts = &layout.struts;
        let usable_width = f64::from(surface.0) - struts.left - struts.right;
        let usable_height = f64::from(surface.1) - struts.top - struts.bottom;
        if usable_width <= 0. || usable_height <= 0. {
            return None;
        }
        let gaps = layout.gaps;
        let mut tiles: Vec<_> = self
            .windows
            .values()
            .filter(|window| window.workspace_id == Some(workspace))
            .filter_map(|window| {
                let (column, row) = window.layout.pos_in_scrolling_layout?;
                let (width, height) = window.layout.tile_size;
                (column > 0
                    && row > 0
                    && width.is_finite()
                    && height.is_finite()
                    && width > 0.
                    && height > 0.)
                    .then_some((column, row, width, height))
            })
            .collect();
        tiles.sort_unstable_by_key(|&(column, row, _, _)| (column, row));

        let mut x = gaps;
        let mut target = None;
        for column in tiles.chunk_by(|a, b| a.0 == b.0) {
            let width = column.iter().map(|tile| tile.2).fold(0., f64::max);
            if column[0].0 == focused_column {
                let stack_height = column.iter().map(|tile| tile.3).sum::<f64>()
                    + gaps * column.len().saturating_sub(1) as f64;
                let mut y = ((usable_height - stack_height) / 2.).max(gaps);
                for &(_, row, _, height) in column {
                    if row == focused_row {
                        target = Some((x, y, width));
                        break;
                    }
                    y += height + gaps;
                }
            }
            x += width + gaps;
        }
        let (column_x, y, column_width) = target?;
        let scroll = match layout.center_focused_column {
            CenterFocusedColumn::Always => column_x + (column_width - usable_width) / 2.,
            CenterFocusedColumn::Never | CenterFocusedColumn::OnOverflow => {
                let leading = column_x - gaps;
                let trailing = (column_x + column_width + gaps - usable_width).min(leading);
                scroll
                    .clamp(trailing, leading)
                    .clamp(0., (x - usable_width).max(0.))
            }
        };
        Some(((column_x - scroll + struts.left, y + struts.top), scroll))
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
        assert_eq!(
            state
                .focus("DP-1", screen, &Layout::default())
                .map(|f| f.bounds.x),
            Some(10.)
        );
        assert!(state.focus("DP-2", screen, &Layout::default()).is_none());
        apply(&mut state, r#"{"OverviewOpenedOrClosed":{"is_open":true}}"#);
        assert!(state.focus("DP-1", screen, &Layout::default()).is_none());
        apply(
            &mut state,
            r#"{"OverviewOpenedOrClosed":{"is_open":false}}"#,
        );
        apply(
            &mut state,
            r#"{"WorkspaceActivated":{"id":2,"focused":true}}"#,
        );
        assert!(state.focus("DP-1", screen, &Layout::default()).is_none());
        apply(
            &mut state,
            r#"{"WorkspaceActivated":{"id":1,"focused":true}}"#,
        );
        apply(
            &mut state,
            r#"{"WindowLayoutsChanged":{"changes":[[7,{"tile_size":[1200,800],"tile_pos_in_workspace_view":[0,0]}]]}}"#,
        );
        assert!(state.focus("DP-1", screen, &Layout::default()).is_none());
        apply(
            &mut state,
            r#"{"WindowLayoutsChanged":{"changes":[[7,{"tile_size":[400,300],"tile_pos_in_workspace_view":null}]]}}"#,
        );
        assert!(state.focus("DP-1", screen, &Layout::default()).is_none());
        apply(
            &mut state,
            r#"{"WindowLayoutsChanged":{"changes":[[7,{"tile_size":[400,300],"tile_pos_in_workspace_view":[40,20]}]]}}"#,
        );
        assert_eq!(
            state
                .focus("DP-1", screen, &Layout::default())
                .map(|f| f.bounds.x),
            Some(40.)
        );
        apply(&mut state, r#"{"WindowFocusChanged":{"id":null}}"#);
        assert!(state.focus("DP-1", screen, &Layout::default()).is_none());
        apply(&mut state, r#"{"WindowFocusChanged":{"id":7}}"#);
        apply(&mut state, r#"{"WindowClosed":{"id":7}}"#);
        assert!(state.focus("DP-1", screen, &Layout::default()).is_none());
    }

    fn tiled_workspace() -> State {
        let mut state = State::default();
        apply(
            &mut state,
            r#"{"WorkspacesChanged":{"workspaces":[{"id":1,"output":"DP-1","is_active":true}]}}"#,
        );
        // Shuffled rows and columns, with a floating window that must not affect the stack.
        apply(
            &mut state,
            r#"{"WindowsChanged":{"windows":[
            {"id":3,"workspace_id":1,"is_focused":false,"layout":{"pos_in_scrolling_layout":[2,2],"tile_size":[500,200]}},
            {"id":5,"workspace_id":1,"is_focused":false,"layout":{"tile_size":[900,600],"tile_pos_in_workspace_view":[0,0]}},
            {"id":2,"workspace_id":1,"is_focused":false,"layout":{"pos_in_scrolling_layout":[2,1],"tile_size":[500,100]}},
            {"id":1,"workspace_id":1,"is_focused":true,"layout":{"pos_in_scrolling_layout":[1,1],"tile_size":[600,400]}},
            {"id":4,"workspace_id":1,"is_focused":false,"layout":{"pos_in_scrolling_layout":[3,1],"tile_size":[400,400]}}
        ]}}"#,
        );
        state
    }

    #[test]
    fn tiled_never_scrolls_only_as_far_as_needed() {
        let mut state = tiled_workspace();
        let layout = Layout::default();
        let size = (1000, 800);
        assert_eq!(
            state.focus("DP-1", size, &layout).map(|f| f.bounds.x),
            Some(16.)
        );
        apply(&mut state, r#"{"WindowFocusChanged":{"id":3}}"#);
        assert_eq!(
            state.focus("DP-1", size, &layout).map(|f| f.bounds),
            Some(Rect {
                x: 484.,
                y: 358.,
                width: 500.,
                height: 200.,
            })
        );
        apply(&mut state, r#"{"WindowFocusChanged":{"id":4}}"#);
        assert_eq!(
            state.focus("DP-1", size, &layout).map(|f| f.bounds.x),
            Some(584.)
        );
        apply(&mut state, r#"{"WindowFocusChanged":{"id":2}}"#);
        assert_eq!(
            state.focus("DP-1", size, &layout).map(|f| f.bounds.x),
            Some(68.)
        );
    }

    #[test]
    fn tiled_always_centers_column_with_struts() {
        let mut state = tiled_workspace();
        let mut layout = Layout {
            center_focused_column: CenterFocusedColumn::Always,
            ..Layout::default()
        };
        layout.struts.top = 40.;
        layout.struts.left = 50.;
        layout.struts.right = 10.;
        let size = (1000, 800);
        assert_eq!(
            state.focus("DP-1", size, &layout).map(|f| f.bounds.x),
            Some(220.)
        );
        apply(&mut state, r#"{"WindowFocusChanged":{"id":3}}"#);
        assert_eq!(
            state.focus("DP-1", size, &layout).map(|f| f.bounds),
            Some(Rect {
                x: 270.,
                y: 378.,
                width: 500.,
                height: 200.,
            })
        );
    }
}
