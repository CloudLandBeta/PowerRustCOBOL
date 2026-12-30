// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Blur the desktop behind every window of this application (spec 083).
//!
//! A see-through theme — the IDE's Spatial, and the Spatial form theme an
//! application can choose — wants the desktop behind its transparent windows
//! blurred, the way a floating glass panel softens the room behind it.
//!
//! winit can blur the one window it hands an app (`Window::set_blur`), but
//! eframe hands over only the main window: designer windows, child forms and
//! dialogs are viewports nobody holds a handle to. So this asks the operating
//! system directly, for every window the application owns.
//!
//! - **macOS:** the window server's background blur, through the same private
//!   Core Graphics call winit and Terminal.app use.
//! - **Windows:** the DWM system backdrop (acrylic) on Windows 11, and the
//!   older blur-behind on Windows 10, for every top-level window on the
//!   calling thread.
//! - **Linux and elsewhere:** nothing here. The compositor decides; the host
//!   asks winit for the main window, which KDE on Wayland honours.
//!
//! It also groups windows ([`attach_child_window`]): on macOS a window docked
//! to another is made its native child, so the window server moves the two in
//! the same screen update.
//!
//! And it rounds them ([`round_window`]): the blur follows a window's alpha, and
//! a faint pixel outside a rounded window's arc — a soft shadow's last feather —
//! would blur a rectangle behind the corner, so on macOS the window's content is
//! clipped to the arc.
//!
//! Call it on the thread that owns the windows — the main thread, where egui
//! runs its frame. It is cheap and idempotent, so a host may call it every
//! second to catch windows opened since the last call.

/// Make the window whose frame is `child` a native child of the window whose
/// frame is `parent`, so the operating system moves it WITH its parent — in
/// the same screen update, while the parent is dragged — instead of the
/// application chasing the parent a frame behind. Frames are outer rects in
/// points, `(x, y, width, height)`, top-left origin on the primary screen, as
/// egui reports them. `true` once the child is attached (already attached
/// included); `false` when either window is not found, or where the platform
/// has no such grouping (only macOS has it), so a caller keeps positioning
/// the window itself.
///
/// Call it on the thread that owns the windows, like [`set_all_windows`].
pub fn attach_child_window(parent: (f64, f64, f64, f64), child: (f64, f64, f64, f64)) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos_group::attach(parent, child)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (parent, child);
        false
    }
}

/// Bring the window whose frame is `parent` — and, with it, every native child
/// window attached to it ([`attach_child_window`]) — in front of other
/// windows, without taking the keyboard from the window that has it. So a
/// click on any window of a group brings the whole group forward. `false`
/// where the window is not found or the platform has no grouping.
pub fn raise_group(parent: (f64, f64, f64, f64)) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos_group::raise(parent)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = parent;
        false
    }
}

/// Round the window whose frame is `frame` to `radius` points: its content
/// layer is clipped to the arc, so every pixel outside it is fully transparent
/// whatever was painted there — a soft shadow, a glow, a faint fill — and the
/// window server's blur, which follows the window's alpha, ends at the arc too.
/// Without it the blur is a RECTANGLE as soon as anything paints one pixel with
/// the slightest alpha outside the arc, and a rounded window shows a frosted
/// block behind its corners. `frame` is the outer rect in points,
/// `(x, y, width, height)`, top-left origin on the primary screen, as
/// [`attach_child_window`] takes it. `true` once the window is rounded (rounded
/// already included); `false` when no window has that frame, or where the
/// platform has nothing to ask (only macOS does: Windows and Linux blur the
/// whole window rectangle), so a caller tries again on a later frame.
///
/// Call it on the thread that owns the windows, like [`set_all_windows`].
pub fn round_window(frame: (f64, f64, f64, f64), radius: f64) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos_group::round(frame, radius)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (frame, radius);
        false
    }
}

/// The part of the screen a window may use — without the menu bar and the
/// dock (macOS) or the task bar (Windows) — as `(x, y, width, height)` in
/// points, top-left origin on the primary screen, as egui reports window
/// frames. On Windows, the screen most of `window` is on: its outer frame in
/// those points, `scale` pixels to the point. On macOS, the screen holding the
/// window that has the keyboard. `None` where the platform does not say
/// (Linux), so a caller falls back to the monitor's size.
pub fn usable_screen_area(window: (f64, f64, f64, f64), scale: f64) -> Option<(f64, f64, f64, f64)> {
    #[cfg(target_os = "macos")]
    {
        let _ = (window, scale);
        macos_group::usable_area()
    }
    #[cfg(target_os = "windows")]
    {
        windows::work_area(window, scale)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (window, scale);
        None
    }
}

