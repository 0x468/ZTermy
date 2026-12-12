mod selection;

use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point as CellPoint, Side},
    selection::{Selection, SelectionType},
    term::TermMode,
};
use gpui_kit::*;

use super::{Command, OpenFiles, Terminal, input::cursor_key};

#[derive(Clone, Copy)]
enum Button {
    Left,
    Middle,
    Right,
}

impl Button {
    fn from_mouse(button: MouseButton) -> Option<Self> {
        match button {
            MouseButton::Left => Some(Self::Left),
            MouseButton::Middle => Some(Self::Middle),
            MouseButton::Right => Some(Self::Right),
            MouseButton::Navigate(_) => None,
        }
    }
}

#[derive(Clone, Copy)]
enum Report {
    Press(Button),
    Release(Button),
    Move(Option<Button>),
    WheelUp,
    WheelDown,
}

impl Report {
    fn encode(self, mode: TermMode, cell: CellPoint, mods: Modifiers) -> Option<Vec<u8>> {
        let sgr = mode.contains(TermMode::SGR_MOUSE);
        let release = matches!(self, Self::Release(_));
        let code = match self {
            Self::Press(b) => b as u8,
            Self::Release(b) if sgr => b as u8,
            Self::Release(_) => 3,
            Self::Move(b) => 32 + b.map_or(3, |b| b as u8),
            Self::WheelUp => 64,
            Self::WheelDown => 65,
        };
        let code =
            code + u8::from(mods.shift) * 4 + u8::from(mods.alt) * 8 + u8::from(mods.control) * 16;
        let x = cell.column.0 + 1;
        let y = usize::try_from(cell.line.0).ok()? + 1;
        if sgr {
            let end = if release { 'm' } else { 'M' };
            return Some(format!("\x1b[<{code};{x};{y}{end}").into_bytes());
        }
        let utf8 = mode.contains(TermMode::UTF8_MOUSE);
        let limit = if utf8 { 2015 } else { 223 };
        if (x > limit || y > limit) && !release {
            return None;
        }
        let mut bytes = vec![0x1b, b'[', b'M', code + 32];
        for coordinate in [x, y] {
            let value = (coordinate.min(limit) + 32) as u16;
            if utf8 && value >= 128 {
                bytes.push(0xc0 | (value >> 6) as u8);
                bytes.push(0x80 | (value as u8 & 0x3f));
            } else {
                bytes.push(value as u8);
            }
        }
        Some(bytes)
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum WheelTarget {
    #[default]
    History,
    Mouse,
    Cursor,
    Zoom,
}

impl WheelTarget {
    fn for_mode(mode: TermMode, modifiers: Modifiers) -> Self {
        if modifiers == Modifiers::control() {
            Self::Zoom
        } else if !modifiers.shift && mode.intersects(TermMode::MOUSE_MODE) {
            Self::Mouse
        } else if !modifiers.shift
            && mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL)
        {
            Self::Cursor
        } else {
            Self::History
        }
    }
}

#[derive(Default)]
pub(super) struct Pointer {
    buttons: [PressOwner; 3],
    last_cell: Option<CellPoint>,
    wheel_target: WheelTarget,
    wheel_remainder: f32,
    edge_scroll: Option<Task<()>>,
}

#[derive(Default, PartialEq)]
enum PressOwner {
    #[default]
    None,
    Selection,
    Application,
    Path(String),
}

impl Pointer {
    pub(super) fn reset_scroll(&mut self) {
        self.wheel_remainder = 0.;
    }

    fn scroll_lines(&mut self, target: WheelTarget, delta: f32) -> i32 {
        if target != self.wheel_target {
            self.reset_scroll();
            self.wheel_target = target;
        }
        let total = self.wheel_remainder + delta;
        self.wheel_remainder = total.fract();
        total as i32
    }
}

impl Terminal {
    pub(super) fn path_cell(&self, position: Point<Pixels>) -> Option<CellPoint> {
        let grid = self.screen.term.grid();
        let cells = size(
            self.geometry.width * grid.columns() as f32,
            self.geometry.height * grid.screen_lines() as f32,
        );
        Bounds::new(self.geometry.area.origin, cells)
            .contains(&position)
            .then(|| self.cell_at(position).0)
    }

