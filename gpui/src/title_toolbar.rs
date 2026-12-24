//! Native workspace controls reuse the production 1.5 outline glyphs.
use super::*;
use wanderer_gpui::crumb_suffix::{self, CrumbSuffix, CurrentCrumb};
use wanderer_gpui::panes::ActiveFolderOrigin;

const CRUMB_MARK_WIDTH: f32 = 10.;
const PATH_ICON_MIN_WIDTH: f32 = 900.;
const CURRENT_WEIGHT: gpui::FontWeight = gpui::FontWeight::SEMIBOLD;

pub(super) fn indexed_search_label() -> &'static str {
    if cfg!(target_os = "linux") {
        "Search indexed files"
    } else {
        "Search this PC"
    }
}

#[derive(Clone, Copy)]
pub(super) enum Glyph {
    Back,
    Forward,
    Parent,
    Close,
    Folder,
    Home,
    Documents,
    Downloads,
    Pin,
    Places,
    Details,
    Search,
    #[cfg(target_os = "linux")]
    Terminal,
    Settings,
}

impl Glyph {
    pub(super) fn icon(self, color: u32) -> gpui::Svg {
        let data: &[u8] = match self {
            Self::Back => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="m14.5 5-7 7 7 7"/></svg>"#,
            Self::Forward => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="m9.5 5 7 7-7 7"/></svg>"#,
            Self::Parent => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="m6 15 6-6 6 6"/></svg>"#,
            Self::Close => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M5 5 19 19M19 5 5 19"/></svg>"#,
            Self::Folder => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 7.5A2.5 2.5 0 0 1 5 5h4.1l2.1 2H19a2.5 2.5 0 0 1 2.5 2.5v9A2.5 2.5 0 0 1 19 21H5a2.5 2.5 0 0 1-2.5-2.5z"/></svg>"#,
            Self::Home => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="m2.5 11 9.5-8 9.5 8M5 9v12h14V9M10 21v-7h4v7"/></svg>"#,
            Self::Documents => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M7 3h8l4 4v13a1 1 0 0 1-1 1H7a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2Z"/><path d="M15 3v5h4M9 13h6M9 17h6"/></svg>"#,
            Self::Downloads => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3v12m-5-5 5 5 5-5M4 18v3h16v-3"/></svg>"#,
            Self::Pin => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="m8 3 8 0-1 5 3 3v2H6v-2l3-3-1-5ZM12 13v8"/></svg>"#,
            Self::Places => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="3" width="19" height="18" rx="2.5"/><path d="M8.5 3v18"/></svg>"#,
            Self::Details => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="9"/><path d="M12 11v5M12 8h.01" stroke-width="2.6"/></svg>"#,
            Self::Search => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><circle cx="10.8" cy="10.8" r="6.6"/><path d="m16 16 5 5"/></svg>"#,
            #[cfg(target_os = "linux")]
            Self::Terminal => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><rect x="2.5" y="4" width="19" height="16" rx="2.5"/><path d="m6.5 9 3 3-3 3M12 16h5"/></svg>"#,
            Self::Settings => br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M8.4,5.76 10.26,5.01 10.33,2.55 13.67,2.55 13.74,5.01 15.6,5.76 17.18,7 19.35,5.83 21.02,8.72 18.92,10.02 19.2,12 18.92,13.98 21.02,15.28 19.35,18.17 17.18,17 15.6,18.24 13.74,18.99 13.67,21.45 10.33,21.45 10.26,18.99 8.4,18.24 6.82,17 4.65,18.17 2.98,15.28 5.08,13.98 4.8,12 5.08,10.02 2.98,8.72 4.65,5.83 6.82,7Z"/><circle cx="12" cy="12" r="2.65"/></svg>"#,
        };
        svg()
            .data(data)
            .size(px(16.))
            .flex_shrink_0()
            .text_color(rgb(color))
    }
}

pub(super) fn control(
    cx: &App,
    id: impl Into<gpui::ElementId>,
    label: &'static str,
    glyph: Glyph,
    emphasized: bool,
    compact: bool,
) -> Stateful<Div> {
    let palette = workspace_palette::get(cx);
    div()
        .id(id)
        .h(px(30.))
        .px_2()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap_1p5()
        .rounded_md()
        .cursor_pointer()
        .role(gpui::Role::Button)
        .aria_label(label)
        .when(emphasized, |style| {
            style
                .border_1()
                .border_color(rgb(palette.control_border))
                .bg(rgb(palette.control))
        })
        .hover(|style| style.bg(rgb(palette.control_hover)))
        .when(compact, |style| style.w(px(COMPACT_EDGE)).px_0().gap_0())
        .child(glyph.icon(if emphasized { palette.symbol } else { palette.muted }))
        .when(!compact, |style| style.child(label))
}

