//! The window's size. It follows the page until the user resizes it, and from
//! then on it keeps the size they chose.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, WebviewWindow};

pub const MIN_WIDTH: f64 = 420.0;
pub const MIN_HEIGHT: f64 = 280.0;
/// Long lists scroll once the window takes up this much of the screen's height.
const MAX_OF_SCREEN: f64 = 0.85;
/// When the screen's size isn't known.
const MAX_HEIGHT: f64 = 820.0;
/// Room for the title bar, and for a taskbar or Dock.
const SCREEN_MARGIN: f64 = 110.0;
/// Our own resizing is reported back to us within this time.
const ECHO: Duration = Duration::from_millis(700);

#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
struct Size {
    width: f64,
    height: f64,
    /// Picked by the user, so it stays as it is.
    chosen: bool,
}

impl Default for Size {
    fn default() -> Size {
        Size { width: 600.0, height: 640.0, chosen: false }
    }
}

struct State {
    size: Size,
    /// The height the page last asked for.
    page: Option<f64>,
    /// When we last changed the size ourselves.
    ours: Option<Instant>,
    /// Goes up on every change, so only the last one is written to disk.
    change: u64,
}

pub struct WindowSize {
    file: PathBuf,
    state: Mutex<State>,
}

impl WindowSize {
    pub fn load(file: PathBuf) -> WindowSize {
        let size: Size = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let size = Size { width: size.width.max(MIN_WIDTH), height: size.height.max(MIN_HEIGHT), ..size };
        WindowSize { file, state: Mutex::new(State { size, page: None, ours: None, change: 0 }) }
    }

    /// For a new window. The page corrects the height once it has loaded.
    pub fn opening(&self) -> LogicalSize<f64> {
        let mut st = self.state.lock().unwrap();
        st.ours = Some(Instant::now());
        LogicalSize::new(st.size.width, st.size.height)
    }

    pub fn chosen(&self) -> bool {
        self.state.lock().unwrap().size.chosen
    }
}

fn fitted(page: f64, screen: Option<f64>) -> f64 {
    let most = screen.map_or(MAX_HEIGHT, |s| (s * MAX_OF_SCREEN).min(s - SCREEN_MARGIN));
    page.min(most).max(MIN_HEIGHT)
}

/// The page is this tall now.
pub fn page_changed(window: &WebviewWindow, page: f64) {
    if page.is_finite() {
        window.state::<WindowSize>().state.lock().unwrap().page = Some(page);
        fit(window);
    }
}

fn fit(window: &WebviewWindow) {
    if window.is_maximized().unwrap_or(false) || window.is_fullscreen().unwrap_or(false) {
        return;
    }
    let Ok(scale) = window.scale_factor() else { return };
    let monitor = window.current_monitor().ok().flatten();
    let screen = monitor.as_ref().map(|m| m.size().to_logical::<f64>(scale).height);
    let size = {
        let size = window.state::<WindowSize>();
        let mut st = size.state.lock().unwrap();
        let Some(page) = st.page.filter(|_| !st.size.chosen) else { return };
        let height = fitted(page, screen);
        let now = window.inner_size().map_or(0.0, |s| s.to_logical::<f64>(scale).height);
        if (now - height).abs() < 1.5 {
            return;
        }
        st.size.height = height;
        st.ours = Some(Instant::now());
        LogicalSize::new(st.size.width, height)
    };
    if let Err(e) = window.set_size(size) {
        log::warn!("{e}");
    }
    save_soon(window.app_handle());

    // Growing downwards must not push the end of the window off the screen.
    if let (Some(monitor), Ok(at)) = (monitor, window.outer_position()) {
        let at = at.to_logical::<f64>(scale);
        let top = monitor.position().to_logical::<f64>(scale).y;
        let lowest = top + screen.unwrap_or(f64::MAX) - size.height - SCREEN_MARGIN / 2.0;
        if at.y > lowest {
            let _ = window.set_position(LogicalPosition::new(at.x, lowest.max(top)));
        }
    }
}

/// The system says the window has this size now.
pub fn resized(window: &WebviewWindow, now: LogicalSize<f64>) {
    // Minimizing reports a size of zero on Windows.
    let special = now.height < 1.0
        || window.is_minimized().unwrap_or(false)
        || window.is_maximized().unwrap_or(false)
        || window.is_fullscreen().unwrap_or(false);
    let Some(size) = window.try_state::<WindowSize>().filter(|_| !special) else { return };
    if size.state.lock().unwrap().user_resized(now, Instant::now()) {
        save_soon(window.app_handle());
    }
}

impl State {
    fn user_resized(&mut self, now: LogicalSize<f64>, at: Instant) -> bool {
        let same = (now.width - self.size.width).abs() < 2.0 && (now.height - self.size.height).abs() < 2.0;
        let echo = !self.size.chosen && self.ours.is_some_and(|t| at.duration_since(t) < ECHO);
        if same || echo {
            return false;
        }
        self.size = Size { width: now.width, height: now.height, chosen: true };
        true
    }
}

/// Goes back to following the page.
pub fn follow_page(window: &WebviewWindow) {
    {
        let size = window.state::<WindowSize>();
        let mut st = size.state.lock().unwrap();
        st.size = Size { width: Size::default().width, height: 0.0, chosen: false };
    }
    fit(window);
}

/// Dragging an edge reports many sizes a second, so this waits for the last.
fn save_soon(app: &AppHandle) {
    let change = {
        let size = app.state::<WindowSize>();
        let mut st = size.state.lock().unwrap();
        st.change += 1;
        st.change
    };
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let size = app.state::<WindowSize>();
        let st = size.state.lock().unwrap();
        if st.change == change {
            let saved = serde_json::to_vec(&st.size).map_err(std::io::Error::from);
            if let Err(e) = saved.and_then(|b| std::fs::write(&size.file, b)) {
                log::warn!("couldn't save the window size: {e}");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fits_between_limits() {
        assert_eq!(fitted(500.0, Some(1080.0)), 500.0);
        assert_eq!(fitted(100.0, Some(1080.0)), MIN_HEIGHT);
        assert_eq!(fitted(5000.0, Some(1000.0)), 850.0);
        assert_eq!(fitted(5000.0, Some(2000.0)), 1700.0);
        assert_eq!(fitted(5000.0, Some(700.0)), 700.0 - SCREEN_MARGIN);
        assert_eq!(fitted(5000.0, None), MAX_HEIGHT);
    }

    #[test]
    fn tells_the_user_resizing_from_our_own() {
        let start = Instant::now();
        let mut st = State { size: Size::default(), page: None, ours: Some(start), change: 0 };
        let later = start + ECHO * 2;
        assert!(!st.user_resized(LogicalSize::new(600.0, 500.0), start), "a late report of our own change");
        assert!(!st.user_resized(LogicalSize::new(600.6, 640.4), later), "rounding");
        assert!(st.user_resized(LogicalSize::new(700.0, 640.0), later));
        assert!(st.size.chosen && st.size.width == 700.0);
        assert!(st.user_resized(LogicalSize::new(710.0, 640.0), start), "every step of a drag counts");
    }
}
