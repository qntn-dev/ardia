//! The preview of the active drag over every screen, on AppKit.
//!
//! With separate Spaces for displays a window is shown on one display only, so the preview has a
//! panel on each screen it touches, cut to that screen. The panels are no child windows, which
//! AppKit keeps on their parent's screen, and they never take pointer input: the window the drag
//! started in keeps getting it.

use std::{cell::RefCell, ptr};

use gpui::{Bounds, DevicePixels, ForegroundExecutor, Pixels, Point, Scene, Size};
use objc2::{
    class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool},
    sel,
};
use objc2_foundation::{NSInteger, NSPoint, NSRect, NSUInteger};

use crate::{
    fast::anchored_popup::{Observer, from_cocoa, observe, screen_areas, to_cocoa},
    window::MacWindow,
};

use super::{Panel, create_panel};

const PREVIEW_LEVEL: NSInteger = 101;
const ON_EVERY_SPACE: NSUInteger = 1 << 0 | 1 << 4 | 1 << 6 | 1 << 8;
const HANDOFF_SECONDS: f64 = 0.034;

thread_local! {
    static PREVIEW: RefCell<Option<Preview>> = const { RefCell::new(None) };
}

struct Preview {
    id: u64,
    parent: *mut AnyObject,
    on_screens: Vec<OnScreen>,
    _closing: Observer,
}

struct OnScreen {
    screen: Bounds<Pixels>,
    panel: Panel,
    shown: bool,
}

/// The top left of `window`'s view on the desktop. Asked of the view, as the window around it can
/// be one GPUI was attached to, which holds no state of GPUI's.
pub(crate) fn view_origin(window: &MacWindow) -> Point<Pixels> {
    let (parent, view) = {
        let state = window.0.lock();
        (state.native_window, state.native_view.as_ptr())
    };
    unsafe {
        let bounds: NSRect = msg_send![view, bounds];
        let in_window: NSRect =
            msg_send![view, convertRect: bounds, toView: ptr::null_mut::<AnyObject>()];
        let on_screen: NSRect = msg_send![parent, convertRectToScreen: in_window];
        from_cocoa(on_screen).origin
    }
}

pub(crate) fn screens(window: &MacWindow) -> Vec<Bounds<Pixels>> {
    let parent = window.0.lock().native_window;
    let (areas, _) = unsafe { screen_areas(parent) };
    areas.into_iter().map(|area| area.frame).collect()
}

pub(super) fn room(window: &MacWindow) -> Option<Bounds<Pixels>> {
    let origin = view_origin(window);
    screens(window)
        .into_iter()
        .reduce(|all, frame| all.union(&frame))
        .map(|all| Bounds::new(all.origin - origin, all.size))
}

pub(super) fn present(window: &MacWindow, id: u64, bounds: Bounds<Pixels>, scene: &Scene) {
    let (parent, scale, executor) = {
        let state = window.0.lock();
        (
            state.native_window,
            state.scale_factor(),
            state.foreground_executor.clone(),
        )
    };
    let mut preview = match PREVIEW.take() {
        Some(preview) if preview.id == id && preview.parent == parent => preview,
        other => {
            if let Some(other) = other {
                close(other);
            }
            Preview {
                id,
                parent,
                on_screens: Vec::new(),
                _closing: unsafe {
                    observe("NSWindowWillCloseNotification", parent, move || {
                        hide_for(parent, &executor)
                    })
                },
            }
        }
    };
    let whole = Bounds::new(view_origin(window) + bounds.origin, bounds.size);
    let screens = screens(window);
    for on_screen in &mut preview.on_screens {
        let touches =
            screens.contains(&on_screen.screen) && !whole.intersect(&on_screen.screen).is_empty();
        if !touches && on_screen.shown {
            on_screen.shown = false;
            unsafe {
                let _: () =
                    msg_send![&*on_screen.panel.panel, orderOut: ptr::null_mut::<AnyObject>()];
            }
        }
    }
    for screen in screens {
        let part = whole.intersect(&screen);
        if part.is_empty() {
            continue;
        }
        let index = preview
            .on_screens
            .iter()
            .position(|on_screen| on_screen.screen == screen);
        let index = match index {
            Some(index) => index,
            None => {
                let Some(panel) = (unsafe { preview_panel(window, parent) }) else {
                    continue;
                };
                preview.on_screens.push(OnScreen {
                    screen,
                    panel,
                    shown: false,
                });
                preview.on_screens.len() - 1
            }
        };
        unsafe { draw(&mut preview.on_screens[index], whole, part, scale, scene) };
    }
    PREVIEW.set(Some(preview));
}