    fn cell_at(&self, point: Point<Pixels>) -> (CellPoint, Side) {
        let grid = &self.screen.term;
        let local = point - self.geometry.area.origin;
        let x = (local.x / self.geometry.width).max(0.);
        let y = (local.y / self.geometry.height).floor() as i32;
        let row = y.clamp(0, grid.screen_lines() as i32 - 1) - grid.grid().display_offset() as i32;
        let column = (x as usize).min(grid.columns() - 1);
        let side = if x < grid.columns() as f32 && x.fract() < 0.5 {
            Side::Left
        } else {
            Side::Right
        };
        (CellPoint::new(Line(row), Column(column)), side)
    }

    fn report(&mut self, report: Report, cell: CellPoint, mods: Modifiers) -> bool {
        if let Some(bytes) = report.encode(*self.screen.term.mode(), cell, mods) {
            let _ = self.input.send(Command::Input(bytes));
            self.pointer.last_cell = Some(cell);
            true
        } else {
            false
        }
    }

    pub(super) fn mouse_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(button) = Button::from_mouse(ev.button) else {
            return;
        };
        if self.find.is_some() {
            self.close_find(window, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        let (cell, side) = self.cell_at(ev.position);
        let tracking = self.screen.term.mode().intersects(TermMode::MOUSE_MODE);
        if matches!(button, Button::Left)
            && ev.modifiers == Modifiers::control()
            && !tracking
            && self.has_remote_files()
            && let Some(hit) = self
                .path_cell(ev.position)
                .and_then(|p| self.screen.path_at(p))
        {
            self.pointer.buttons[button as usize] = PressOwner::Path(hit.path);
            return;
        }
        self.pointer.buttons[button as usize] =
            if cell.line.0 >= 0 && !ev.modifiers.shift && tracking {
                if self.screen.term.selection.take().is_some() {
                    cx.notify();
                }
                if self.report(Report::Press(button), cell, ev.modifiers) {
                    PressOwner::Application
                } else {
                    PressOwner::None
                }
            } else if matches!(button, Button::Left) {
                if ev.modifiers.shift
                    && !tracking
                    && ev.click_count == 1
                    && let Some(selection) = &mut self.screen.term.selection
                {
                    selection.update(cell, side);
                } else {
                    let kind = match ev.click_count {
                        _ if ev.modifiers.alt => SelectionType::Block,
                        2 => SelectionType::Semantic,
                        3.. => SelectionType::Lines,
                        _ => SelectionType::Simple,
                    };
                    self.screen.term.selection = Some(Selection::new(kind, cell, side));
                }
                cx.notify();
                PressOwner::Selection
            } else if matches!(button, Button::Right) {
                self.copy_selection(cx);
                PressOwner::None
            } else {
                PressOwner::None
            };
    }

    pub(super) fn mouse_up(&mut self, ev: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(button) = Button::from_mouse(ev.button) else {
            return;
        };
        match std::mem::take(&mut self.pointer.buttons[button as usize]) {
            PressOwner::Path(path) => {
                if self
                    .path_cell(ev.position)
                    .and_then(|p| self.screen.path_at(p))
                    .is_some_and(|hit| hit.path == path)
                {
                    cx.emit(OpenFiles(Some(path)));
                }
            }
            PressOwner::Selection => {
                self.pointer.edge_scroll = None;
                self.extend_selection(ev.position, cx);
            }
            PressOwner::Application if self.screen.term.mode().intersects(TermMode::MOUSE_MODE) => {
                let (mut cell, _) = self.cell_at(ev.position);
                cell.line.0 = cell.line.0.max(0);
                self.report(Report::Release(button), cell, ev.modifiers);
            }
            _ => {}
        }
    }

    pub(super) fn mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        let mode = *self.screen.term.mode();
        if !mode.intersects(TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG) {
            return;
        }
        let button = ev.pressed_button.and_then(Button::from_mouse);
        if let Some(b) = button {
            if self.pointer.buttons[b as usize] != PressOwner::Application {
                return;
            }
        } else if ev.modifiers.shift || !mode.contains(TermMode::MOUSE_MOTION) {
            return;
        }
        let (cell, _) = self.cell_at(ev.position);
        if self.pointer.last_cell != Some(cell) {
            self.report(Report::Move(button), cell, ev.modifiers);
        }
    }