/// Give the title bar of every see-through window of this application the operating system's own
/// background. A transparent window has no background of its own, and since macOS 11 a plain title
/// bar is nothing but the window's background, so the bar shows the desktop (blurred or not) behind
/// it. On macOS this lays the system's window-background colour, which follows light and dark, inside
/// the title bar's own container of each titled, non-full-screen, non-opaque window, once per window,
/// under the system's buttons and title; the content under the bar stays see-through. (Never as a
/// view of the window's frame view: AppKit then dissolves the title bar and lays the title out again,
/// at the left edge, under the buttons.) Returns how many windows were given one in this call.
/// Windows and Linux draw the title bar themselves: nothing is done and `0` comes back.
///
/// Call it on the thread that owns the windows, like [`set_all_windows`]; it is idempotent.
pub fn fill_title_bars() -> usize {
    #[cfg(target_os = "macos")]
    {
        macos_group::fill_title_bars()
    }
    #[cfg(not(target_os = "macos"))]
    {
        0
    }
}

/// What the operating system lays over the top of a full-screen window when the pointer reaches it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FullScreenTop {
    /// How much of the window's top those bars cover, in points.
    pub height: f64,
    /// Where the pointer is, in points from the window's top left corner; above the window it is negative.
    pub pointer: (f64, f64),
}

/// [`FullScreenTop`] of the full-screen window whose frame is `window`: `(x, y, width, height)` in points, top-left
/// origin, as egui reports it. On macOS the window's title bar slides over its content when the pointer reaches the top
/// of the screen, below the menu bar where that is over the window too (it is not beside a camera, where the window
/// starts below it). `None` for a window that is not full screen, and on Windows and Linux, which bring nothing.
///
/// Call it on the thread that owns the windows.
pub fn full_screen_top(window: (f64, f64, f64, f64)) -> Option<FullScreenTop> {
    #[cfg(target_os = "macos")]
    {
        macos_group::full_screen_top(window)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = window;
        None
    }
}

/// The height of the title bar the operating system gives a titled window, in points.
#[cfg(target_os = "macos")]
pub fn title_bar_height() -> f64 {
    macos_group::title_bar_height()
}

/// How much of a full-screen window's top the bars cover: its title bar, and as much of the menu bar as is not in the
/// strip of the screen left free above the window (`above`).
#[cfg(any(target_os = "macos", test))]
fn bars_over(title: f64, menu: f64, above: f64) -> f64 {
    title + (menu - above).max(0.0)
}

/// `frame`, in points at `scale` pixels to the point, as the pixel edges
/// `(left, top, right, bottom)` Windows measures screens in.
#[cfg(any(target_os = "windows", test))]
fn to_pixels((x, y, w, h): (f64, f64, f64, f64), scale: f64) -> (i32, i32, i32, i32) {
    let px = |v: f64| (v * scale).round() as i32;
    (px(x), px(y), px(x + w), px(y + h))
}

/// Pixel edges `(left, top, right, bottom)` as a frame in points at `scale`
/// pixels to the point; `None` for an empty one.
#[cfg(any(target_os = "windows", test))]
fn to_points((l, t, r, b): (i32, i32, i32, i32), scale: f64) -> Option<(f64, f64, f64, f64)> {
    (r > l && b > t && scale > 0.0)
        .then(|| (l as f64 / scale, t as f64 / scale, (r - l) as f64 / scale, (b - t) as f64 / scale))
}

/// Blur (`true`) or stop blurring (`false`) the desktop behind every window of
/// this application. Does nothing where the platform offers no blur.
pub fn set_all_windows(blur: bool) {
    #[cfg(target_os = "macos")]
    macos::set_all_windows(if blur { 80 } else { 0 });
    #[cfg(target_os = "windows")]
    windows::set_all_windows(blur);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let _ = blur;
}

/// Whether this platform blurs from [`set_all_windows`]. On the others a host
/// should still ask winit for its main window (Linux/KDE on Wayland).
pub const fn supported() -> bool {
    cfg!(any(target_os = "macos", target_os = "windows"))
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{c_char, c_void};

    type Id = *mut c_void;
    type Sel = *mut c_void;

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend();
    }

    // The window-server calls winit and Terminal.app use for background blur.
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGSMainConnectionID() -> Id;
        fn CGSSetWindowBackgroundBlurRadius(connection: Id, window: isize, radius: i64) -> i32;
    }

    pub(super) fn set_all_windows(radius: i64) {
        // objc_msgSend must be called through a pointer of each message's
        // exact signature (arm64 has no varargs convention for it).
        unsafe {
            let send_id: extern "C" fn(Id, Sel) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let send_usize: extern "C" fn(Id, Sel) -> usize =
                std::mem::transmute(objc_msgSend as *const ());
            let send_index: extern "C" fn(Id, Sel, usize) -> Id =
                std::mem::transmute(objc_msgSend as *const ());
            let send_isize: extern "C" fn(Id, Sel) -> isize =
                std::mem::transmute(objc_msgSend as *const ());

            let class = objc_getClass(c"NSApplication".as_ptr());
            if class.is_null() {
                return;
            }
            let app = send_id(class, sel_registerName(c"sharedApplication".as_ptr()));
            if app.is_null() {
                return;
            }
            let windows = send_id(app, sel_registerName(c"windows".as_ptr()));
            if windows.is_null() {
                return;
            }
            let count = send_usize(windows, sel_registerName(c"count".as_ptr()));
            let at = sel_registerName(c"objectAtIndex:".as_ptr());
            let number = sel_registerName(c"windowNumber".as_ptr());
            let connection = CGSMainConnectionID();
            for i in 0..count {
                let window = send_index(windows, at, i);
                if !window.is_null() {
                    let id = send_isize(window, number);
                    let _ = CGSSetWindowBackgroundBlurRadius(connection, id, radius);
                }
            }
        }
    }
}

