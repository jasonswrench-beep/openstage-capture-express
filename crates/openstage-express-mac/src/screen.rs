// SPDX-License-Identifier: Apache-2.0
//! The pictures of the screen on a Mac (spec section 8.5): ScreenCaptureKit, through OpenStage Capture's `Platform` and
//! `FrameSource`, as on Windows. The core asks ScreenCaptureKit for the whole display with an `SCContentFilter` that leaves out this
//! program's own windows (the capture bar and anything else Express has open when capturing starts), and leaves the cursor out:
//! Express draws its own cursor as a mark the author can change.
//!
//! Positions are in pixels throughout, the way the core gives them: a display's place on the desktop is its place in points times
//! the main display's scale, and its size is its own pixels. The event tap and the AX API work in points and convert with
//! [`main_scale`].
//!
//! The capture runs on its own thread and hands pictures over a small queue; if the program is too slow to take them, pictures are
//! thrown away rather than piling up in memory. The display is captured whole, even in window mode, and the window cropped out
//! afterwards, as on Windows (menus and tooltips are windows of their own).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TrySendError};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFString, CGRect};
use objc2_core_graphics::{
    CGDisplayBounds, CGMainDisplayID, CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo,
    CGWindowListOption,
};
use openstage_capture_windows::{system_platform, DisplayInfo};
use openstage_express_core::capture::{Area, Picture};

/// The displays, the main one first (1 is the main display).
pub fn displays() -> Result<Vec<DisplayInfo>, String> {
    system_platform().list_displays().map_err(|e| e.to_string())
}

/// Whether ScreenCaptureKit is available (macOS 13 or later).
pub fn capture_supported() -> bool {
    system_platform().capture_supported()
}

/// The display's own number (`CGDirectDisplayID`), which the core puts in its `system_name` as `display 1234`.
fn display_id(display: &DisplayInfo) -> Option<u32> {
    display.system_name.strip_prefix("display ")?.trim().parse().ok()
}

/// How many pixels a display has to a point (2 on a Retina display), from its size in pixels and its size in points.
fn scale_of(display: &DisplayInfo) -> f64 {
    let Some(id) = display_id(display) else { return 1.0 };
    let points = CGDisplayBounds(id).size.width;
    if points > 0.0 && display.width > 0 {
        (f64::from(display.width) / points).max(1.0)
    } else {
        1.0
    }
}

/// How many pixels there are to a point on the main display. Positions on the desktop are counted in these pixels.
pub fn main_scale() -> f64 {
    let main = CGMainDisplayID();
    displays()
        .ok()
        .and_then(|all| all.into_iter().find(|d| display_id(d) == Some(main)))
        .map(|d| scale_of(&d))
        .unwrap_or(1.0)
}

/// One open window that can be captured, as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowEntry {
    /// The Mac's own number for the window (`CGWindowID`).
    pub handle: isize,
    pub title: String,
    /// The program it belongs to, such as `TextEdit`.
    pub process: String,
    pub width: u32,
    pub height: u32,
}

impl WindowEntry {
    /// For the list and for a screen reader: `TextEdit: Untitled (800 by 600)`.
    pub fn describe(&self) -> String {
        format!("{}: {} ({} by {})", self.process, self.title, self.width, self.height)
    }
}

/// The windows a person would call open, the one in front first, leaving out this program's own. Titles need Screen Recording.
pub fn windows() -> Result<Vec<WindowEntry>, String> {
    let all = system_platform().list_windows().map_err(|e| e.to_string())?;
    Ok(all
        .into_iter()
        .map(|w| WindowEntry { handle: w.handle, title: w.title, process: w.process, width: w.width, height: w.height })
        .collect())
}

/// What the window list says about one window: whether it is on the screen and where (in points). None if it is not open.
fn window_info(handle: isize) -> Option<(bool, CGRect)> {
    let id = u32::try_from(handle).ok()?;
    let list = CGWindowListCopyWindowInfo(CGWindowListOption::OptionIncludingWindow, id)?;
    // A CFArray of CFDictionary; the one asked for is the only one.
    let list: &objc2_core_foundation::CFArray<CFDictionary<CFString, objc2_core_foundation::CFType>> =
        unsafe { list.cast_unchecked() };
    let info = list.get(0)?;
    let on_screen = info
        .get(&CFString::from_static_str("kCGWindowIsOnscreen"))
        .and_then(|v| v.downcast::<CFBoolean>().ok())
        .is_some_and(|b| b.as_bool());
    let bounds = info.get(&CFString::from_static_str("kCGWindowBounds"))?.downcast::<CFDictionary>().ok()?;
    let mut rect = CGRect::default();
    let ok = unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &mut rect) };
    ok.then_some((on_screen, rect))
}