const RGB_CHANNELS: [u32; 3] = [16, 8, 0];

pub(super) fn mix_srgb(base: u32, extra: u32, percent: u32) -> u32 {
    RGB_CHANNELS.into_iter().fold(0, |acc, shift| {
        let a = (base >> shift) & 255;
        let b = (extra >> shift) & 255;
        acc | (((a * (100 - percent) + b * percent + 50) / 100) << shift)
    })
}

fn readable_stops(
    palette: wanderer_gpui::theme_palette::Palette,
    first: u32,
    last: u32,
    luminance_margin: f64,
) -> Option<(u32, u32)> {
    if first == last {
        return None;
    }
    // Each interpolated sRGB channel stays within its endpoint range.
    // The envelope bounds luminance even for a custom palette whose
    // channels travel in different directions.
    let envelope = RGB_CHANNELS.into_iter().fold(0, |acc, shift| {
        let a = (first >> shift) & 255;
        let b = (last >> shift) & 255;
        acc | ((if palette.dark { a.max(b) } else { a.min(b) }) << shift)
    });
    let luminance = |color: u32| {
        let component = |shift| {
            let c = f64::from((color >> shift) & 255_u32) / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * component(16) + 0.7152 * component(8) + 0.0722 * component(0)
    };
    let adjustment = if palette.dark {
        luminance_margin
    } else {
        -luminance_margin
    };
    let background = (luminance(envelope) + adjustment).clamp(0., 1.) + 0.05;
    let readable = |fg, threshold| {
        let foreground = luminance(fg) + 0.05;
        let ratio = if palette.dark {
            foreground / background
        } else {
            background / foreground
        };
        ratio >= threshold
    };
    (readable(palette.ink, 4.5)
        && readable(palette.muted, 4.5)
        && readable(palette.focus, 3.)
        && readable(palette.symbol, 3.))
    .then_some((first, last))
}

fn navigation_stops(palette: wanderer_gpui::theme_palette::Palette) -> Option<(u32, u32)> {
    readable_stops(
        palette,
        mix_srgb(palette.toolbar, palette.canvas, 19),
        mix_srgb(palette.backdrop, palette.canvas, 7),
        0.,
    )
}

fn title_stops(palette: wanderer_gpui::theme_palette::Palette) -> Option<(u32, u32)> {
    readable_stops(
        palette,
        mix_srgb(palette.toolbar, palette.accent, 5),
        palette.toolbar,
        // Leave extra headroom beyond the ideal sRGB stops for GPUI's
        // gradient dithering, compositing and display-byte quantization.
        4. / 255.,
    )
}

pub(super) fn title_background(palette: wanderer_gpui::theme_palette::Palette) -> gpui::Background {
    title_stops(palette).map_or_else(
        || gpui::solid_background(rgb(palette.toolbar)),
        |(first, last)| {
            // Carry the 1.5 leading accent into the client rail: fade to
            // the base by 72% of its width, with no geometry or overlay.
            gpui::linear_gradient(
                90.,
                gpui::linear_color_stop(rgb(first), 0.),
                gpui::linear_color_stop(rgb(last), 0.72),
            )
        },
    )
}

pub(super) fn navigation_background(
    palette: wanderer_gpui::theme_palette::Palette,
) -> gpui::Background {
    navigation_stops(palette).map_or_else(
        || gpui::solid_background(rgb(palette.toolbar)),
        |(top, bottom)| {
            gpui::linear_gradient(
                180.,
                gpui::linear_color_stop(rgb(top), 0.),
                gpui::linear_color_stop(rgb(bottom), 1.),
            )
        },
    )
}

/// Move a single pair only with a current, intrusion-free budget.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Placement {
    #[default]
    Title,
    NavigationCompact,
    NavigationLabelled,
}

fn placement(host: f32, occupied: f32, compact: f32, labelled: f32) -> Placement {
    if [host, occupied, compact, labelled]
        .into_iter()
        .any(|v| !v.is_finite() || v < 0.)
        || compact > labelled
    {
        return Placement::Title;
    }
    let free = host - occupied;
    // Allow a little spare room for rounding at fractional scale.
    if free >= labelled + 8. {
        Placement::NavigationLabelled
    } else if free >= compact + 8. {
        Placement::NavigationCompact
    } else {
        Placement::Title
    }
}

pub(super) struct NavItem {
    label: SharedString,
    pub(super) control: Stateful<Div>,
    current: Option<(gpui::ElementId, SharedString)>,
    fixed_icon: bool,
    leading_icon: bool,
    ancestor_mark: bool,
}