/// macOS window groups: `-[NSWindow addChildWindow:ordered:]`, the way an
/// inspector palette stays with its document window.
#[cfg(target_os = "macos")]
mod macos_group {
    use std::ffi::{c_char, c_void};

    type Id = *mut c_void;
    type Sel = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend();
        #[cfg(target_arch = "x86_64")]
        fn objc_msgSend_stret();
    }

    // `CALayer`, which `round` talks to: loaded with the framework even where
    // nothing else of this crate reaches it (a test binary has no AppKit).
    #[link(name = "QuartzCore", kind = "framework")]
    unsafe extern "C" {}

    /// `[object frame]`: an `NSRect` comes back in registers on arm64 and
    /// through a hidden pointer (`objc_msgSend_stret`) on x86_64.
    unsafe fn frame_of(object: Id) -> Rect {
        unsafe { rect_of(object, c"frame") }
    }

    /// `[object <selector>]` for a message that answers an `NSRect`.
    unsafe fn rect_of(object: Id, selector: &std::ffi::CStr) -> Rect {
        unsafe {
            let sel = sel_registerName(selector.as_ptr());
            #[cfg(target_arch = "x86_64")]
            {
                let send: extern "C" fn(*mut Rect, Id, Sel) = std::mem::transmute(objc_msgSend_stret as *const ());
                let mut r = Rect::default();
                send(&mut r, object, sel);
                r
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
                let send: extern "C" fn(Id, Sel) -> Rect = std::mem::transmute(objc_msgSend as *const ());
                send(object, sel)
            }
        }
    }

    /// Whether a Cocoa frame (bottom-left origin) is the egui frame `want`
    /// (top-left origin) on a primary screen `screen_h` points tall.
    pub(super) fn same_frame(cocoa: (f64, f64, f64, f64), want: (f64, f64, f64, f64), screen_h: f64) -> bool {
        let (x, y, w, h) = cocoa;
        let top = screen_h - (y + h);
        (x - want.0).abs() <= 2.0 && (top - want.1).abs() <= 2.0 && (w - want.2).abs() <= 2.0 && (h - want.3).abs() <= 2.0
    }

    /// The application window whose frame is `want`, if one is.
    unsafe fn window_at(want: (f64, f64, f64, f64)) -> Id {
        unsafe {
            let send_id: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let send_usize: extern "C" fn(Id, Sel) -> usize = std::mem::transmute(objc_msgSend as *const ());
            let send_index: extern "C" fn(Id, Sel, usize) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let at = sel_registerName(c"objectAtIndex:".as_ptr());
            let count = sel_registerName(c"count".as_ptr());
            let screens = send_id(objc_getClass(c"NSScreen".as_ptr()), sel_registerName(c"screens".as_ptr()));
            if screens.is_null() || send_usize(screens, count) == 0 {
                return std::ptr::null_mut();
            }
            let screen_h = frame_of(send_index(screens, at, 0)).h;
            let app = send_id(objc_getClass(c"NSApplication".as_ptr()), sel_registerName(c"sharedApplication".as_ptr()));
            if app.is_null() {
                return std::ptr::null_mut();
            }
            let windows = send_id(app, sel_registerName(c"windows".as_ptr()));
            if windows.is_null() {
                return std::ptr::null_mut();
            }
            for i in 0..send_usize(windows, count) {
                let w = send_index(windows, at, i);
                if !w.is_null() {
                    let f = frame_of(w);
                    if same_frame((f.x, f.y, f.w, f.h), want, screen_h) {
                        return w;
                    }
                }
            }
            std::ptr::null_mut()
        }
    }

    pub(super) fn usable_area() -> Option<(f64, f64, f64, f64)> {
        unsafe {
            let send_id: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let send_usize: extern "C" fn(Id, Sel) -> usize = std::mem::transmute(objc_msgSend as *const ());
            let send_index: extern "C" fn(Id, Sel, usize) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let screens = send_id(objc_getClass(c"NSScreen".as_ptr()), sel_registerName(c"screens".as_ptr()));
            if screens.is_null() || send_usize(screens, sel_registerName(c"count".as_ptr())) == 0 {
                return None;
            }
            let screen_h = frame_of(send_index(screens, sel_registerName(c"objectAtIndex:".as_ptr()), 0)).h;
            let main = send_id(objc_getClass(c"NSScreen".as_ptr()), sel_registerName(c"mainScreen".as_ptr()));
            if main.is_null() {
                return None;
            }
            let v = rect_of(main, c"visibleFrame");
            (v.w > 0.0 && v.h > 0.0).then(|| (v.x, screen_h - (v.y + v.h), v.w, v.h))
        }
    }

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Point {
        x: f64,
        y: f64,
    }

    /// The menu bar's height where AppKit does not say it (it is hidden while a window is full screen).
    const MENU_BAR: f64 = 24.0;

    /// See [`super::title_bar_height`]: what a titled window's frame adds to its content.
    pub(super) fn title_bar_height() -> f64 {
        unsafe {
            let class = objc_getClass(c"NSWindow".as_ptr());
            if class.is_null() {
                return 0.0;
            }
            let sel = sel_registerName(c"frameRectForContentRect:styleMask:".as_ptr());
            let content = Rect { x: 0.0, y: 0.0, w: 400.0, h: 300.0 };
            #[cfg(target_arch = "x86_64")]
            let frame = {
                let send: extern "C" fn(*mut Rect, Id, Sel, Rect, usize) = std::mem::transmute(objc_msgSend_stret as *const ());
                let mut r = Rect::default();
                send(&mut r, class, sel, content, STYLE_TITLED);
                r
            };
            #[cfg(not(target_arch = "x86_64"))]
            let frame = {
                let send: extern "C" fn(Id, Sel, Rect, usize) -> Rect = std::mem::transmute(objc_msgSend as *const ());
                send(class, sel, content, STYLE_TITLED)
            };
            (frame.h - content.h).max(0.0)
        }
    }

    /// See [`super::full_screen_top`].
    pub(super) fn full_screen_top(want: (f64, f64, f64, f64)) -> Option<super::FullScreenTop> {
        unsafe {
            let send_id: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let send_usize: extern "C" fn(Id, Sel) -> usize = std::mem::transmute(objc_msgSend as *const ());
            let send_f64: extern "C" fn(Id, Sel) -> f64 = std::mem::transmute(objc_msgSend as *const ());
            let send_point: extern "C" fn(Id, Sel) -> Point = std::mem::transmute(objc_msgSend as *const ());
            let window = window_at(want);
            if window.is_null() {
                return None;
            }
            let style = send_usize(window, sel_registerName(c"styleMask".as_ptr()));
            if style & STYLE_FULL_SCREEN == 0 {
                return None;
            }
            let frame = frame_of(window);
            let screen = send_id(window, sel_registerName(c"screen".as_ptr()));
            let above = if screen.is_null() {
                0.0
            } else {
                let s = frame_of(screen);
                (s.y + s.h) - (frame.y + frame.h)
            };
            let app = send_id(objc_getClass(c"NSApplication".as_ptr()), sel_registerName(c"sharedApplication".as_ptr()));
            let menu = send_id(app, sel_registerName(c"mainMenu".as_ptr()));
            let menu = if menu.is_null() { 0.0 } else { send_f64(menu, sel_registerName(c"menuBarHeight".as_ptr())) };
            let title = if style & STYLE_TITLED == 0 { 0.0 } else { title_bar_height() };
            let at = send_point(objc_getClass(c"NSEvent".as_ptr()), sel_registerName(c"mouseLocation".as_ptr()));
            Some(super::FullScreenTop {
                height: super::bars_over(title, menu.max(MENU_BAR), above),
                pointer: (at.x - frame.x, (frame.y + frame.h) - at.y),
            })
        }
    }

    // `NSWindowStyleMask` bits that decide whether a window has a title bar of its own to fill.
    const STYLE_TITLED: usize = 1 << 0;
    const STYLE_FULL_SCREEN: usize = 1 << 14;
    const STYLE_FULL_SIZE_CONTENT: usize = 1 << 15;
    // `NSBox`: a custom box with no border and no title is a plain filled rectangle; `NSWindowBelow`
    // puts a view under its siblings; `NSViewWidthSizable | NSViewHeightSizable` keeps it as large as
    // its parent.
    const BOX_CUSTOM: usize = 4;
    const BOX_NO_BORDER: usize = 0;
    const BOX_NO_TITLE: usize = 0;
    const WINDOW_BELOW: isize = -1;
    const SIZE_WITH_PARENT: usize = 2 | 16;
    /// The identifier of the view [`fill_title_bars`] adds, so a window is given one only once.
    const FILL_ID: &std::ffi::CStr = c"prc-title-bar-fill";
    /// The view of the frame view that holds the system's title bar: its background, buttons and title.
    const TITLE_BAR_CONTAINER: &std::ffi::CStr = c"NSTitlebarContainerView";

    /// See [`super::fill_title_bars`]. The view is an `NSBox` (a custom one, no border, no title) filled with
    /// `windowBackgroundColor`, a dynamic colour that follows light and dark, added to the title bar's
    /// container BELOW its other subviews: the system's buttons and title draw above it. It is not added to
    /// the frame view: there it makes AppKit dissolve the container and lay the title out again, at the left
    /// edge, under the buttons (found by looking at the views of a window before and after). Where the
    /// container is not found (AppKit names it privately) the window is left as it is.
    pub(super) fn fill_title_bars() -> usize {
        unsafe {
            let send_id: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let send_usize: extern "C" fn(Id, Sel) -> usize = std::mem::transmute(objc_msgSend as *const ());
            let send_bool: extern "C" fn(Id, Sel) -> i8 = std::mem::transmute(objc_msgSend as *const ());
            let send_bool_id: extern "C" fn(Id, Sel, Id) -> i8 = std::mem::transmute(objc_msgSend as *const ());
            let send_index: extern "C" fn(Id, Sel, usize) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let send_cstr: extern "C" fn(Id, Sel, *const c_char) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let send_set_usize: extern "C" fn(Id, Sel, usize) = std::mem::transmute(objc_msgSend as *const ());
            let send_set_id: extern "C" fn(Id, Sel, Id) = std::mem::transmute(objc_msgSend as *const ());
            let send_frame: extern "C" fn(Id, Sel, Rect) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let send_add: extern "C" fn(Id, Sel, Id, isize, Id) = std::mem::transmute(objc_msgSend as *const ());
            let send_void: extern "C" fn(Id, Sel) = std::mem::transmute(objc_msgSend as *const ());

            let app = send_id(objc_getClass(c"NSApplication".as_ptr()), sel_registerName(c"sharedApplication".as_ptr()));
            let box_class = objc_getClass(c"NSBox".as_ptr());
            let color_class = objc_getClass(c"NSColor".as_ptr());
            let string_class = objc_getClass(c"NSString".as_ptr());
            let bar_class = objc_getClass(TITLE_BAR_CONTAINER.as_ptr());
            if app.is_null() || box_class.is_null() || color_class.is_null() || string_class.is_null() || bar_class.is_null() {
                return 0;
            }
            let is_kind = sel_registerName(c"isKindOfClass:".as_ptr());
            let windows = send_id(app, sel_registerName(c"windows".as_ptr()));
            if windows.is_null() {
                return 0;
            }
            let (count, at) = (sel_registerName(c"count".as_ptr()), sel_registerName(c"objectAtIndex:".as_ptr()));
            let name = send_cstr(string_class, sel_registerName(c"stringWithUTF8String:".as_ptr()), FILL_ID.as_ptr());
            let mut given = 0;
            for i in 0..send_usize(windows, count) {
                let window = send_index(windows, at, i);
                if window.is_null() {
                    continue;
                }
                let style = send_usize(window, sel_registerName(c"styleMask".as_ptr()));
                if style & STYLE_TITLED == 0 || style & (STYLE_FULL_SCREEN | STYLE_FULL_SIZE_CONTENT) != 0 {
                    continue;
                }
                // An opaque window's title bar already has its background.
                if send_bool(window, sel_registerName(c"isOpaque".as_ptr())) != 0 {
                    continue;
                }
                let content = send_id(window, sel_registerName(c"contentView".as_ptr()));
                let frame_view = if content.is_null() { content } else { send_id(content, sel_registerName(c"superview".as_ptr())) };
                if frame_view.is_null() {
                    continue;
                }
                let frame_views = send_id(frame_view, sel_registerName(c"subviews".as_ptr()));
                let bar = if frame_views.is_null() {
                    frame_views
                } else {
                    (0..send_usize(frame_views, count))
                        .map(|k| send_index(frame_views, at, k))
                        .find(|&v| send_bool_id(v, is_kind, bar_class) != 0)
                        .unwrap_or(std::ptr::null_mut())
                };
                if bar.is_null() {
                    continue;
                }
                let subviews = send_id(bar, sel_registerName(c"subviews".as_ptr()));
                let ident = sel_registerName(c"identifier".as_ptr());
                let is_equal = sel_registerName(c"isEqualToString:".as_ptr());
                let already = !subviews.is_null()
                    && (0..send_usize(subviews, count)).any(|k| {
                        let id = send_id(send_index(subviews, at, k), ident);
                        !id.is_null() && send_bool_id(id, is_equal, name) != 0
                    });
                if already {
                    continue;
                }
                let bounds = rect_of(bar, c"bounds");
                if bounds.w <= 0.0 || bounds.h <= 0.0 {
                    continue;
                }
                let strip = send_frame(send_id(box_class, sel_registerName(c"alloc".as_ptr())), sel_registerName(c"initWithFrame:".as_ptr()), bounds);
                if strip.is_null() {
                    continue;
                }
                send_set_usize(strip, sel_registerName(c"setBoxType:".as_ptr()), BOX_CUSTOM);
                send_set_usize(strip, sel_registerName(c"setBorderType:".as_ptr()), BOX_NO_BORDER);
                send_set_usize(strip, sel_registerName(c"setTitlePosition:".as_ptr()), BOX_NO_TITLE);
                send_set_id(strip, sel_registerName(c"setFillColor:".as_ptr()), send_id(color_class, sel_registerName(c"windowBackgroundColor".as_ptr())));
                send_set_usize(strip, sel_registerName(c"setAutoresizingMask:".as_ptr()), SIZE_WITH_PARENT);
                send_set_id(strip, sel_registerName(c"setIdentifier:".as_ptr()), name);
                send_add(bar, sel_registerName(c"addSubview:positioned:relativeTo:".as_ptr()), strip, WINDOW_BELOW, std::ptr::null_mut());
                // `alloc` gave one reference and the title bar's container took its own.
                send_void(strip, sel_registerName(c"release".as_ptr()));
                given += 1;
            }
            given
        }
    }

    /// Clip `layer` to a circular arc of `radius` points at its four corners:
    /// `cornerRadius` and `masksToBounds`, which make the compositor drop every
    /// pixel of the layer's content outside the arc (and so the window server
    /// drop the blur there).
    pub(super) unsafe fn round_layer(layer: Id, radius: f64) {
        unsafe {
            let send_radius: extern "C" fn(Id, Sel, f64) = std::mem::transmute(objc_msgSend as *const ());
            let send_flag: extern "C" fn(Id, Sel, i8) = std::mem::transmute(objc_msgSend as *const ());
            send_radius(layer, sel_registerName(c"setCornerRadius:".as_ptr()), radius.max(0.0));
            send_flag(layer, sel_registerName(c"setMasksToBounds:".as_ptr()), 1);
        }
    }

    /// The radius and clipping flag of `layer`, as [`round_layer`] set them.
    #[cfg(test)]
    pub(super) unsafe fn layer_rounding(layer: Id) -> (f64, bool) {
        unsafe {
            let get_radius: extern "C" fn(Id, Sel) -> f64 = std::mem::transmute(objc_msgSend as *const ());
            let get_flag: extern "C" fn(Id, Sel) -> i8 = std::mem::transmute(objc_msgSend as *const ());
            (
                get_radius(layer, sel_registerName(c"cornerRadius".as_ptr())),
                get_flag(layer, sel_registerName(c"masksToBounds".as_ptr())) != 0,
            )
        }
    }

    /// A new, empty `CALayer`: what the content view of a window holds, without a window.
    #[cfg(test)]
    pub(super) unsafe fn new_layer() -> Id {
        unsafe {
            let send_id: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let class = objc_getClass(c"CALayer".as_ptr());
            send_id(send_id(class, sel_registerName(c"alloc".as_ptr())), sel_registerName(c"init".as_ptr()))
        }
    }

    pub(super) fn round(frame: (f64, f64, f64, f64), radius: f64) -> bool {
        unsafe {
            let w = window_at(frame);
            if w.is_null() {
                return false;
            }
            let send_id: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let send_flag: extern "C" fn(Id, Sel, i8) = std::mem::transmute(objc_msgSend as *const ());
            let view = send_id(w, sel_registerName(c"contentView".as_ptr()));
            if view.is_null() {
                return false;
            }
            // The renderer makes this view's layer a CAMetalLayer; asking for a
            // layer here changes nothing for a view that already has one.
            send_flag(view, sel_registerName(c"setWantsLayer:".as_ptr()), 1);
            let layer = send_id(view, sel_registerName(c"layer".as_ptr()));
            if layer.is_null() {
                return false;
            }
            round_layer(layer, radius);
            true
        }
    }

    pub(super) fn raise(parent: (f64, f64, f64, f64)) -> bool {
        unsafe {
            let w = window_at(parent);
            if w.is_null() {
                return false;
            }
            // orderFront: brings the window and its child windows forward and
            // leaves the key window as it is.
            let send_obj: extern "C" fn(Id, Sel, Id) = std::mem::transmute(objc_msgSend as *const ());
            send_obj(w, sel_registerName(c"orderFront:".as_ptr()), std::ptr::null_mut());
            true
        }
    }

    pub(super) fn attach(parent: (f64, f64, f64, f64), child: (f64, f64, f64, f64)) -> bool {
        unsafe {
            let send_id: extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let send_usize: extern "C" fn(Id, Sel) -> usize = std::mem::transmute(objc_msgSend as *const ());
            let send_index: extern "C" fn(Id, Sel, usize) -> Id = std::mem::transmute(objc_msgSend as *const ());
            let send_add: extern "C" fn(Id, Sel, Id, isize) = std::mem::transmute(objc_msgSend as *const ());

            let at = sel_registerName(c"objectAtIndex:".as_ptr());
            let count = sel_registerName(c"count".as_ptr());
            let screens = send_id(objc_getClass(c"NSScreen".as_ptr()), sel_registerName(c"screens".as_ptr()));
            if screens.is_null() || send_usize(screens, count) == 0 {
                return false;
            }
            let screen_h = frame_of(send_index(screens, at, 0)).h;
            let app = send_id(objc_getClass(c"NSApplication".as_ptr()), sel_registerName(c"sharedApplication".as_ptr()));
            if app.is_null() {
                return false;
            }
            let windows = send_id(app, sel_registerName(c"windows".as_ptr()));
            if windows.is_null() {
                return false;
            }
            let (mut p, mut c): (Id, Id) = (std::ptr::null_mut(), std::ptr::null_mut());
            for i in 0..send_usize(windows, count) {
                let w = send_index(windows, at, i);
                if w.is_null() {
                    continue;
                }
                let f = frame_of(w);
                let f = (f.x, f.y, f.w, f.h);
                if p.is_null() && same_frame(f, parent, screen_h) {
                    p = w;
                } else if c.is_null() && same_frame(f, child, screen_h) {
                    c = w;
                }
            }
            if p.is_null() || c.is_null() || p == c {
                return false;
            }
            if send_id(c, sel_registerName(c"parentWindow".as_ptr())) == p {
                return true;
            }
            // NSWindowAbove = 1: the child stays above its parent.
            send_add(p, sel_registerName(c"addChildWindow:ordered:".as_ptr()), c, 1);
            true
        }
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use std::ffi::c_void;

    type Hwnd = *mut c_void;
    type Bool = i32;

    #[repr(C)]
    struct Margins {
        left: i32,
        right: i32,
        top: i32,
        bottom: i32,
    }

    #[repr(C)]
    struct BlurBehind {
        flags: u32,
        enable: Bool,
        region: *mut c_void,
        transition_on_maximized: Bool,
    }

    /// `DWMWA_SYSTEMBACKDROP_TYPE` (Windows 11 22H2 and later).
    const SYSTEM_BACKDROP_TYPE: u32 = 38;
    /// `DWMSBT_NONE` / `DWMSBT_TRANSIENTWINDOW` (acrylic).
    const BACKDROP_NONE: u32 = 1;
    const BACKDROP_ACRYLIC: u32 = 3;
    /// `DWM_BB_ENABLE`.
    const BB_ENABLE: u32 = 1;

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(hwnd: Hwnd, attribute: u32, value: *const c_void, size: u32) -> i32;
        fn DwmExtendFrameIntoClientArea(hwnd: Hwnd, margins: *const Margins) -> i32;
        fn DwmEnableBlurBehindWindow(hwnd: Hwnd, blur: *const BlurBehind) -> i32;
    }

    /// `RECT`.
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    /// `MONITORINFO`.
    #[repr(C)]
    #[derive(Default)]
    struct MonitorInfo {
        size: u32,
        monitor: Rect,
        work: Rect,
        flags: u32,
    }

    /// `MONITOR_DEFAULTTONEAREST`.
    const DEFAULT_TO_NEAREST: u32 = 2;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumThreadWindows(
            thread: u32,
            callback: unsafe extern "system" fn(Hwnd, isize) -> Bool,
            param: isize,
        ) -> Bool;
        fn MonitorFromRect(rect: *const Rect, flags: u32) -> *mut c_void;
        fn GetMonitorInfoW(monitor: *mut c_void, info: *mut MonitorInfo) -> Bool;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    unsafe extern "system" fn apply(hwnd: Hwnd, blur: isize) -> Bool {
        let on = blur != 0;
        unsafe {
            // Windows 11: the acrylic system backdrop, shown through the
            // transparent client area once the frame is extended over it.
            let kind = if on { BACKDROP_ACRYLIC } else { BACKDROP_NONE };
            let _ = DwmSetWindowAttribute(
                hwnd,
                SYSTEM_BACKDROP_TYPE,
                &kind as *const u32 as *const c_void,
                std::mem::size_of::<u32>() as u32,
            );
            let extend = if on { -1 } else { 0 };
            let margins = Margins { left: extend, right: extend, top: extend, bottom: extend };
            let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            // Windows 10: the older blur-behind. Harmless where the backdrop
            // above already applies.
            let behind = BlurBehind {
                flags: BB_ENABLE,
                enable: on as Bool,
                region: std::ptr::null_mut(),
                transition_on_maximized: 0,
            };
            let _ = DwmEnableBlurBehindWindow(hwnd, &behind);
        }
        1
    }

    pub(super) fn set_all_windows(blur: bool) {
        unsafe {
            let _ = EnumThreadWindows(GetCurrentThreadId(), apply, blur as isize);
        }
    }

    /// The work area (the monitor less the task bar) of the monitor most of
    /// `window` is on — the one Windows itself says the window is on. Screens
    /// are measured in pixels across the whole desktop, the primary monitor's
    /// top-left at (0, 0), so a monitor left of or above it starts below zero.
    pub(super) fn work_area(window: (f64, f64, f64, f64), scale: f64) -> Option<(f64, f64, f64, f64)> {
        let (left, top, right, bottom) = super::to_pixels(window, scale);
        let rect = Rect { left, top, right, bottom };
        unsafe {
            let monitor = MonitorFromRect(&rect, DEFAULT_TO_NEAREST);
            if monitor.is_null() {
                return None;
            }
            let mut info = MonitorInfo { size: std::mem::size_of::<MonitorInfo>() as u32, ..Default::default() };
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return None;
            }
            let w = info.work;
            super::to_points((w.left, w.top, w.right, w.bottom), scale)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn support_matches_the_platform() {
        assert_eq!(super::supported(), cfg!(any(target_os = "macos", target_os = "windows")));
    }

    /// Cocoa counts y up from the primary screen's bottom; egui counts it down
    /// from the top. A 1000×600 window whose top-left is at (100, 200) on a
    /// 1117-point screen has its Cocoa origin at y = 1117 − 200 − 600 = 317.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_cocoa_frame_is_matched_against_eguis_top_left_one() {
        use super::macos_group::same_frame;
        let egui = (100.0, 200.0, 1000.0, 600.0);
        assert!(same_frame((100.0, 317.0, 1000.0, 600.0), egui, 1117.0));
        assert!(same_frame((101.5, 318.0, 1000.0, 600.0), egui, 1117.0), "within two points");
        assert!(!same_frame((100.0, 200.0, 1000.0, 600.0), egui, 1117.0), "not with y left uncounted");
        assert!(!same_frame((100.0, 317.0, 900.0, 600.0), egui, 1117.0), "another size is another window");
    }

    /// A window on a laptop at 150 % that sits right of a 2560-pixel monitor
    /// is found by its pixels, and the laptop's work area comes back in the
    /// same points as the window: starting where the laptop starts, not at
    /// the primary monitor's corner.
    #[test]
    fn a_frame_goes_to_pixels_and_a_work_area_back_to_points() {
        let window = (2600.0 / 1.5, 40.0 / 1.5, 384.0 / 1.5, 312.0 / 1.5);
        assert_eq!(super::to_pixels(window, 1.5), (2600, 40, 2984, 352));
        let laptop = super::to_points((2560, 0, 4480, 1032), 1.5).unwrap();
        let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert!(near(laptop.0, 2560.0 / 1.5) && near(laptop.1, 0.0), "{laptop:?}");
        assert!(near(laptop.2, 1280.0) && near(laptop.3, 688.0), "{laptop:?}");
        assert_eq!(super::to_points((-1920, 0, 0, 1040), 1.0), Some((-1920.0, 0.0, 1920.0, 1040.0)), "left of the primary");
        assert_eq!(super::to_points((10, 10, 10, 20), 1.0), None, "an empty area is no area");
    }

    /// Off the main thread of an app with no windows, nothing is found and
    /// nothing is attached — the caller keeps placing the window itself.
    #[test]
    fn nothing_is_attached_where_no_window_matches() {
        assert!(!super::attach_child_window((0.0, 0.0, 10.0, 10.0), (20.0, 0.0, 10.0, 10.0)));
    }

    /// Beside a camera the window starts below the menu bar's strip, and only its title bar comes over it; on another
    /// screen the menu bar comes first.
    #[test]
    fn the_menu_bar_counts_only_where_it_is_over_the_window() {
        assert_eq!(super::bars_over(32.0, 33.0, 33.0), 32.0);
        assert_eq!(super::bars_over(32.0, 24.0, 33.0), 32.0, "a strip taller than the menu bar takes nothing off");
        assert_eq!(super::bars_over(28.0, 24.0, 0.0), 52.0);
        assert_eq!(super::full_screen_top((0.0, 0.0, 10.0, 10.0)), None, "no window has this frame");
    }

    /// Nothing is rounded where no window has the frame: the caller asks again
    /// on a later frame, once the window exists.
    #[test]
    fn nothing_is_rounded_where_no_window_matches() {
        assert!(!super::round_window((0.0, 0.0, 10.0, 10.0), 35.0));
    }

    /// With no window (a test binary has no AppKit and no windows) no title bar is given a background, and
    /// asking is harmless. (The windows themselves are checked by `tests/title_bar.rs`, which needs the
    /// main thread.)
    #[test]
    fn no_title_bar_is_filled_where_there_is_no_window() {
        assert_eq!(super::fill_title_bars(), 0);
        assert_eq!(super::fill_title_bars(), 0, "asking again is as harmless");
    }

    /// The layer a window shows is clipped to the arc: its corner radius is the
    /// form's, and it masks to its bounds — the two properties that make the
    /// compositor, and so the window server's blur, stop at the arc. (Seen once, on
    /// the screen, in a stand-alone Metal-backed window with a rectangle painted
    /// over all of it: square blur without the two properties, arc-shaped with
    /// them. A test cannot open a window, so this one checks the properties.)
    #[cfg(target_os = "macos")]
    #[test]
    fn a_layer_is_clipped_to_the_arc_it_is_given() {
        use super::macos_group::{layer_rounding, new_layer, round_layer};
        unsafe {
            let layer = new_layer();
            assert!(!layer.is_null(), "CoreAnimation answers a layer");
            assert_eq!(layer_rounding(layer), (0.0, false), "a new layer is square and lets paint overflow");
            round_layer(layer, 35.0);
            assert_eq!(layer_rounding(layer), (35.0, true));
            round_layer(layer, 29.5);
            assert_eq!(layer_rounding(layer), (29.5, true), "a window resized to another arc follows it");
            round_layer(layer, -3.0);
            assert_eq!(layer_rounding(layer), (0.0, true), "a negative radius is no radius");
        }
    }
}
