use super::*;
use crate::primitives::{
    a11y::{Accessible, Role},
    controls::{EmptyDrag, Segmented, StepperButton},
    icons::Icon,
};
use crate::settings::theme_section::ThemeTarget;
use crate::theme_editor::{amount_bar, hex_of, track};
use ardia_theme::profile_theme::{ThemeColor, ThemeMode, ThemeStop, pad_color, stop_lightness};
use gpui::{Bounds, DragMoveEvent, MouseDownEvent, Pixels, Point, canvas};
use std::cell::Cell;
use std::rc::Rc;

const R: f64 = 160. / 380.;
const TWO: &[(&str, &[f64])] = &[
    ("Floating", &[]),
    ("Complementary", &[180.]),
    ("Nearby", &[310.]),
];
const THREE: &[(&str, &[f64])] = &[
    ("Floating", &[]),
    ("Split", &[150., 210.]),
    ("Analogous", &[50., 310.]),
    ("Triadic", &[120., 240.]),
];
const PAGES: &[&[(f64, f64, f64)]] = &[
    &[
        (240.0, 240.0, 90.0),
        (233.0, 157.0, 80.0),
        (236.0, 111.0, 80.0),
        (234.0, 173.0, 70.0),
        (220.0, 187.0, 70.0),
        (225.0, 237.0, 60.0),
        (147.0, 195.0, 60.0),
        (81.0, 84.0, 50.0),
    ],
    &[
        (240.0, 240.0, 90.0),
        (233.0, 157.0, 85.0),
        (236.0, 111.0, 80.0),
        (234.0, 173.0, 70.0),
        (220.0, 187.0, 70.0),
        (225.0, 237.0, 60.0),
        (147.0, 195.0, 60.0),
        (81.0, 84.0, 55.0),
    ],
    &[
        (171.0, 72.0, 10.0),
        (265.0, 79.0, 40.0),
        (301.0, 176.0, 35.0),
        (237.0, 210.0, 30.0),
        (91.0, 228.0, 30.0),
        (67.0, 159.0, 25.0),
        (314.0, 235.0, 20.0),
        (118.0, 215.0, 20.0),
    ],
    &[
        (171.0, 72.0, 10.0),
        (265.0, 79.0, 40.0),
        (301.0, 176.0, 35.0),
        (237.0, 210.0, 30.0),
        (91.0, 228.0, 30.0),
        (67.0, 159.0, 25.0),
        (314.0, 235.0, 20.0),
        (118.0, 215.0, 20.0),
    ],
    &[
        (340.0, 180.0, 0.0),
        (337.5, 180.0, 0.0),
        (315.0, 180.0, 0.0),
        (292.5, 180.0, 0.0),
        (270.0, 180.0, 0.0),
        (247.5, 180.0, 0.0),
        (225.0, 180.0, 0.0),
        (202.5, 180.0, 0.0),
        (180.0, 180.0, 0.0),
    ],
];