    pub(super) fn scroll(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let mode = *self.screen.term.mode();
        let target = WheelTarget::for_mode(mode, ev.modifiers);
        if target == WheelTarget::Zoom {
            cx.stop_propagation();
        } else if self.ime.active() {
            return;
        }
        let pixels = ev.delta.pixel_delta(self.geometry.height);
        // GPUI's Windows backend delivers Shift+wheel on the horizontal axis.
        let delta = if ev.modifiers.shift && pixels.y == px(0.) {
            pixels.x
        } else {
            pixels.y
        };
        // Windows can request an entire page in one wheel event.
        let page = self.screen.term.screen_lines() as i32;
        let lines = self
            .pointer
            .scroll_lines(target, delta / self.geometry.height)
            .clamp(-page, page);
        if lines == 0 {
            return;
        }
        let count = lines.unsigned_abs() as usize;
        let bytes = match target {
            WheelTarget::Zoom => {
                // Windows can send several scroll lines per wheel notch.
                self.set_font_size(self.font_size + lines.signum(), cx);
                return;
            }
            WheelTarget::History => {
                self.screen.term.scroll_display(Scroll::Delta(lines));
                cx.notify();
                return;
            }
            WheelTarget::Mouse => {
                let (cell, _) = self.cell_at(ev.position);
                let report = if lines > 0 {
                    Report::WheelUp
                } else {
                    Report::WheelDown
                };
                let Some(bytes) = report.encode(mode, cell, ev.modifiers) else {
                    return;
                };
                bytes.repeat(count)
            }
            WheelTarget::Cursor => cursor_key(
                if lines > 0 { b'A' } else { b'B' },
                mode.contains(TermMode::APP_CURSOR),
            )
            .repeat(count),
        };
        let _ = self.input.send(Command::Input(bytes));
    }
}

#[cfg(test)]
mod tests {
    use super::{Button, CellPoint, Column, Line, Modifiers, Report, TermMode};

    #[test]
    fn wide_windows_never_wrap_legacy_mouse_coordinates_onto_another_cell() {
        let at = |column| CellPoint::new(Line(0), Column(column));
        let press = Report::Press(Button::Left);
        let release = Report::Release(Button::Left);
        let mods = Modifiers::default();
        let legacy = TermMode::MOUSE_REPORT_CLICK;
        assert_eq!(
            press.encode(legacy, at(222), mods).unwrap(),
            b"\x1b[M \xff!"
        );
        assert!(press.encode(legacy, at(223), mods).is_none());
        assert_eq!(
            release.encode(legacy, at(223), mods).unwrap(),
            b"\x1b[M#\xff!"
        );
        let utf8 = legacy | TermMode::UTF8_MOUSE;
        assert_eq!(
            press.encode(utf8, at(223), mods).unwrap(),
            b"\x1b[M \xc4\x80!"
        );
        assert_eq!(
            press.encode(utf8, at(2014), mods).unwrap(),
            b"\x1b[M \xdf\xbf!"
        );
        assert!(press.encode(utf8, at(2015), mods).is_none());
    }
}
