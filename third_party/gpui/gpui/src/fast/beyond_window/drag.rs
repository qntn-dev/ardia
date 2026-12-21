//! The preview of the active drag, on a surface of its own that follows the pointer over every
//! screen. Its frame is centred on the pointer and keeps its size, so a move only moves the
//! surface and its content stays put on it.

use crate::{Bounds, ContentMask, GlobalElementId, Point, ScaledPixels, Window, point};

use super::{DeferredBeyond, Entered, Scope, bands};

const REACH_STEP: f32 = 256.;
const SHADOW_ROOM: f32 = 64.;

pub(crate) fn begin_prepaint(window: &mut Window) -> DeferredBeyond {
    let Some(scope) = scope(window) else {
        window.fast_popups.entered.push(Entered::Nothing);
        return DeferredBeyond::default();
    };
    let previous = bands::switch_prepaint_to(window, scope.band);
    window
        .content_mask_stack
        .push(ContentMask { bounds: scope.room });
    let entered = Entered::Prepaint {
        band: scope.band,
        previous,
        deferred: window.next_frame.deferred_draws.len(),
        draw: usize::MAX,
        own: false,
        mask: window.content_mask_stack.len() - 1,
    };
    window.fast_popups.entered.push(entered);
    DeferredBeyond {
        scope: Some(scope),
        ..DeferredBeyond::default()
    }
}

fn scope(window: &mut Window) -> Option<Scope> {
    let room = window.platform_window.popup_host()?.drag_room()?;
    let at = window.mouse_position();
    let path: GlobalElementId =
        window.with_global_id("drag-beyond-window".into(), |id, _| id.clone());
    let band = window
        .fast_popups
        .band((path, 0), None, (at, room), false)?;
    window.fast_popups.popup_mut(band)?.drag = true;
    Some(Scope { band, room })
}

pub(super) fn frame(
    previous: Option<Bounds<ScaledPixels>>,
    painted: Bounds<ScaledPixels>,
    at: Point<ScaledPixels>,
    scale: f32,
) -> Bounds<ScaledPixels> {
    let step = (REACH_STEP * scale).round();
    let reach = |before: ScaledPixels, after: ScaledPixels, kept: Option<ScaledPixels>| {
        let needed = before.0.max(after.0).max(0.) + SHADOW_ROOM * scale;
        let stepped = (needed / step).ceil() * step;
        ScaledPixels(stepped.max(kept.map_or(0., |size| (size.0 / 2.).round())))
    };
    let x = reach(
        at.x - painted.left(),
        painted.right() - at.x,
        previous.map(|frame| frame.size.width),
    );
    let y = reach(
        at.y - painted.top(),
        painted.bottom() - at.y,
        previous.map(|frame| frame.size.height),
    );
    let at = point(at.x.round(), at.y.round());
    Bounds::from_corners(point(at.x - x, at.y - y), point(at.x + x, at.y + y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::size;

    fn painted(x: f32, y: f32, width: f32, height: f32) -> Bounds<ScaledPixels> {
        Bounds::new(
            point(ScaledPixels(x), ScaledPixels(y)),
            size(ScaledPixels(width), ScaledPixels(height)),
        )
    }

    #[test]
    fn a_move_moves_the_surface_and_leaves_its_content_in_place() {
        let mut previous = None;
        let mut offset = None;
        for step in [-900., -3., 0., 4., 700., 5000.] {
            let at = point(ScaledPixels(step), ScaledPixels(40. - step));
            let content = painted(step - 60., 8. - step, 520., 64.);
            let frame = frame(previous, content, at, 2.);
            let here = (content.origin - frame.origin, frame.size);
            assert_eq!(*offset.get_or_insert(here), here);
            previous = Some(frame);
        }
    }

    #[test]
    fn a_preview_that_shrinks_keeps_its_surface() {
        let at = point(ScaledPixels(0.), ScaledPixels(0.));
        let wide = frame(None, painted(-10., -10., 900., 60.), at, 2.);
        assert_eq!(
            frame(Some(wide), painted(-10., -10., 90., 60.), at, 2.),
            wide
        );
    }
}
