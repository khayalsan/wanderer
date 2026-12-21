//! Current palette for separately rendered controls in the single workspace window.
use wanderer_gpui::theme_palette::{Palette, ThemeChoice};

struct WorkspacePalette(Palette);
impl gpui::Global for WorkspacePalette {}

pub(super) fn set(palette: Palette, cx: &mut gpui::App) {
    if cx.try_global::<WorkspacePalette>().map(|stored| stored.0) != Some(palette) {
        cx.set_global(WorkspacePalette(palette));
    }
}

pub(super) fn get(cx: &gpui::App) -> Palette {
    cx.try_global::<WorkspacePalette>().map_or_else(
        || {
            ThemeChoice::default()
                .preset(true)
                .expect("default preset exists")
        },
        |stored| stored.0,
    )
}