pub(super) struct Editor {
    profile: ProfileId,
    target: ThemeTarget,
    dots: Vec<ThemeStop>,
    harmony: usize,
    grey: bool,
    page: usize,
    drag: usize,
    intensity: f64,
    frost: f64,
    mode: ThemeMode,
}
fn polar(x: f64, y: f64) -> (f64, f64) {
    ((y - 0.5).atan2(x - 0.5), (x - 0.5).hypot(y - 0.5).min(R))
}
fn dot(a: f64, r: f64, l: f64, grey: bool) -> ThemeStop {
    let s = 1. - r / R;
    let color = if grey {
        ThemeColor::new(1. - s, 1. - s, 1. - s, 1.)
    } else {
        pad_color(0.5 + 0.5 * s * a.cos(), 0.5 + 0.5 * s * a.sin(), l)
    };
    ThemeStop {
        x: 0.5 + r * a.cos(),
        y: 0.5 + r * a.sin(),
        color,
    }
}
fn patterns(n: usize) -> &'static [(&'static str, &'static [f64])] {
    match n {
        2 => TWO,
        3 => THREE,
        _ => &TWO[..1],
    }
}
fn preset(page: usize, index: usize) -> Vec<ThemeStop> {
    let (x, y, l) = PAGES[page][index];
    let (a, r) = polar(x / 380., y / 380.);
    let offsets: &[f64] = if matches!(page, 1 | 3) {
        &[0., 50., 310.]
    } else {
        &[0.]
    };
    offsets
        .iter()
        .map(|d| dot(a + d.to_radians(), r, l / 100., page == 4))
        .collect()
}
fn infer(dots: &[ThemeStop]) -> usize {
    let Some(first) = dots.first() else { return 0 };
    let (a, r) = polar(first.x, first.y);
    patterns(dots.len())
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, (_, offsets))| {
            offsets.iter().zip(&dots[1..]).all(|(off, d)| {
                let expected = dot(a + off.to_radians(), r, 0.5, false);
                r > 0.001 && (d.x - expected.x).hypot(d.y - expected.y) < 0.001
            })
        })
        .map_or(0, |(i, _)| i)
}
impl Editor {
    pub(super) fn new(target: ThemeTarget) -> Self {
        let theme = target.editing();
        let dots = theme.look.stops;
        let grey = dots
            .iter()
            .all(|d| (d.color.r - d.color.g).abs() + (d.color.g - d.color.b).abs() < 0.0001);
        Self {
            profile: target.profile.clone(),
            target,
            harmony: infer(&dots),
            dots,
            grey,
            page: 0,
            drag: 0,
            intensity: theme.look.intensity,
            frost: 1. - theme.look.translucency,
            mode: theme.mode,
        }
    }
    fn move_dot(&mut self, i: usize, x: f64, y: f64) {
        let (a, r) = polar(x, y);
        let offsets = patterns(self.dots.len())[self.harmony].1;
        let l = self.dots.first().map(stop_lightness).unwrap_or(0.6);
        if self.dots.is_empty() {
            self.grey = false;
            self.dots.push(dot(a, r, l, false));
            return;
        }
        if i >= self.dots.len() {
            return;
        }
        if offsets.is_empty() {
            self.dots[i] = dot(a, r, stop_lightness(&self.dots[i]), self.grey);
            return;
        }
        let origin = a - if i == 0 {
            0.
        } else {
            offsets[i - 1].to_radians()
        };
        for (d, off) in self
            .dots
            .iter_mut()
            .zip(std::iter::once(0.).chain(offsets.iter().copied()))
        {
            *d = dot(origin + off.to_radians(), r, l, self.grey);
        }
    }
    fn add(&mut self) {
        let n = self.dots.len();
        if n >= 3 {
            return;
        }
        let (a, r, l) = self
            .dots
            .first()
            .map(|d| {
                let (a, r) = polar(d.x, d.y);
                (a, r.max(0.14), stop_lightness(d))
            })
            .unwrap_or((0., 0.17, 0.58));
        self.grey = false;
        self.dots
            .push(dot(a + std::f64::consts::TAU / (n + 1) as f64, r, l, false));
        self.harmony = if n == 2 && self.harmony != 0 { 1 } else { 0 };
        if self.harmony != 0 {
            self.move_dot(0, 0.5 + r * a.cos(), 0.5 + r * a.sin())
        }
    }
    fn remove(&mut self, i: usize) {
        if i < self.dots.len() {
            self.dots.remove(i);
            self.harmony = 0;
        }
    }
    fn cycle(&mut self) {
        self.harmony = (self.harmony + 1) % patterns(self.dots.len()).len();
        if self.harmony != 0 {
            let d = self.dots[0];
            self.move_dot(0, d.x, d.y)
        }
    }
    fn save(&self, host: &dyn UiHost) {
        let mut next = self.target.look();
        next.mode = self.mode;
        let look = if self.target.edits_dark() {
            next.dark.as_mut().unwrap_or(&mut next.look)
        } else {
            &mut next.look
        };
        look.stops = self.dots.clone();
        look.intensity = self.intensity;
        look.translucency = 1. - self.frost;
        host.dispatch(Action::UpdateProfile {
            profile: self.profile.clone(),
            patch: ProfilePatch {
                theme: Some((!self.dots.is_empty()).then(|| Arc::new(next))),
                ..Default::default()
            },
        });
    }
}
#[derive(Clone, Copy)]
struct DotDrag;
fn coords(at: Point<Pixels>, b: Bounds<Pixels>) -> (f64, f64) {
    (
        f64::from(f32::from(at.x - b.left()) / f32::from(b.size.width).max(1.)),
        f64::from(f32::from(at.y - b.top()) / f32::from(b.size.height).max(1.)),
    )
}
fn placement(width: f32, height: f32, sidebar: f32) -> (f32, f32) {
    let gap = 12.;
    let padding = 38.;
    let available = width - sidebar - gap * 2. - padding;
    let side = (height - 260.)
        .min(available)
        .clamp(240., 358.)
        .min((width - gap * 2. - padding).max(0.));
    let offset = (sidebar + gap).min(width - side - padding - gap).max(0.);
    (side, offset)
}