pub(super) fn hide(id: u64) {
    if let Some(preview) =
        PREVIEW.with_borrow_mut(|preview| preview.take_if(|preview| preview.id == id))
    {
        close(preview);
    }
}

fn hide_for(parent: *mut AnyObject, executor: &ForegroundExecutor) {
    let closing =
        PREVIEW.with_borrow_mut(|preview| preview.take_if(|preview| preview.parent == parent));
    if let Some(preview) = closing {
        for on_screen in &preview.on_screens {
            unsafe {
                let _: () =
                    msg_send![&*on_screen.panel.panel, orderOut: ptr::null_mut::<AnyObject>()];
            }
        }
        executor.spawn(async move { drop(preview) }).detach();
    }
}

fn close(preview: Preview) {
    for on_screen in &preview.on_screens {
        unsafe {
            let _: () = msg_send![
                &*on_screen.panel.panel,
                performSelector: sel!(close),
                withObject: ptr::null_mut::<AnyObject>(),
                afterDelay: HANDOFF_SECONDS
            ];
        }
    }
}

unsafe fn preview_panel(window: &MacWindow, parent: *mut AnyObject) -> Option<Panel> {
    unsafe {
        let panel = create_panel(&window.0)?;
        let view: Retained<AnyObject> = Retained::retain(panel.view)?;
        let container: Retained<AnyObject> = msg_send![class!(NSView), new];
        let _: () = msg_send![&*container, setWantsLayer: Bool::YES];
        let _: () = msg_send![&*panel.panel, setContentView: &*container];
        let _: () = msg_send![&*container, addSubview: &*view];
        let parent_level: NSInteger = msg_send![parent, level];
        let level = if parent_level < 0 {
            parent_level + 1
        } else {
            PREVIEW_LEVEL.max(parent_level + 1)
        };
        let _: () = msg_send![&*panel.panel, setLevel: level];
        let _: () = msg_send![&*panel.panel, setCollectionBehavior: ON_EVERY_SPACE];
        let _: () = msg_send![&*panel.panel, setAnimationBehavior: 2 as NSInteger];
        Some(panel)
    }
}

unsafe fn draw(
    on_screen: &mut OnScreen,
    whole: Bounds<Pixels>,
    part: Bounds<Pixels>,
    scale: f32,
    scene: &Scene,
) {
    let panel = &mut on_screen.panel;
    unsafe {
        let _: () = msg_send![class!(CATransaction), begin];
        let _: () = msg_send![class!(CATransaction), setDisableActions: Bool::YES];
        if panel.frame.size != whole.size || panel.scale != scale {
            panel.renderer.update_drawable_size(Size {
                width: DevicePixels((whole.size.width.as_f32() * scale).round() as i32),
                height: DevicePixels((whole.size.height.as_f32() * scale).round() as i32),
            });
            let layer = panel.renderer.layer_ptr().cast::<AnyObject>();
            let _: () = msg_send![layer, setContentsScale: scale as f64];
            panel.scale = scale;
        }
        let shown = to_cocoa(part);
        let full = to_cocoa(whole);
        let _: () = msg_send![&*panel.panel, setFrame: shown, display: Bool::NO];
        let inside = NSRect::new(
            NSPoint::new(
                full.origin.x - shown.origin.x,
                full.origin.y - shown.origin.y,
            ),
            full.size,
        );
        let _: () = msg_send![panel.view, setFrame: inside];
        panel.frame = Bounds::new(Point::default(), whole.size);
        panel.renderer.draw(scene);
        let _: () = msg_send![class!(CATransaction), commit];
        if !on_screen.shown {
            on_screen.shown = true;
            let _: () = msg_send![&*panel.panel, orderFrontRegardless];
        }
    }
}