/// The program that owns the window at this point of the desktop (pixels), front to back, among ordinary windows (not the menu bar or
/// the Dock). Used only when the AX API cannot say what was clicked.
pub fn window_owner_at(x: i32, y: i32) -> Option<i32> {
    let scale = main_scale();
    let (px, py) = (f64::from(x) / scale, f64::from(y) / scale);
    let options = CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
    let list = CGWindowListCopyWindowInfo(options, 0)?;
    let list: &objc2_core_foundation::CFArray<CFDictionary<CFString, objc2_core_foundation::CFType>> =
        unsafe { list.cast_unchecked() };
    let number = |info: &CFDictionary<CFString, objc2_core_foundation::CFType>, key: &'static str| {
        info.get(&CFString::from_static_str(key)).and_then(|v| v.downcast::<CFNumber>().ok()).and_then(|n| n.as_i64())
    };
    for info in list.iter() {
        if number(&info, "kCGWindowLayer") != Some(0) {
            continue;
        }
        let Some(bounds) =
            info.get(&CFString::from_static_str("kCGWindowBounds")).and_then(|v| v.downcast::<CFDictionary>().ok())
        else {
            continue;
        };
        let mut rect = CGRect::default();
        if !unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &mut rect) } {
            continue;
        }
        let inside = px >= rect.origin.x
            && py >= rect.origin.y
            && px < rect.origin.x + rect.size.width
            && py < rect.origin.y + rect.size.height;
        if inside {
            return number(&info, "kCGWindowOwnerPID").map(|pid| pid as i32);
        }
    }
    None
}

/// Whether this window still exists.
pub fn window_is_open(handle: isize) -> bool {
    window_info(handle).is_some()
}

/// The frame of a window in desktop pixels. None if the window is closed, minimised (not on the screen) or has no size.
pub fn window_area(handle: isize) -> Option<Area> {
    let (on_screen, rect) = window_info(handle)?;
    if !on_screen {
        return None;
    }
    area_from_points(rect, main_scale())
}

/// A rectangle in points as an area in desktop pixels.
fn area_from_points(rect: CGRect, scale: f64) -> Option<Area> {
    let width = (rect.size.width * scale).round();
    let height = (rect.size.height * scale).round();
    (width >= 1.0 && height >= 1.0).then(|| Area {
        x: (rect.origin.x * scale).round() as i32,
        y: (rect.origin.y * scale).round() as i32,
        width: width as u32,
        height: height as u32,
    })
}

/// The display that holds most of an area (the main one if the area is on none).
pub fn display_of<'a>(area: &Area, all: &'a [DisplayInfo]) -> Option<&'a DisplayInfo> {
    all.iter()
        .max_by_key(|d| area_of(d).intersect(area).map(|o| u64::from(o.width) * u64::from(o.height)).unwrap_or(0))
        .filter(|d| area_of(d).intersect(area).is_some())
        .or_else(|| all.iter().find(|d| d.main))
        .or_else(|| all.first())
}

/// The part of the desktop a display covers.
pub fn area_of(display: &DisplayInfo) -> Area {
    Area { x: display.x, y: display.y, width: display.width, height: display.height }
}

/// The display's scaling in percent (100 on an ordinary display, 200 on a Retina display), so the marks look the same size on any
/// display.
pub fn dpi_percent(display: &DisplayInfo) -> u32 {
    (scale_of(display) * 100.0).round().clamp(100.0, 500.0) as u32
}

/// The display with this number (1 is the main display), or the main display if there is no such number.
pub fn pick_display(all: &[DisplayInfo], number: u32) -> Option<&DisplayInfo> {
    all.iter().find(|d| d.number == number).or_else(|| all.iter().find(|d| d.main)).or_else(|| all.first())
}

/// Pictures of one display, arriving as they are taken.
pub struct ScreenFeed {
    frames: Receiver<(Instant, Picture)>,
    stop: Arc<AtomicBool>,
    skipped: Arc<AtomicU64>,
    ended: Arc<Mutex<Option<String>>>,
    thread: Option<JoinHandle<()>>,
    display: DisplayInfo,
}

/// How many pictures may wait to be taken by the noting thread. A Retina picture is 20 to 60 megabytes.
const WAITING: usize = 3;