pub(super) fn nav_item(
    cx: &App,
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    build: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> NavItem {
    let label = label.into();
    let control = build(button(cx, id, label.clone()));
    NavItem {
        label,
        control,
        current: None,
        fixed_icon: false,
        leading_icon: false,
        ancestor_mark: false,
    }
}

pub(super) fn nav_ancestor(
    cx: &App,
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    build: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> NavItem {
    let mut item = nav_item(cx, id, label, build);
    let muted = workspace_palette::get(cx).muted;
    item.control = item.control.gap_1().child(
        Glyph::Forward
            .icon(muted)
            .size(px(CRUMB_MARK_WIDTH))
            .opacity(0.72),
    );
    item.ancestor_mark = true;
    item
}

pub(super) fn nav_label(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    accessible: impl Into<SharedString>,
    is_current: bool,
) -> NavItem {
    let label = label.into();
    let id = id.into();
    let accessible = accessible.into();
    let control = super::button_body(id.clone(), label.clone())
        .role(gpui::Role::Label)
        .aria_label(accessible.clone())
        .cursor_default()
        .when(is_current, |label| label.font_weight(CURRENT_WEIGHT));
    NavItem {
        label,
        control,
        current: is_current.then_some((id, accessible)),
        fixed_icon: false,
        leading_icon: false,
        ancestor_mark: false,
    }
}

fn dock_visibility_item(
    dock: Dock,
    requested: bool,
    rendered: bool,
    cx: &Context<Browser>,
) -> NavItem {
    let (id, name, glyph) = match dock {
        Dock::Places => ("toggle-places-dock", "Places", Glyph::Places),
        Dock::Details => ("toggle-details-dock", "Details", Glyph::Details),
    };
    let palette = workspace_palette::get(cx);
    let label = if rendered {
        format!("Hide {name}")
    } else if requested {
        format!("{name} is set to show when there is room; turn off {name}")
    } else {
        format!("Show {name}")
    };
    let control = control(cx, id, name, glyph, false, true)
        .aria_label(label.clone())
        .aria_toggled(if requested {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
        .when(rendered, |button| button.bg(rgb(palette.accent_soft)))
        .on_click(cx.listener(move |browser, event, window, cx| {
            if let gpui::ClickEvent::Mouse(event) = event
                && (event.down.button != gpui::MouseButton::Left
                    || event.up.button != gpui::MouseButton::Left)
            {
                return;
            }
            browser.toggle_dock_visibility(dock, window, cx);
        }));
    NavItem {
        label: label.into(),
        control,
        current: None,
        fixed_icon: true,
        leading_icon: false,
        ancestor_mark: false,
    }
}

fn history_item(
    id: &'static str,
    label: &'static str,
    glyph: Glyph,
    intent: Intent,
    origin: Option<ActiveFolderOrigin>,
    cx: &Context<Browser>,
) -> NavItem {
    let label = SharedString::from(label);
    let palette = workspace_palette::get(cx);
    let enabled = origin.is_some();
    let control = div()
        .id(id)
        .w(px(COMPACT_EDGE))
        .h(px(30.))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_md()
        .child(
            glyph
                .icon(palette.muted)
                .opacity(if enabled { 1. } else { 0.45 }),
        )
        .when_else(
            enabled,
            |button| {
                button
                    .role(gpui::Role::Button)
                    .aria_label(label.clone())
                    .cursor_pointer()
                    .hover(|style| style.bg(rgb(palette.control_hover)))
            },
            |label_el| {
                label_el
                    .role(gpui::Role::Label)
                    .aria_label(format!("{label} unavailable"))
            },
        )
        .when_some(origin, |button, origin| {
            button.on_click(cx.listener(move |this, event, _, cx| {
                if let gpui::ClickEvent::Mouse(event) = event
                    && (event.down.button != gpui::MouseButton::Left
                        || event.up.button != gpui::MouseButton::Left)
                {
                    return;
                }
                if this.state.is_active_folder_current(&origin) && !this.workspace_modal_open() {
                    this.move_in_history(intent, cx);
                }
            }))
        });
    NavItem {
        label,
        control,
        current: None,
        fixed_icon: true,
        leading_icon: false,
        ancestor_mark: false,
    }
}

impl NavItem {
    pub(super) fn control(self, moved: bool) -> Stateful<Div> {
        // The shape budget is for unwrapped labels; restore the previous
        // native flex layout unchanged in the title/overflow case.
        self.control
            .when(moved, |control| control.flex_shrink_0().whitespace_nowrap())
    }
}

/// Only used for actual overflow. The legacy rail keeps the original children,
/// and a compact ancestor reuses its original checked action and element ID.
pub(super) fn nav_track(
    crumbs: Vec<NavItem>,
    path: Option<NavItem>,
    suffix: CrumbSuffix,
) -> Div {
    let Some((current, ancestors)) = crumbs.split_last() else {
        return div().flex_1().children(path.map(|item| item.control(true)));
    };
    if current.current.is_none()
        || suffix.ancestors.end != ancestors.len()
        || suffix.ancestors.start > suffix.ancestors.end
    {
        return div()
            .flex_1()
            .children(crumbs.into_iter().map(|item| item.control(false)))
            .children(path.map(|item| item.control(true)));
    }
    let start = suffix.ancestors.start;
    let count = ancestors.len() - start;
    let mut items = crumbs.into_iter().skip(start);
    let mut track = div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap_1()
        .overflow_hidden()
        .children(items.by_ref().take(count).map(|item| item.control(true)));
    let current = items.next().expect("validated final crumb");
    match suffix.current {
        CurrentCrumb::Full => track = track.child(current.control(true)),
        CurrentCrumb::Ellipsized { width } => {
            let (id, accessible) = current.current.expect("validated current crumb");
            track = track.child(
                div()
                    .id(id)
                    .h(px(30.))
                    .w(px(width))
                    .min_w_0()
                    .max_w_full()
                    .px_2()
                    .flex()
                    .items_center()
                    .cursor_default()
                    .role(gpui::Role::Label)
                    .aria_label(accessible)
                    .font_weight(CURRENT_WEIGHT)
                    .child(div().w_full().min_w_0().truncate().child(current.label)),
            );
        }
        CurrentCrumb::Hidden => {}
    }
    track.children(path.map(|item| item.control(true)))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct MeasuredRail {
    pub placement: Placement,
    pub suffix: Option<CrumbSuffix>,
}

#[derive(Clone, Eq, PartialEq)]
enum Footprint {
    FixedIcon,
    Text(SharedString),
    IconText(SharedString),
    Ancestor(SharedString),
    Current(SharedString),
}

impl Footprint {
    fn text(&self) -> Option<&SharedString> {
        match self {
            Self::FixedIcon => None,
            Self::Text(label) | Self::IconText(label) | Self::Ancestor(label) | Self::Current(label) => Some(label),
        }
    }
}

#[derive(Clone, Eq, PartialEq)]
pub(super) struct RailKey {
    viewport: gpui::Pixels,
    rem: gpui::Pixels,
    scale: u32,
    labels: Vec<Footprint>,
    crumb_start: usize,
    crumb_end: usize,
    crumb_scope: Option<ActiveFolderOrigin>,
}

pub(super) fn rail_key(
    window: &Window,
    leading: &[NavItem],
    trailing: &[NavItem],
    crumbs: std::ops::Range<usize>,
    scope: Option<ActiveFolderOrigin>,
) -> RailKey {
    RailKey {
        viewport: window.viewport_size().width,
        rem: window.rem_size(),
        scale: window.scale_factor().to_bits(),
        crumb_start: crumbs.start,
        crumb_end: crumbs.end,
        crumb_scope: scope.filter(|_| {
            leading
                .get(crumbs)
                .and_then(|track| track.last())
                .is_some_and(|item| item.current.is_some())
        }),
        labels: leading
            .iter()
            .chain(trailing)
            .map(|item| {
                if item.fixed_icon {
                    Footprint::FixedIcon
                } else if item.leading_icon {
                    Footprint::IconText(item.label.clone())
                } else if item.current.is_some() {
                    Footprint::Current(item.label.clone())
                } else if item.ancestor_mark {
                    Footprint::Ancestor(item.label.clone())
                } else {
                    Footprint::Text(item.label.clone())
                }
            })
            .collect(),
    }
}

#[derive(Default)]
pub(super) struct DesktopRail {
    measured: Option<(RailKey, MeasuredRail)>,
    requested: Option<RailKey>,
}

impl DesktopRail {
    pub(super) fn current(&self, key: &RailKey, frozen: bool) -> MeasuredRail {
        let Some((previous, plan)) = self.measured.as_ref() else {
            return MeasuredRail::default();
        };
        // Preserve legacy placement when only a same-label folder changes.
        // Compact crumbs additionally require the exact same folder scope.
        let same_geometry = (key.viewport == previous.viewport
            || (frozen && key.viewport >= previous.viewport))
            && key.rem == previous.rem
            && key.scale == previous.scale
            && key.labels == previous.labels;
        if !same_geometry {
            return MeasuredRail::default();
        }
        let same_crumbs = key.crumb_start == previous.crumb_start
            && key.crumb_end == previous.crumb_end
            && key.crumb_scope == previous.crumb_scope;
        MeasuredRail {
            placement: plan.placement,
            suffix: if same_crumbs {
                plan.suffix.clone()
            } else {
                None
            },
        }
    }

    pub(super) fn request(&mut self, key: &RailKey) {
        self.requested = Some(key.clone());
    }

    pub(super) fn needs_measurement(&self, key: &RailKey) -> bool {
        self.measured
            .as_ref()
            .is_none_or(|(previous, _)| previous != key)
    }
}

pub(super) fn measure_rail(key: RailKey, cx: &Context<Browser>) -> impl IntoElement + use<> {
    let browser = cx.entity().downgrade();
    gpui::canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let host = f32::from(bounds.size.width);
            let decision = measured_rail(host, &key, window);
            let browser = browser.clone();
            let key = key.clone();
            window.on_next_frame(move |window, cx| {
                let _ = browser.update(cx, |this, cx| {
                    // Do not consume a previous-paint sample after a resize
                    // or while an interaction owns these controls.
                    if this.desktop_rail_frozen()
                        || key.viewport != window.viewport_size().width
                        || key.rem != window.rem_size()
                        || key.scale != window.scale_factor().to_bits()
                        || this.desktop_rail.requested.as_ref() != Some(&key)
                        || this
                            .desktop_rail
                            .measured
                            .as_ref()
                            .is_some_and(|(k, plan)| k == &key && plan == &decision)
                    {
                        return;
                    }
                    this.desktop_rail.measured = Some((key, decision));
                    cx.notify();
                });
            });
        },
    )
    .absolute()
    .inset_0()
}

fn measured_rail(host: f32, key: &RailKey, window: &Window) -> MeasuredRail {
    // Path labels are bounded; on a very deep path keep the existing rail.
    if key.labels.len() > 128
        || key
            .labels
            .iter()
            .filter_map(Footprint::text)
            .map(|s| s.len())
            .sum::<usize>()
            > 16_384
        || key
            .labels
            .iter()
            .filter_map(Footprint::text)
            .any(|label| label.chars().any(char::is_control))
    {
        return MeasuredRail::default();
    }
    let rem = f32::from(window.rem_size());
    let style = window.text_style();
    let shape_width = |label: SharedString, emphasis: bool| {
        let mut font = style.font();
        if emphasis {
            font.weight = CURRENT_WEIGHT;
        }
        let run = gpui::TextRun {
            len: label.len(),
            font,
            color: style.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        f32::from(
            window
                .text_system()
                .shape_line(
                    label,
                    style.font_size.to_pixels(window.rem_size()),
                    &[run],
                    None,
                )
                .width,
        )
        .ceil()
    };
    let gap = 0.25 * rem; // Existing GPUI gap_1.
    let insets = 1.5 * rem; // Existing GPUI px_3, both edges.
    let button_padding = rem; // Existing button() px_2, both edges.
    let labels: Vec<f32> = key
        .labels
        .iter()
        .map(|item| match item {
            Footprint::FixedIcon => COMPACT_EDGE,
            Footprint::Text(label) => shape_width(label.clone(), false) + button_padding,
            Footprint::IconText(label) => {
                shape_width(label.clone(), false) + button_padding + 16. + 0.375 * rem
            }
            Footprint::Ancestor(label) => {
                shape_width(label.clone(), false) + button_padding + gap + CRUMB_MARK_WIDTH
            }
            Footprint::Current(label) => shape_width(label.clone(), true) + button_padding,
        })
        .collect();
    // One zero-min flex spacer is present even in the existing row. Include
    // its gap, the pair's outer gap, and the pair's internal gap.
    let occupied = labels.iter().sum::<f32>() + insets + key.labels.len() as f32 * gap;
    let compact = 2. * COMPACT_EDGE + 2. * gap;
    let full_search =
        shape_width(indexed_search_label().into(), false) + button_padding + 16. + 0.375 * rem + 2.;
    let labelled = full_search.max(COMPACT_EDGE) + COMPACT_EDGE + 2. * gap;
    let placement = placement(host, occupied, compact, labelled);
    let pair = match placement {
        Placement::Title => 0.,
        Placement::NavigationCompact => compact,
        Placement::NavigationLabelled => labelled,
    };
    let suffix = if key.crumb_scope.is_some() && occupied + pair > host {
        compact_track(
            host,
            &labels,
            key.crumb_start..key.crumb_end,
            insets,
            gap,
            pair,
            shape_width("…".into(), true) + button_padding,
        )
    } else {
        None
    };
    MeasuredRail { placement, suffix }
}

fn compact_track(
    host: f32,
    labels: &[f32],
    crumbs: std::ops::Range<usize>,
    insets: f32,
    gap: f32,
    pair: f32,
    ellipsis: f32,
) -> Option<CrumbSuffix> {
    let (current, ancestors) = labels.get(crumbs.clone())?.split_last()?;
    // One flexible track takes the former spacer's spot. The planner
    // charges internal crumb gaps, so reserve only non-crumb controls here.
    // Leave two logical px for border/text rounding at a fractional scale.
    let bank = labels[..crumbs.start]
        .iter()
        .chain(&labels[crumbs.end..])
        .sum::<f32>()
        + insets
        + (labels.len() - crumbs.len()) as f32 * gap
        + pair
        + 2.;
    let suffix = crumb_suffix::plan(host - bank, *current, ancestors, gap, ellipsis)?;
    (suffix.ancestors.start != 0 || suffix.current != CurrentCrumb::Full).then_some(suffix)
}

const COMPACT_EDGE: f32 = 34.;

pub(super) fn desktop_actions(place: Placement, cx: &Context<Browser>) -> Div {
    let labelled = place == Placement::NavigationLabelled;
    let search = control(
        cx,
        "system-search",
        indexed_search_label(),
        Glyph::Search,
        true,
        !labelled,
    )
    .on_click(cx.listener(|this, _, window, cx| this.open_indexed_search_dialog(window, cx)));
    let settings = control(cx, "settings", "Settings", Glyph::Settings, false, true)
        .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)));
    div()
        .flex()
        .gap_1()
        .items_center()
        .flex_shrink_0()
        .child(search)
        .child(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_blend_matches_1_5_and_protects_rail_contrast() {
        use wanderer_gpui::theme_palette::ThemeChoice;
        let obsidian = ThemeChoice::Obsidian.preset(true).unwrap();
        assert_eq!(navigation_stops(obsidian), Some((0x0f1012, 0x050506)));
        let mut dark = obsidian;
        dark.backdrop = 0xeeeeee;
        assert_eq!(navigation_stops(dark), None);
        let custom = wanderer_gpui::theme_palette::CustomColors::parse(
            "#0a975c", "#ed1e77", "#486777", "#0fc967",
        )
        .unwrap()
        .derive()
        .palette;
        assert_eq!(navigation_stops(custom), None);
        let mut light = ThemeChoice::Light.preset(false).unwrap();
        assert_eq!(navigation_stops(light), Some((0xf9fafc, 0xe9ebf1)));
        light.backdrop = 0x353535;
        assert_eq!(navigation_stops(light), None);
        dark = obsidian;
        dark.canvas = dark.toolbar;
        dark.backdrop = dark.toolbar;
        assert_eq!(navigation_stops(dark), None);
    }

    #[test]
    fn title_wash_is_five_percent_accent_and_falls_back_to_unchanged_solid() {
        use wanderer_gpui::theme_palette::{CustomColors, ThemeChoice};

        let dark = ThemeChoice::Obsidian.preset(true).unwrap();
        let light = ThemeChoice::Light.preset(false).unwrap();
        assert_eq!(title_stops(dark), Some((0x17191f, 0x101114)));
        assert_eq!(title_stops(light), Some((0xeff1f6, 0xf8f9fb)));
        assert_eq!(
            title_background(dark),
            gpui::linear_gradient(
                90.,
                gpui::linear_color_stop(rgb(0x17191f), 0.),
                gpui::linear_color_stop(rgb(0x101114), 0.72),
            )
        );
        assert_ne!(
            title_background(light),
            gpui::solid_background(rgb(light.toolbar))
        );

        let mut equal = dark;
        equal.accent = dark.toolbar;
        assert_eq!(title_stops(equal), None);
        assert_eq!(
            title_background(equal),
            gpui::solid_background(rgb(dark.toolbar))
        );

        let mut unsafe_dark = dark;
        unsafe_dark.muted = 0x252525;
        let mut unsafe_light = light;
        unsafe_light.focus = 0xdcdcdc;
        let mut custom = CustomColors::parse("#0a975c", "#ed1e77", "#486777", "#0fc967")
            .unwrap()
            .derive()
            .palette;
        custom.symbol = custom.toolbar;
        for failed in [unsafe_dark, unsafe_light, custom] {
            assert_eq!(title_stops(failed), None);
            assert_eq!(
                title_background(failed),
                gpui::solid_background(rgb(failed.toolbar))
            );
        }
    }

    #[test]
    fn title_contrast_headroom_can_reject_ideal_stops_on_the_boundary() {
        let mut dark = wanderer_gpui::theme_palette::ThemeChoice::Obsidian
            .preset(true)
            .unwrap();
        dark.muted = 0x848484;
        let first = mix_srgb(dark.toolbar, dark.accent, 5);
        assert!(readable_stops(dark, first, dark.toolbar, 0.).is_some());
        assert_eq!(title_stops(dark), None);
    }

    #[test]
    fn pair_fits_exactly_or_leaves_all_existing_commands_in_place() {
        assert_eq!(
            placement(800., 618., 76., 188.),
            Placement::NavigationCompact
        );
        assert_eq!(
            placement(800., 604., 76., 188.),
            Placement::NavigationLabelled
        );
        assert_eq!(
            placement(800., 716., 76., 188.),
            Placement::NavigationCompact
        );
        assert_eq!(placement(800., 716.01, 76., 188.), Placement::Title);
        assert_eq!(placement(800., 990., 76., 188.), Placement::Title);
        assert_eq!(placement(f32::NAN, 604., 76., 188.), Placement::Title);
        assert_eq!(placement(800., 600., 188., 76.), Placement::Title);
    }

    #[test]
    fn compact_track_accounts_for_both_banks_once() {
        // Lead 30, trail 48, insets 24, two outer gaps at 4,
        // former title pair stays in title, and rounding guard 2.
        let labels = [30., 200., 42., 64., 48.];
        let at = |host| compact_track(host, &labels, 1..4, 24., 4., 0., 22.);
        let fits_parent = at(222.).unwrap();
        assert_eq!(fits_parent.ancestors, 1..2);
        assert_eq!(fits_parent.current, CurrentCrumb::Full);
        assert_eq!(at(221.).unwrap().ancestors, 2..2);
        assert_eq!(
            at(167.).unwrap().current,
            CurrentCrumb::Ellipsized { width: 55. }
        );
        assert_eq!(at(120.).unwrap().current, CurrentCrumb::Hidden);
        assert_eq!(at(111.), None);
        assert_eq!(at(450.), None);
        assert_eq!(
            compact_track(222., &labels, 1..4, 24., 4., 110., 22.)
                .unwrap()
                .current,
            CurrentCrumb::Hidden
        );
        assert_eq!(compact_track(222., &labels, 4..6, 24., 4., 0., 22.), None);
    }

    #[test]
    fn exact_host_and_labels_are_required_before_moving_the_controls() {
        let key = RailKey {
            viewport: px(900.),
            rem: px(16.),
            scale: 1_f32.to_bits(),
            labels: vec![
                Footprint::Text("Home".into()),
                Footprint::Text("Compare".into()),
            ],
            crumb_start: 1,
            crumb_end: 1,
            crumb_scope: None,
        };
        let rail = DesktopRail {
            measured: Some((
                key.clone(),
                MeasuredRail {
                    placement: Placement::NavigationCompact,
                    suffix: None,
                },
            )),
            requested: None,
        };
        assert_eq!(
            rail.current(&key, false).placement,
            Placement::NavigationCompact
        );
        assert_eq!(
            rail.current(
                &RailKey {
                    viewport: px(890.),
                    ..key.clone()
                },
                false
            )
            .placement,
            Placement::Title
        );
        assert_eq!(
            rail.current(
                &RailKey {
                    rem: px(20.),
                    ..key.clone()
                },
                false
            )
            .placement,
            Placement::Title
        );
        assert_eq!(
            rail.current(
                &RailKey {
                    labels: vec![Footprint::Text("Other folder".into())],
                    ..key
                },
                false
            )
            .placement,
            Placement::Title
        );
        let wider = RailKey {
            viewport: px(1100.),
            rem: px(16.),
            scale: 1_f32.to_bits(),
            labels: vec![
                Footprint::Text("Home".into()),
                Footprint::Text("Compare".into()),
            ],
            crumb_start: 1,
            crumb_end: 1,
            crumb_scope: None,
        };
        // Growing while a modal is open cannot steal the old rail. A
        // changed/shrunk layout may retreat to Title to avoid clipping.
        assert_eq!(
            rail.current(&wider, true).placement,
            Placement::NavigationCompact
        );
        assert_eq!(rail.current(&wider, false).placement, Placement::Title);
        let narrower = RailKey {
            viewport: px(800.),
            ..wider
        };
        assert_eq!(rail.current(&narrower, true).placement, Placement::Title);
    }
}

impl Browser {
    pub(super) fn desktop_rail_frozen(&self) -> bool {
        self.workspace_modal_open() || self.tab_motion.grabbing()
    }

    pub(super) fn nav_contents(
        &self,
        path_ready: bool,
        has_chosen_file: bool,
        docks_rendered: [bool; 2],
        has_right: bool,
        file_width: f32,
        nav_width: f32,
        crumbs: Vec<NavItem>,
        cx: &Context<Self>,
    ) -> (Vec<NavItem>, Vec<NavItem>) {
        let [has_sidebar, has_details] = docks_rendered;
        let history = self.state.active().tab();
        let scope = self.state.active_folder_origin();
        let mut left = vec![dock_visibility_item(
            Dock::Places,
            self.dock_visibility.requested(Dock::Places),
            has_sidebar,
            cx,
        )];
        // Both opt-in controls live in the mandatory prefix. Even if the
        // action bank is cramped, it must be possible to show a dock again.
        left.push(dock_visibility_item(
            Dock::Details,
            self.dock_visibility.requested(Dock::Details),
            has_details,
            cx,
        ));
        left.extend(
            [
                (
                    "back",
                    "Back",
                    Glyph::Back,
                    Intent::Back,
                    history.back().is_some(),
                ),
                (
                    "forward",
                    "Forward",
                    Glyph::Forward,
                    Intent::Forward,
                    history.forward().is_some(),
                ),
                (
                    "up",
                    "Parent folder",
                    Glyph::Parent,
                    Intent::Open,
                    history
                        .location
                        .as_ref()
                        .is_some_and(|folder| folder.parent.is_some()),
                ),
            ]
            .into_iter()
            .map(|(id, label, glyph, intent, available)| {
                history_item(
                    id,
                    label,
                    glyph,
                    intent,
                    scope.clone().filter(|_| available),
                    cx,
                )
            }),
        );
        left.extend(crumbs);
        if path_ready && nav_width >= PATH_ICON_MIN_WIDTH {
            left.push(NavItem {
                label: "Path".into(),
                control: control(cx, "edit-path", "Path", Glyph::Folder, false, false)
                    .aria_label("Edit path (Ctrl+L)")
                    .on_click(cx.listener(|this, _, window, cx| this.open_path_edit(window, cx))),
                current: None,
                fixed_icon: false,
                leading_icon: true,
                ancestor_mark: false,
            });
        } else if path_ready {
            // Do not spend mandatory navigation width on decoration.
            left.push(nav_item(cx, "edit-path", "Path", |control| {
                control
                    .flex_shrink_0()
                    .role(gpui::Role::Button)
                    .aria_label("Edit path (Ctrl+L)")
                    .on_click(cx.listener(|this, _, window, cx| this.open_path_edit(window, cx)))
            }));
        }
        let mut right = Vec::new();
        if self.can_batch_rename() {
            right.push(nav_item(
                cx,
                "batch-rename-preview",
                "Rename preview",
                |control| {
                    control.on_click(
                        cx.listener(|this, _, window, cx| this.open_batch_rename(window, cx)),
                    )
                },
            ));
        }
        if self.can_compare() {
            right.push(nav_item(cx, "compare-folders", "Compare", |control| {
                control.on_click(cx.listener(|this, _, window, cx| this.open_compare(window, cx)))
            }));
        }
        right.extend([
            nav_item(cx, "workspaces", "Workspaces", |control| {
                self.bind_named_workspaces_button(control, cx)
            }),
            nav_item(cx, "file-activity", "Activity", |control| {
                control.on_click(
                    cx.listener(|this, _, window, cx| this.open_file_activity(window, cx)),
                )
            }),
        ]);
        if has_sidebar {
            right.push(nav_item(
                cx,
                "toggle-tree",
                if self.tree.open { "Places" } else { "Tree" },
                |control| {
                    control
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_tree(window, cx)))
                },
            ));
        }
        if has_chosen_file {
            right.push(nav_item(cx, "file-action", "Copy / move", |control| {
                control.on_click(
                    cx.listener(|this, _, window, cx| this.open_file_action_dialog(window, cx)),
                )
            }));
        }
        if has_right && file_width >= ACROSS_MIN_WIDTH {
            right.push(nav_item(
                cx,
                "split-axis",
                if self.split_layout.preferred == Axis::Across {
                    "Stack"
                } else {
                    "Side by side"
                },
                |control| {
                    control.on_click(cx.listener(|this, _, _, cx| {
                        this.cancel_resize();
                        this.split_layout.preferred = match this.split_layout.preferred {
                            Axis::Across => Axis::Down,
                            Axis::Down => Axis::Across,
                        };
                        cx.notify();
                    }))
                },
            ));
        }
        right.push(nav_item(
            cx,
            "toggle-split",
            if has_right { "Close split" } else { "Split" },
            |control| control.on_click(cx.listener(|this, _, _, cx| this.toggle_split(cx))),
        ));
        (left, right)
    }
}
