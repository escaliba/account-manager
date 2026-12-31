use std::thread::sleep;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowPlacement, GetWindowRect, IsHungAppWindow, IsIconic, IsZoomed, SW_SHOWMINNOACTIVE,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOZORDER,
    SetWindowPlacement, SetWindowPos, ShowWindowAsync, WINDOWPLACEMENT,
};

use crate::instance::Client;
use crate::titles;

const ROUNDS: usize = 3;
// Roblox makes this as big as it needs, but it never ends up with nothing to draw
const SMALLEST: (i32, i32) = (320, 240);
const TIME_TO_SHRINK: Duration = Duration::from_millis(400);

#[derive(Clone, Copy, Debug, PartialEq)]
struct Area {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
}

impl From<RECT> for Area {
    fn from(rect: RECT) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        }
    }
}

struct Grid {
    screen: Area,
    columns: i32,
    rows: i32,
}

impl Grid {
    fn new(screen: Area, count: usize) -> Self {
        let count = i32::try_from(count).unwrap_or(i32::MAX).max(1);
        let long = (1..=count).find(|side| side.saturating_mul(*side) >= count);
        let long = long.unwrap_or(1);
        let short = (count + long - 1) / long;
        let (columns, rows) = match screen.width >= screen.height {
            true => (long, short),
            false => (short, long),
        };
        Self {
            screen,
            columns,
            rows,
        }
    }

    fn cell(&self) -> (i32, i32) {
        let Self {
            screen,
            columns,
            rows,
        } = self;
        (screen.width / columns, screen.height / rows)
    }

    // windows that refuse to get as small as their cell overlap instead of leaving the screen
    fn spot(&self, index: usize, (width, height): (i32, i32)) -> (i32, i32) {
        let index = index as i32;
        let along = |start: i32, room: i32, at: i32, count: i32| match count {
            1 => start,
            _ => start + room.max(0) * at / (count - 1),
        };
        let Self { screen, .. } = self;
        let (column, row) = (index % self.columns, index / self.columns);
        (
            along(screen.left, screen.width - width, column, self.columns),
            along(screen.top, screen.height - height, row, self.rows),
        )
    }
}

pub fn arrange(clients: &[Client], app: HWND) -> usize {
    let Some(screen) = screen_of(app) else {
        return 0;
    };
    let windows = main_windows(clients);
    let grid = Grid::new(screen, windows.len());
    windows.iter().for_each(|window| restore(*window));
    // a window can change its size again after the move, on a screen with other scaling
    for round in 0..ROUNDS {
        for (index, window) in windows.iter().enumerate() {
            place(*window, &grid, index, round == 0, app);
        }
    }
    windows.len()
}

pub fn minimize(clients: &[Client]) -> usize {
    let windows = main_windows(clients);
    let (width, height) = SMALLEST;
    for window in &windows {
        restore(*window);
        let how = SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE;
        let _ = unsafe { SetWindowPos(*window, None, 0, 0, width, height, how) };
    }
    // a game that's minimized right away would keep its picture at the old size
    sleep(TIME_TO_SHRINK);
    for window in &windows {
        let _ = unsafe { ShowWindowAsync(*window, SW_SHOWMINNOACTIVE) };
    }
    windows.len()
}

fn main_windows(clients: &[Client]) -> Vec<HWND> {
    let all = titles::windows();
    clients
        .iter()
        .filter_map(|client| {
            let own = all.iter().filter(|(_, id)| *id == client.process_id);
            own.map(|(window, _)| *window)
                .max_by_key(|it| size_of_normal(*it))
        })
        .filter(|window| !unsafe { IsHungAppWindow(*window) }.as_bool())
        .collect()
}

fn place(window: HWND, grid: &Grid, index: usize, is_first: bool, app: HWND) {
    let (Some(outer), Some(seen)) = (outer(window), seen(window)) else {
        return;
    };
    let (width, height) = grid.cell();
    let size = match is_first {
        true => (width, height),
        false => (seen.width, seen.height),
    };
    let (left, top) = grid.spot(index, size);
    let wanted = Area {
        left,
        top,
        width,
        height,
    };
    if seen == wanted && !is_first {
        return;
    }
    // Windows counts an invisible border around a window as part of it
    let _ = unsafe {
        SetWindowPos(
            window,
            Some(app),
            left - (seen.left - outer.left),
            top - (seen.top - outer.top),
            width + outer.width - seen.width,
            height + outer.height - seen.height,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        )
    };
}

fn screen_of(window: HWND) -> Option<Area> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
    let found = unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool();
    found.then(|| info.rcWork.into())
}

fn placement(window: HWND) -> Option<WINDOWPLACEMENT> {
    let mut placement = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    unsafe { GetWindowPlacement(window, &mut placement) }.ok()?;
    Some(placement)
}

fn restore(window: HWND) {
    let is_small_or_full = unsafe { IsIconic(window).as_bool() || IsZoomed(window).as_bool() };
    if let Some(mut placement) = placement(window).filter(|_| is_small_or_full) {
        placement.showCmd = SW_SHOWNOACTIVATE.0 as u32;
        let _ = unsafe { SetWindowPlacement(window, &placement) };
    }
}

fn size_of_normal(window: HWND) -> i64 {
    placement(window).map_or(0, |it| {
        let normal = Area::from(it.rcNormalPosition);
        i64::from(normal.width) * i64::from(normal.height)
    })
}

fn outer(window: HWND) -> Option<Area> {
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect) }.ok()?;
    Some(rect.into())
}

fn seen(window: HWND) -> Option<Area> {
    let mut rect = RECT::default();
    let size = size_of::<RECT>() as u32;
    let into = (&raw mut rect).cast();
    unsafe { DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, into, size) }.ok()?;
    Some(rect.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: Area = Area {
        left: 100,
        top: 0,
        width: 1920,
        height: 1040,
    };

    fn shape(screen: Area, count: usize) -> (i32, i32) {
        let grid = Grid::new(screen, count);
        (grid.columns, grid.rows)
    }

    #[test]
    fn the_grid_fits_every_count() {
        let shapes = [1, 2, 3, 4, 5, 6, 7, 9, 10, 12, 13].map(|count| shape(WIDE, count));
        let wanted = [
            (1, 1),
            (2, 1),
            (2, 2),
            (2, 2),
            (3, 2),
            (3, 2),
            (3, 3),
            (3, 3),
            (4, 3),
            (4, 3),
            (4, 4),
        ];
        assert_eq!(shapes, wanted);
        let tall = Area {
            width: 1080,
            height: 1880,
            ..WIDE
        };
        assert_eq!((shape(tall, 2), shape(tall, 5)), ((1, 2), (2, 3)));
    }

    #[test]
    fn windows_line_up_and_stay_on_the_screen() {
        let grid = Grid::new(WIDE, 4);
        assert_eq!(grid.cell(), (960, 520));
        let spots = [0, 1, 2, 3].map(|index| grid.spot(index, grid.cell()));
        assert_eq!(spots, [(100, 0), (1060, 0), (100, 520), (1060, 520)]);
        let stubborn = [0, 1, 2, 3].map(|index| grid.spot(index, (1000, 640)));
        assert_eq!(stubborn, [(100, 0), (1020, 0), (100, 400), (1020, 400)]);
        assert_eq!(grid.spot(3, (3000, 3000)), (100, 0));
    }
}