impl ScreenFeed {
    /// Start capturing display number `number`. A picture closer than `min_gap` to the one before is dropped.
    pub fn start(number: u32, min_gap: Duration) -> Result<ScreenFeed, String> {
        let (tx, frames) = mpsc::sync_channel::<(Instant, Picture)>(WAITING);
        let stop = Arc::new(AtomicBool::new(false));
        let skipped = Arc::new(AtomicU64::new(0));
        let ended = Arc::new(Mutex::new(None));
        let (ready_tx, ready_rx) = mpsc::channel::<Result<DisplayInfo, String>>();
        let thread = {
            let (stop, skipped, ended) = (Arc::clone(&stop), Arc::clone(&skipped), Arc::clone(&ended));
            std::thread::spawn(move || {
                let platform = system_platform();
                let all = match platform.list_displays() {
                    Ok(all) if !all.is_empty() => all,
                    Ok(_) => {
                        let _ = ready_tx.send(Err("The Mac reports no display to capture.".to_string()));
                        return;
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e.to_string()));
                        return;
                    }
                };
                let Some(display) = pick_display(&all, number).cloned() else {
                    let _ = ready_tx.send(Err("There is no such display.".to_string()));
                    return;
                };
                // The core leaves this program's own windows out of the pictures (its SCContentFilter excludes them).
                let mut source = match platform.start_display_capture(&display, false) {
                    Ok(source) => source,
                    Err(e) => {
                        let _ = ready_tx.send(Err(e.to_string()));
                        return;
                    }
                };
                let _ = ready_tx.send(Ok(display));
                let mut last_kept: Option<Instant> = None;
                while !stop.load(Ordering::Acquire) {
                    match source.next_frame(Duration::from_millis(100)) {
                        Some(frame) => {
                            let now = Instant::now();
                            if last_kept.is_some_and(|t| now.duration_since(t) < min_gap) {
                                source.recycle(frame);
                                continue;
                            }
                            let Some(picture) = Picture::new(frame.width, frame.height, frame.bgra) else { continue };
                            last_kept = Some(now);
                            match tx.try_send((now, picture)) {
                                Ok(()) => {}
                                Err(TrySendError::Full(_)) => {
                                    skipped.fetch_add(1, Ordering::Relaxed);
                                }
                                Err(TrySendError::Disconnected(_)) => break,
                            }
                        }
                        None => {
                            if let Some(why) = source.ended() {
                                *ended.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
                                break;
                            }
                        }
                    }
                }
            })
        };
        match ready_rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(display)) => Ok(ScreenFeed { frames, stop, skipped, ended, thread: Some(thread), display }),
            Ok(Err(why)) => {
                let _ = thread.join();
                Err(why)
            }
            Err(_) => {
                stop.store(true, Ordering::Release);
                Err("The Mac did not start the screen capture in time.".to_string())
            }
        }
    }

    pub fn display(&self) -> &DisplayInfo {
        &self.display
    }

    /// The next picture, waiting up to `wait` for one.
    pub fn next(&self, wait: Duration) -> Result<(Instant, Picture), RecvTimeoutError> {
        self.frames.recv_timeout(wait)
    }

    /// Pictures thrown away because the program was too slow to take them.
    pub fn skipped(&self) -> u64 {
        self.skipped.load(Ordering::Relaxed)
    }

    /// Why the capture stopped by itself (the display went away), if it did.
    pub fn ended(&self) -> Option<String> {
        self.ended.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for ScreenFeed {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            for _ in 0..50 {
                if thread.is_finished() {
                    let _ = thread.join();
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_foundation::{CGPoint, CGSize};

    #[test]
    fn a_window_in_points_becomes_an_area_in_pixels() {
        let rect = CGRect { origin: CGPoint { x: 100.0, y: 50.0 }, size: CGSize { width: 400.0, height: 300.0 } };
        assert_eq!(area_from_points(rect, 2.0), Some(Area { x: 200, y: 100, width: 800, height: 600 }));
        assert_eq!(area_from_points(rect, 1.0), Some(Area { x: 100, y: 50, width: 400, height: 300 }));
        let empty = CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 0.0, height: 10.0 } };
        assert_eq!(area_from_points(empty, 2.0), None);
    }

    #[test]
    fn a_window_number_that_is_not_open_has_no_area() {
        assert!(!window_is_open(-1));
        assert_eq!(window_area(-1), None);
    }
}