impl PeopleLayer {
    fn edit_theme(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Editor)) {
        if let Some(editor) = self.theme.as_mut() {
            edit(editor);
            editor.save(self.host.as_ref());
            cx.notify();
        }
    }
    fn dot_pad(
        &self,
        editor: &Editor,
        side: f32,
        p: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bounds = Rc::new(Cell::new(Bounds::<Pixels>::default()));
        let record = bounds.clone();
        let grid = p.text_secondary.opacity(0.26);
        let hit = move |e: &MouseDownEvent, b: Bounds<Pixels>, editor: &Editor| {
            let (x, y) = coords(e.position, b);
            editor
                .dots
                .iter()
                .position(|d| (d.x - x).hypot(d.y - y) * f64::from(side) < 15.)
        };
        let right = bounds.clone();
        div()
            .id("qube-pad")
            .debug_selector(|| "qube-pad".into())
            .relative()
            .size(px(side))
            .flex_none()
            .rounded(px(12.))
            .bg(p.text.opacity(0.035))
            .child(
                canvas(
                    move |b, _, _| record.set(b),
                    move |b, _, window, _| {
                        let n = (side / 6.) as usize;
                        for i in 0..n {
                            for j in 0..n {
                                let pos = b.origin
                                    + gpui::point(px(3. + i as f32 * 6.), px(3. + j as f32 * 6.));
                                window.paint_quad(gpui::fill(
                                    Bounds::new(pos, gpui::size(px(1.35), px(1.35))),
                                    grid,
                                ));
                            }
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .children(editor.dots.iter().enumerate().map(|(i, d)| {
                let size = if i == 0 { 27. } else { 23. };
                div()
                    .absolute()
                    .left(px(d.x as f32 * side - size / 2.))
                    .top(px(d.y as f32 * side - size / 2.))
                    .size(px(size))
                    .rounded_full()
                    .border(px(2.))
                    .border_color(gpui::white())
                    .bg(hex_of(d.color))
                    .shadow(vec![crate::primitives::controls::shadow(
                        gpui::black().opacity(0.25),
                        2.,
                        5.,
                    )])
            }))
            .when(editor.dots.is_empty(), |el| {
                el.flex()
                    .items_center()
                    .justify_center()
                    .child("Click to Add a Color")
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |layer, e, _, cx| {
                    if let Some(i) = layer
                        .theme
                        .as_ref()
                        .and_then(|editor| hit(e, right.get(), editor))
                    {
                        layer.edit_theme(cx, |v| v.remove(i));
                    }
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |layer, e, _, cx| {
                    let b = bounds.get();
                    if let Some(editor) = layer.theme.as_mut() {
                        if let Some(i) = hit(e, b, editor) {
                            editor.drag = i;
                        } else {
                            let (x, y) = coords(e.position, b);
                            editor.drag = 0;
                            layer.edit_theme(cx, |v| v.move_dot(0, x, y));
                        }
                    }
                    cx.stop_propagation();
                }),
            )
            .on_drag(DotDrag, |_, _, _, cx| cx.new(|_| EmptyDrag))
            .on_drag_move(
                cx.listener(move |layer, e: &DragMoveEvent<DotDrag>, _, cx| {
                    let (x, y) = coords(e.event.position, e.bounds);
                    layer.edit_theme(cx, |v| v.move_dot(v.drag, x, y));
                }),
            )
            .into_any_element()
    }
    fn theme_slider(
        &self,
        name: &'static str,
        value: f64,
        p: &Palette,
        cx: &mut Context<Self>,
        set: fn(&mut Editor, f64),
    ) -> AnyElement {
        let layer = cx.entity().downgrade();
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(div().w(px(66.)).child(name))
            .child(div().flex_1().child(track(
                format!("qube-{name}").into(),
                value as f32,
                None,
                amount_bar(value as f32, p),
                None,
                p,
                Rc::new(move |value, _, _, cx| {
                    let _ = layer.update(cx, |layer, cx| {
                        layer.edit_theme(cx, |editor| set(editor, value))
                    });
                }),
            )))
            .child(
                div()
                    .w(px(38.))
                    .text_right()
                    .text_color(p.text_secondary)
                    .child(format!("{:.0}%", value * 100.)),
            )
            .into_any_element()
    }
    pub(super) fn theme_card(
        &self,
        e: &Editor,
        p: &Palette,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (width, height) = crate::scale::logical_size(window.viewport_size());
        let state = self.host.store().snapshot();
        let id = self.window_id.as_str();
        let sidebar = if state.tab_layout(id) == ardia_state::model::TabLayout::Sidebar {
            state.sidebar_width(Some(width))
        } else {
            0.
        };
        let right = state.sidebar_side(id) == ardia_state::model::SidebarSide::Right;
        let (side, offset) = placement(width, height, sidebar);
        let n = e.dots.len();
        let page = e.page;
        let layer = cx.entity().downgrade();
        let modes = [ThemeMode::Auto, ThemeMode::Light, ThemeMode::Dark];
        let scheme = if e.target.follows_app {
            PushButton::new("qube-appearance", "Enable per-profile appearance", p)
                .on_click(cx.listener(|l, _, _, cx| {
                    l.host.dispatch(Action::UpdateSettings {
                        patch: ardia_state::settings::SettingsPatch::new()
                            .set("spacesFollowAppearance", false),
                        from_sync: false,
                    });
                    if let Some(e) = l.theme.as_mut() {
                        e.target.follows_app = false;
                    }
                    cx.notify();
                }))
                .into_any_element()
        } else {
            Segmented::new(
                "qube-mode",
                modes.iter().position(|m| *m == e.mode).unwrap_or(0),
                p,
            )
            .option("Auto", Some(Icon::HalfCircle))
            .option("Light", Some(Icon::Sun))
            .option("Dark", Some(Icon::Moon))
            .on_select(move |i, _, cx| {
                let _ = layer.update(cx, |l, cx| l.edit_theme(cx, |v| v.mode = modes[i]));
            })
            .into_any_element()
        };
        let title = div()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child("Edit Theme"),
            )
            .child(
                PushButton::new("qube-done", "Done", p)
                    .on_click(cx.listener(|l, _, _, cx| l.close(cx))),
            );
        let controls = div()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .child(
                StepperButton::new("qube-remove", Icon::Minus, "Remove Color", p)
                    .disabled(n == 0)
                    .on_click(cx.listener(|l, _, _, cx| {
                        l.edit_theme(cx, |e| e.remove(e.dots.len().saturating_sub(1)))
                    })),
            )
            .child(
                div()
                    .id("qube-harmony")
                    .debug_selector(|| "qube-harmony".into())
                    .w(px(128.))
                    .py(px(5.))
                    .rounded_full()
                    .bg(p.text.opacity(0.07))
                    .text_center()
                    .cursor_pointer()
                    .child(patterns(n)[e.harmony].0)
                    .on_click(cx.listener(|l, _, _, cx| l.edit_theme(cx, Editor::cycle))),
            )
            .child(
                StepperButton::new("qube-add", Icon::Plus, "Add Color", p)
                    .disabled(n >= 3)
                    .on_click(cx.listener(|l, _, _, cx| l.edit_theme(cx, Editor::add))),
            );
        let swatches =
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    StepperButton::new("qube-prev", Icon::ChevronLeft, "Previous Presets", p)
                        .on_click(cx.listener(|l, _, _, cx| {
                            if let Some(v) = l.theme.as_mut() {
                                v.page = (v.page + 4) % 5;
                                cx.notify();
                            }
                        })),
                )
                .children((0..PAGES[page].len()).map(|i| {
                    let dots = preset(page, i);
                    let name = format!("qube-preset-{page}-{i}");
                    let selected = e.dots == dots;
                    div()
                        .id(SharedString::from(name.clone()))
                        .debug_selector(move || name.clone())
                        .a11y(Role::Button, format!("Theme preset {}", page * 8 + i + 1))
                        .cursor_pointer()
                        .size(px(((side - 65.) / 9.).clamp(14., 26.)))
                        .flex()
                        .rounded_full()
                        .overflow_hidden()
                        .border(px(if selected { 2. } else { 1. }))
                        .border_color(if selected { p.accent } else { p.panel_border })
                        .children(
                            dots.iter()
                                .map(|d| div().flex_1().h_full().bg(hex_of(d.color))),
                        )
                        .on_click(cx.listener(move |l, _, _, cx| {
                            l.edit_theme(cx, |e| {
                                e.dots = preset(page, i);
                                e.harmony = infer(&e.dots);
                                e.grey = page == 4;
                            })
                        }))
                }))
                .child(
                    StepperButton::new("qube-next", Icon::ChevronRight, "Next Presets", p)
                        .on_click(cx.listener(|l, _, _, cx| {
                            if let Some(v) = l.theme.as_mut() {
                                v.page = (v.page + 1) % 5;
                                cx.notify();
                            }
                        })),
                );
        let panel = crate::primitives::sheets::panel_surface(
            p,
            radius::sheet(),
            crate::primitives::tokens::shadow::DIALOG,
        )
        .id("qube-sheet")
        .debug_selector(|| "qube-sheet".into())
        .w(px(side + 38.))
        .max_h(gpui::relative(0.96))
        .overflow_y_scroll()
        .p(px(18.))
        .text_color(p.text)
        .text_size(px(13.))
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(title)
                .child(self.dot_pad(e, side, p, cx))
                .child(controls)
                .child(swatches)
                .child(self.theme_slider("Intensity", e.intensity, p, cx, |v, x| v.intensity = x))
                .child(self.theme_slider("Frost", e.frost, p, cx, |v, x| v.frost = x))
                .child(div().flex().justify_center().child(scheme)),
        );
        let owner = cx.entity().downgrade();
        div()
            .id("qube-editor")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .when(right, |d| d.justify_end().pr(px(offset)))
            .when(!right, |d| d.justify_start().pl(px(offset)))
            .occlude()
            .child(crate::content::web_slot::page_cover())
            .on_click(cx.listener(|l, _, _, cx| l.close(cx)))
            .child(
                crate::primitives::sheets::SheetFocus::new("qube-focus", panel).on_dismiss(
                    move |_, cx| {
                        let _ = owner.update(cx, |l, cx| l.close(cx));
                    },
                ),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn theme_card_fits_narrow_windows_and_tracks_the_sidebar() {
        for width in [320., 460., 650., 900., 1360.] {
            for sidebar in [190., 215., 345.] {
                let (side, offset) = placement(width, 740., sidebar);
                assert!(offset >= 12. && offset + side + 38. <= width - 12.);
                if width >= sidebar + 302. {
                    assert_eq!(offset, sidebar + 12.);
                }
            }
        }
    }

    #[test]
    fn qube_swatches_restore_their_harmony() {
        assert_eq!(PAGES.iter().map(|p| p.len()).sum::<usize>(), 41);
        for (page, items) in PAGES.iter().enumerate() {
            for i in 0..items.len() {
                let dots = preset(page, i);
                assert_eq!(infer(&dots), if page == 1 || page == 3 { 2 } else { 0 });
                assert!(
                    dots.iter()
                        .all(|d| (d.x - 0.5).hypot(d.y - 0.5) <= R + 1e-8)
                );
            }
        }
    }
}
