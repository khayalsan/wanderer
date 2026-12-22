//! Native title controls reuse the production 1.5 outline glyphs.
use super::*;

pub(super) fn indexed_search_label() -> &'static str {
    if cfg!(target_os = "linux") {
        "Search indexed files"
    } else {
        "Search this PC"
    }
}

#[derive(Clone, Copy)]
pub(super) enum Glyph {
    Search,
    #[cfg(target_os = "linux")]
    Terminal,
    Settings,
}

impl Glyph {
    fn icon(self, color: u32) -> gpui::Svg {
        let data: &[u8] = match self {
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
    id: &'static str,
    label: &'static str,
    glyph: Glyph,
    emphasized: bool,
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
                .border_color(rgb(palette.line))
                .bg(rgb(palette.inspector))
        })
        .hover(|style| style.bg(rgb(palette.control_hover)))
        .child(glyph.icon(palette.muted))
        .child(label)
}
