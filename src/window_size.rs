//! Size the initial *client* area, then leave all resizing to the window manager.
//! Miniquad 0.4.11 takes physical pixels on X11 and DPI-aware Windows, but
//! points on macOS. The platform queries below return those same units.

pub fn initial_size() -> (i32, i32) {
    fit(work_area())
}

fn fit(area: Option<(i32, i32)>) -> (i32, i32) {
    let Some((width, height)) = area.filter(|&(w, h)| w > 0 && h > 0) else {
        // No display metrics (e.g. a backend without monitor discovery).
        return (1000, 720);
    };
    // Preserve the table's aspect ratio. Leave room for decorations and keep
    // the window easy to move, including on small and portrait displays.
    let scale = (width as f32 / super::W).min(height as f32 / super::H) * 0.9;
    (
        (super::W * scale).round().max(1.) as i32,
        (super::H * scale).round().max(1.) as i32,
    )
}

#[cfg(target_os = "linux")]
fn work_area() -> Option<(i32, i32)> {
    // Palace uses Miniquad's default Linux backend (X11, including XWayland).
    // Use the X protocol directly: no xrandr subprocess or extra system libs.
    use x11rb::connection::Connection;
    use x11rb::protocol::{
        randr,
        xproto::{AtomEnum, ConnectionExt},
    };

    let (conn, index) = x11rb::connect(None).ok()?;
    let screen = conn.setup().roots.get(index)?;
    let root = screen.root;
    let read = |name: &[u8], offset: u32, count: u32| -> Option<Vec<u32>> {
        let atom = conn.intern_atom(true, name).ok()?.reply().ok()?.atom;
        if atom == x11rb::NONE {
            return None;
        }
        let reply = conn.get_property(false, root, atom, AtomEnum::CARDINAL, offset, count)
            .ok()?.reply().ok()?;
        let data: Vec<_> = reply.value32()?.collect();
        (data.len() == count as usize).then_some(data)
    };

    // RandR 1.5 can split one root desktop into multiple physical monitors.
    // Prefer the primary, otherwise use the monitor containing the pointer.
    let monitors = randr::get_monitors(&conn, root, true).ok().and_then(|r| r.reply().ok());
    let monitor = monitors.as_ref().and_then(|r| {
        r.monitors.iter().find(|m| m.primary).or_else(|| {
            let pointer = conn.query_pointer(root).ok()?.reply().ok()?;
            r.monitors.iter().find(|m| {
                let dx = i32::from(pointer.root_x) - i32::from(m.x);
                let dy = i32::from(pointer.root_y) - i32::from(m.y);
                (0..i32::from(m.width)).contains(&dx) && (0..i32::from(m.height)).contains(&dy)
            })
        }).or_else(|| r.monitors.first())
    });
    let bounds = match monitor {
        Some(m) => (
            i32::from(m.x),
            i32::from(m.y),
            i32::from(m.width),
            i32::from(m.height),
        ),
        // Without RandR, the root may span several monitors. Bound the
        // fallback independently of any large virtual desktop.
        None => (
            0,
            0,
            i32::from(screen.width_in_pixels).min(1600),
            i32::from(screen.height_in_pixels).min(1000),
        ),
    };
    // EWMH work areas are per virtual desktop, not per monitor.
    let desktop = read(b"_NET_CURRENT_DESKTOP", 0, 1).map_or(0, |d| d[0]);
    let area = desktop.checked_mul(4).and_then(|offset| read(b"_NET_WORKAREA", offset, 4));
    Some(intersect(bounds, area.as_deref()))
}

#[cfg(any(target_os = "linux", test))]
fn intersect(bounds: (i32, i32, i32, i32), area: Option<&[u32]>) -> (i32, i32) {
    let (x, y, w, h) = bounds;
    if let Some(&[left, top, width, height]) = area {
        let (left, top) = (left as i32, top as i32);
        let right = left.saturating_add(width as i32);
        let bottom = top.saturating_add(height as i32);
        let dx = (x + w).min(right).saturating_sub(x.max(left));
        let dy = (y + h).min(bottom).saturating_sub(y.max(top));
        if dx > 0 && dy > 0 {
            return (dx, dy);
        }
    }
    (w, h)
}

#[cfg(target_os = "windows")]
fn work_area() -> Option<(i32, i32)> {
    use windows_sys::Win32::{
        Foundation::RECT,
        UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETWORKAREA},
    };
    let mut r = RECT::default();
    // SAFETY: SPI_GETWORKAREA writes one RECT at the supplied valid address.
    // It reports physical pixels even before Miniquad calls SetProcessDPIAware.
    let ok = unsafe { SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut r).cast(), 0) };
    (ok != 0).then_some((r.right - r.left, r.bottom - r.top))
}

#[cfg(target_os = "macos")]
fn work_area() -> Option<(i32, i32)> {
    use objc2::{rc::autoreleasepool, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSScreen};
    autoreleasepool(|_| {
        let mtm = MainThreadMarker::new()?;
        // Config runs before Miniquad sets up AppKit. It will reuse this
        // singleton, installing its own delegate and activation policy.
        let _app = NSApplication::sharedApplication(mtm);
        let screen = NSScreen::mainScreen(mtm)?;
        let size = screen.visibleFrame().size;
        Some((size.width as i32, size.height as i32))
    })
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn work_area() -> Option<(i32, i32)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_large_and_portrait_displays_fit_the_same_table() {
        for (w, h) in [(1280, 720), (1920, 1080), (3840, 2160), (1080, 1920)] {
            let (cw, ch) = fit(Some((w, h)));
            assert!(cw < w && ch < h);
            assert!(cw >= w * 89 / 100 || ch >= h * 89 / 100);
            assert!((cw as f32 * crate::H / crate::W - ch as f32).abs() < 1.);
        }
        assert_eq!(fit(Some((1920, 1080))), (1350, 972));
        assert_eq!(fit(Some((3840, 2160))), (2700, 1944));
        assert_eq!(fit(None), fit(Some((0, 0))));
    }

    #[test]
    fn desktop_panels_and_multiple_monitors() {
        let second = (1920, 0, 2560, 1440);
        assert_eq!(intersect(second, Some(&[0, 40, 4480, 1400])), (2560, 1400));
        assert_eq!(intersect(second, Some(&[0, 0, 1920, 1080])), (2560, 1440));
        assert_eq!(intersect(second, None), (2560, 1440));
    }
}
