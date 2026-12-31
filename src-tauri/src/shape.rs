use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tauri::async_runtime::spawn;
use tauri::{
    LogicalSize, Manager, PhysicalPosition, PhysicalRect, PhysicalSize, Runtime, WebviewWindow,
    Window,
};
use tokio::time::sleep;

use crate::prefs::Prefs;

const PAUSE: Duration = Duration::from_millis(600);

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Shape {
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
}

#[derive(Default)]
pub struct Resizes(AtomicU64);

pub fn restore<R: Runtime>(window: &WebviewWindow<R>, shape: Shape) -> tauri::Result<()> {
    let wanted = LogicalSize::new(shape.width, shape.height);
    let wanted: PhysicalSize<u32> = wanted.to_physical(window.scale_factor()?);
    let monitor = window.current_monitor()?;
    let area = monitor.as_ref().map(|monitor| monitor.work_area());
    window.set_size(area.map_or(wanted, |area| PhysicalSize {
        width: wanted.width.min(area.size.width),
        height: wanted.height.min(area.size.height),
    }))?;
    if let Some(area) = area {
        window.set_position(inside(window.outer_position()?, window.outer_size()?, area))?;
    }
    if shape.maximized {
        window.maximize()?;
    }
    Ok(())
}

pub fn at_least<R: Runtime>(window: &WebviewWindow<R>, scale: f64) -> tauri::Result<()> {
    let windows = &window.app_handle().config().app.windows;
    let least = windows
        .first()
        .and_then(|it| it.min_width.zip(it.min_height));
    let Some((width, height)) = least else {
        return Ok(());
    };
    let factor = window.scale_factor()?;
    let mut least = LogicalSize::new(width * scale, height * scale);
    if let Some(monitor) = window.current_monitor()? {
        let room: LogicalSize<f64> = monitor.work_area().size.to_logical(factor);
        least.width = least.width.min(room.width);
        least.height = least.height.min(room.height);
    }
    window.set_min_size(Some(least))?;
    if window.is_maximized()? || window.is_minimized()? {
        return Ok(());
    }
    let now: LogicalSize<f64> = window.inner_size()?.to_logical(factor);
    if now.width + 1.0 > least.width && now.height + 1.0 > least.height {
        return Ok(());
    }
    let shape = Shape {
        width: now.width.max(least.width),
        height: now.height.max(least.height),
        maximized: false,
    };
    restore(window, shape)
}

fn inside(
    at: PhysicalPosition<i32>,
    size: PhysicalSize<u32>,
    area: &PhysicalRect<i32, u32>,
) -> PhysicalPosition<i32> {
    let place = |at: i32, size: u32, start: i32, room: u32| {
        let last = start.saturating_add_unsigned(room.saturating_sub(size));
        at.clamp(start, last)
    };
    PhysicalPosition {
        x: place(at.x, size.width, area.position.x, area.size.width),
        y: place(at.y, size.height, area.position.y, area.size.height),
    }
}

pub fn resized<R: Runtime>(window: &Window<R>) {
    // the first resize comes before anything is set up
    let Some(resizes) = window.try_state::<Resizes>() else {
        return;
    };
    let count = resizes.0.fetch_add(1, Ordering::Relaxed) + 1;
    let window = window.clone();
    spawn(async move {
        sleep(PAUSE).await;
        if window.state::<Resizes>().0.load(Ordering::Relaxed) == count {
            keep(&window);
        }
    });
}

pub fn keep<R: Runtime>(window: &Window<R>) {
    let Some(prefs) = window.try_state::<Prefs>() else {
        return;
    };
    if let Ok(Some(shape)) = current(window, prefs.window()) {
        let _ = prefs.save_window(shape);
    }
}

fn current<R: Runtime>(window: &Window<R>, before: Option<Shape>) -> tauri::Result<Option<Shape>> {
    if window.is_minimized()? || !window.is_visible()? {
        return Ok(None);
    }
    if window.is_maximized()? {
        let normal = before.or_else(|| configured(window));
        return Ok(normal.map(|shape| Shape {
            maximized: true,
            ..shape
        }));
    }
    let size: LogicalSize<f64> = window.inner_size()?.to_logical(window.scale_factor()?);
    Ok(Some(Shape {
        width: size.width,
        height: size.height,
        maximized: false,
    }))
}

fn configured<R: Runtime>(window: &Window<R>) -> Option<Shape> {
    let windows = &window.app_handle().config().app.windows;
    windows.first().map(|window| Shape {
        width: window.width,
        height: window.height,
        maximized: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_on_the_screen() {
        let area = PhysicalRect {
            position: PhysicalPosition::new(-1920, 0),
            size: PhysicalSize::new(1920, 1040),
        };
        let place = |x, y, width, height| {
            let at = PhysicalPosition::new(x, y);
            let at = inside(at, PhysicalSize::new(width, height), &area);
            (at.x, at.y)
        };
        assert_eq!(place(-1800, 100, 800, 500), (-1800, 100));
        assert_eq!(place(-500, 700, 800, 500), (-800, 540));
        assert_eq!(place(-3000, -20, 800, 500), (-1920, 0));
        assert_eq!(place(-1800, 100, 2500, 2000), (-1920, 0));
    }
}
