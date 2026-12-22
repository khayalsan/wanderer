//! Search-only Gregorian calendar. It edits the existing ISO draft, not a search request.

use super::{SearchView, local_midnight};
use chrono::{Datelike, Days, Local, Months, NaiveDate};
use gpui::{
    Anchor, Bounds, Context, Div, FocusHandle, KeyDownEvent, MouseDownEvent, Pixels, ScrollHandle,
    Window, anchored, canvas, deferred, div, point, prelude::*, px, rgb, rgba, svg,
};
use std::{cell::Cell, rc::Rc};

const MONTH_HEIGHT: f32 = 306.;
const WIDTH: f32 = 276.;
const PAD: f32 = 8.;
const DAYS: [&str; 7] = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];

fn first_supported() -> NaiveDate {
    NaiveDate::from_ymd_opt(1970, 1, 1).expect("fixed minimum date")
}

fn last_supported() -> NaiveDate {
    NaiveDate::from_ymd_opt(9999, 12, 31).expect("fixed maximum date")
}

pub(super) fn parse_iso(value: &str) -> Result<Option<NaiveDate>, String> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let bytes = value.as_bytes();
    if bytes.len() != 10
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !bytes[..4]
            .iter()
            .chain(&bytes[5..7])
            .chain(&bytes[8..])
            .all(u8::is_ascii_digit)
    {
        return Err("Enter a valid date as YYYY-MM-DD.".into());
    }
    let date = NaiveDate::parse_from_str(value, "%Y-%m-%d")
        .ok()
        .filter(|date| (first_supported()..=last_supported()).contains(date))
        .ok_or_else(|| "Enter a valid date.".to_owned())?;
    Ok(Some(date))
}

fn month_start(date: NaiveDate) -> NaiveDate {
    date.with_day(1).expect("every supported month has a first")
}

fn shift_days(date: NaiveDate, delta: i32) -> NaiveDate {
    let amount = Days::new(delta.unsigned_abs() as u64);
    if delta < 0 {
        date.checked_sub_days(amount)
            .unwrap_or_else(first_supported)
            .max(first_supported())
    } else {
        date.checked_add_days(amount)
            .unwrap_or_else(last_supported)
            .min(last_supported())
    }
}

fn shift_month(date: NaiveDate, delta: i32) -> NaiveDate {
    let amount = Months::new(delta.unsigned_abs());
    if delta < 0 {
        date.checked_sub_months(amount)
            .unwrap_or_else(first_supported)
            .max(first_supported())
    } else {
        date.checked_add_months(amount)
            .unwrap_or_else(last_supported)
            .min(last_supported())
    }
}

fn month_grid(date: NaiveDate) -> [Option<NaiveDate>; 42] {
    let month = month_start(date);
    let first = month
        .checked_sub_days(Days::new(month.weekday().num_days_from_sunday() as u64))
        .expect("loose Gregorian range");
    std::array::from_fn(|cell| {
        first
            .checked_add_days(Days::new(cell as u64))
            .filter(|value| (first_supported()..=last_supported()).contains(value))
    })
}

fn cursor_row(date: NaiveDate) -> usize {
    let offset = month_start(date).weekday().num_days_from_sunday() + date.day0();
    2 + (offset / 7) as usize // header, weekdays, first week...
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Days = 0,
    Previous,
    Next,
    Today,
    Clear,
}
const CONTROLS: [Control; 5] = [
    Control::Days,
    Control::Previous,
    Control::Next,
    Control::Today,
    Control::Clear,
];

pub(super) struct Calendar {
    today: NaiveDate,
    cursor: NaiveDate,
    focus: [FocusHandle; CONTROLS.len()],
    scroll: ScrollHandle,
    error: Option<String>,
}

impl Calendar {
    fn control(&self, control: Control) -> &FocusHandle {
        &self.focus[control as usize]
    }

    fn focus_control(&self, control: Control, window: &mut Window, cx: &mut Context<SearchView>) {
        self.scroll.scroll_to_item(match control {
            Control::Days => cursor_row(self.cursor),
            Control::Previous | Control::Next => 0,
            Control::Today | Control::Clear => 8,
        });
        self.control(control).focus(window, cx);
        cx.notify();
    }

    fn into_month(&mut self, direction: i32, cx: &mut Context<SearchView>) {
        let next = shift_month(self.cursor, direction);
        if month_start(next) != month_start(self.cursor) {
            self.cursor = next;
            self.error = None;
            cx.notify();
        }
    }
}

pub(super) type DateAnchor = Rc<Cell<Option<Bounds<Pixels>>>>;

impl SearchView {
    fn show_calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.calendar.is_some() || self.date_anchor.get().is_none() {
            return;
        }
        let today = Local::now()
            .date_naive()
            .clamp(first_supported(), last_supported());
        let calendar = Calendar {
            today,
            cursor: parse_iso(&self.draft.fields[2])
                .ok()
                .flatten()
                .unwrap_or(today),
            focus: std::array::from_fn(|_| cx.focus_handle()),
            scroll: ScrollHandle::new(),
            error: None,
        };
        calendar.focus_control(Control::Days, window, cx);
        self.cancel_result_press();
        self.calendar = Some(calendar);
        cx.notify();
    }

    pub(super) fn dismiss_calendar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.calendar.take().is_none() {
            return false;
        }
        self.cancel_result_press();
        self.inputs[2].read(cx).focus.clone().focus(window, cx);
        cx.notify();
        true
    }

    fn choose_date(
        &mut self,
        date: Option<NaiveDate>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(calendar) = self.calendar.as_mut() else {
            return;
        };
        let next = date
            .map(|value| value.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        if let Err(error) = local_midnight(&next) {
            calendar.error = Some(error);
            calendar.scroll.scroll_to_item(9);
            cx.notify();
            return;
        }
        self.dismiss_calendar(window, cx);
        if self.draft.fields[2] != next {
            self.inputs[2].update(cx, |input, cx| input.replace_value(next.clone(), cx));
            self.draft.fields[2] = next;
            self.invalidate();
        }
        self.date_issue = None;
        cx.notify();
    }

    pub(super) fn search_calendar_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mods = event.keystroke.modifiers;
        if mods.control || mods.platform || mods.function {
            return;
        }
        let key = event.keystroke.key.as_str();
        if key == "escape" && !mods.alt && self.dismiss_calendar(window, cx) {
            cx.stop_propagation();
        } else if (key == "down" && mods.alt) || (key == "f4" && !mods.alt) {
            if !self.dismiss_calendar(window, cx) {
                self.show_calendar(window, cx);
            }
            cx.stop_propagation();
        }
    }

    fn calendar_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mods = event.keystroke.modifiers;
        if mods.control || mods.platform || mods.alt || mods.function {
            return;
        }
        let Some(calendar) = self.calendar.as_mut() else {
            return;
        };
        let key = event.keystroke.key.as_str();
        if key == "tab" {
            let at = calendar
                .focus
                .iter()
                .position(|focus| focus.is_focused(window))
                .unwrap_or(0);
            let step = if mods.shift { CONTROLS.len() - 1 } else { 1 };
            calendar.focus_control(CONTROLS[(at + step) % CONTROLS.len()], window, cx);
            cx.stop_propagation();
            return;
        }
        let date = calendar.cursor;
        if !calendar.control(Control::Days).is_focused(window)
            && !matches!(key, "pageup" | "pagedown")
        {
            return;
        }
        let offset = date.weekday().num_days_from_sunday() as i32;
        calendar.cursor = match key {
            "left" => shift_days(date, -1),
            "right" => shift_days(date, 1),
            "up" => shift_days(date, -7),
            "down" => shift_days(date, 7),
            "home" => shift_days(date, -offset),
            "end" => shift_days(date, 6 - offset),
            "pageup" => shift_month(date, if mods.shift { -12 } else { -1 }),
            "pagedown" => shift_month(date, if mods.shift { 12 } else { 1 }),
            _ => return,
        };
        calendar.error = None;
        calendar.focus_control(Control::Days, window, cx);
        cx.stop_propagation();
    }

    pub(super) fn modified_field(&self, cx: &Context<Self>) -> Div {
        let palette = crate::workspace_palette::get(cx);
        let anchor = Rc::clone(&self.date_anchor);
        const ICON: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20"><g fill="none" stroke="black" stroke-width="1.4" stroke-linecap="round"><rect x="3" y="5" width="14" height="12" rx="2"/><path d="M3 9h14M7 3.5v3m6-3v3"/></g></svg>"##;
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.muted))
                    .child("Modified since"),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1().min_w_0().child(self.inputs[2].clone()))
                    .child(
                        div()
                            .id("search-calendar-trigger")
                            .role(gpui::Role::Button)
                            .aria_label("Open Modified since calendar")
                            .aria_expanded(self.calendar.is_some())
                            .aria_keyshortcuts("Alt+ArrowDown F4")
                            .size(px(32.))
                            .flex_shrink_0()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(palette.control_border))
                            .bg(rgb(palette.control))
                            .text_color(rgb(palette.ink))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(palette.control_hover)))
                            .child(svg().data(ICON).size(px(16.)).text_color(rgb(palette.ink)))
                            .on_click(cx.listener(|this, _, window, cx| {
                                if !this.dismiss_calendar(window, cx) {
                                    this.show_calendar(window, cx);
                                }
                            })),
                    )
                    .child(
                        canvas(
                            move |bounds, _, _| anchor.set(Some(bounds)),
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    ),
            )
            .when_some(self.date_issue.clone(), |field, issue| {
                field.child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.warning()))
                        .child(issue),
                )
            })
    }

    pub(super) fn calendar_popup(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<gpui::Deferred> {
        let calendar = self.calendar.as_ref()?;
        let bounds = self.date_anchor.get()?;
        let palette = crate::workspace_palette::get(cx);
        let width = (f32::from(window.viewport_size().width) - 2. * PAD).clamp(176., WIDTH);
        let window_height = f32::from(window.viewport_size().height);
        let below = window_height - f32::from(bounds.bottom()) - PAD - 4.;
        let above = f32::from(bounds.top()) - PAD - 4.;
        let max_height = (if below.max(above) >= 148. {
            below.max(above)
        } else {
            window_height - 2. * PAD
        })
        .clamp(100., MONTH_HEIGHT);
        let selected = parse_iso(&self.draft.fields[2]).ok().flatten();
        let month = month_start(calendar.cursor);
        let previous = month != first_supported();
        let next = month != month_start(last_supported());
        let month_button = |label, description, control, enabled| {
            Self::button(cx, description, label)
                .role(gpui::Role::Button)
                .aria_label(description)
                .w(px(30.))
                .track_focus(calendar.control(control))
                .focus_visible(|style| style.bg(rgb(palette.control_hover)))
                .text_color(rgb(if enabled { palette.ink } else { palette.muted }))
        };

        Some(
            deferred(
                anchored()
                    .anchor(Anchor::TopRight)
                    .attach(bounds, Anchor::BottomRight)
                    .offset(point(px(0.), px(4.)))
                    .snap_to_window_with_margin(px(PAD))
                    .child(
                        div()
                            .id("search-modified-calendar")
                            .role(gpui::Role::Dialog)
                            .aria_label("Modified since calendar")
                            .occlude()
                            .w(px(width))
                            .max_h(px(max_height))
                            .overflow_y_scroll()
                            .track_scroll(&calendar.scroll)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .p_2()
                            .rounded_lg()
                            .border_1()
                            .border_color(rgb(palette.line))
                            .bg(rgb(palette.inspector))
                            .text_color(rgb(palette.ink))
                            .shadow_lg()
                            .on_mouse_down_out(cx.listener(
                                |this, _: &MouseDownEvent, window, cx| {
                                    // The dismissing press is not also a click on Search, another
                                    // popup, or the workspace behind the dialog.
                                    if this.dismiss_calendar(window, cx) {
                                        cx.stop_propagation();
                                    }
                                },
                            ))
                            .on_key_down(cx.listener(Self::calendar_key))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        month_button(
                                            "‹",
                                            "Previous month",
                                            Control::Previous,
                                            previous,
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| {
                                                if previous
                                                    && let Some(calendar) = this.calendar.as_mut()
                                                {
                                                    calendar.into_month(-1, cx);
                                                }
                                            }),
                                        ),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(month.format("%B %Y").to_string()),
                                    )
                                    .child(
                                        month_button("›", "Next month", Control::Next, next)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if next
                                                    && let Some(calendar) = this.calendar.as_mut()
                                                {
                                                    calendar.into_month(1, cx);
                                                }
                                            })),
                                    ),
                            )
                            .child(div().flex_shrink_0().flex().children(DAYS.into_iter().map(
                                |day| {
                                    div()
                                        .flex_1()
                                        .flex()
                                        .justify_center()
                                        .text_xs()
                                        .text_color(rgb(palette.muted))
                                        .child(day)
                                },
                            )))
                            .children(month_grid(month).chunks(7).enumerate().map(
                                |(week, days)| {
                                    div().flex_shrink_0().flex().children(
                                        days.iter().copied().enumerate().map(|(col, day)| {
                                            let idx = week * 7 + col;
                                            let chosen = day.is_some() && day == selected;
                                            let current = day == Some(calendar.cursor);
                                            let today = day == Some(calendar.today);
                                            let in_month = day
                                                .is_some_and(|date| date.month() == month.month());
                                            let keyboard = current
                                                && calendar
                                                    .control(Control::Days)
                                                    .is_focused(window);
                                            div()
                                                .id(("search-calendar-day", idx))
                                                .h(px(27.))
                                                .flex_1()
                                                .min_w_0()
                                                .rounded_md()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_xs()
                                                .border_1()
                                                .border_color(if today {
                                                    rgb(palette.line).into()
                                                } else {
                                                    rgba(0)
                                                })
                                                .when(chosen, |day| {
                                                    day.bg(rgb(palette.accent_soft))
                                                        .border_color(rgb(palette.accent))
                                                })
                                                .text_color(rgb(if chosen {
                                                    palette.accent_ink
                                                } else if today || in_month {
                                                    palette.ink
                                                } else {
                                                    palette.muted
                                                }))
                                                .when(keyboard && !chosen, |day| {
                                                    day.bg(rgb(palette.control_hover))
                                                })
                                                .when(current, |day| {
                                                    day.track_focus(calendar.control(Control::Days))
                                                })
                                                .when_some(day, |cell, date| {
                                                    cell.role(gpui::Role::Button)
                                                        .aria_label(
                                                            date.format("%A, %B %-d, %Y")
                                                                .to_string(),
                                                        )
                                                        .aria_selected(chosen)
                                                        .cursor_pointer()
                                                        .when(!chosen, |day| {
                                                            day.hover(|style| {
                                                                style.bg(rgb(palette.control_hover))
                                                            })
                                                        })
                                                        .child(date.day().to_string())
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.choose_date(
                                                                    Some(date),
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                })
                                        }),
                                    )
                                },
                            ))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        Self::button(cx, "calendar-clear", "Clear")
                                            .role(gpui::Role::Button)
                                            .track_focus(calendar.control(Control::Clear))
                                            .focus_visible(|style| {
                                                style.bg(rgb(palette.control_hover))
                                            })
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.choose_date(None, window, cx)
                                            })),
                                    )
                                    .child(
                                        Self::button(cx, "calendar-today", "Today")
                                            .role(gpui::Role::Button)
                                            .track_focus(calendar.control(Control::Today))
                                            .focus_visible(|style| {
                                                style.bg(rgb(palette.control_hover))
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                if let Some(today) = this
                                                    .calendar
                                                    .as_ref()
                                                    .map(|calendar| calendar.today)
                                                {
                                                    this.choose_date(Some(today), window, cx);
                                                }
                                            })),
                                    ),
                            )
                            .when_some(calendar.error.clone(), |menu, issue| {
                                menu.child(
                                    div()
                                        .text_xs()
                                        .text_color(rgb(palette.warning()))
                                        .child(issue),
                                )
                            }),
                    ),
            )
            .priority(2),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(iso: &str) -> NaiveDate {
        parse_iso(iso).unwrap().unwrap()
    }

    #[test]
    fn exact_iso_and_calendar_use_same_supported_dates() {
        assert_eq!(parse_iso(""), Ok(None));
        assert_eq!(parse_iso(" 2024-02-29 ").unwrap(), Some(date("2024-02-29")));
        for invalid in [
            "2023-02-29",
            "2024-01-32",
            "2024-2-09",
            "1970-01-1",
            "1969-12-31",
            "2024-02-二",
            "-001-01-01",
        ] {
            assert!(parse_iso(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn month_steps_clamp_day_and_year_bounds() {
        assert_eq!(shift_month(date("2024-01-31"), 1), date("2024-02-29"));
        assert_eq!(shift_month(date("2024-02-29"), 12), date("2025-02-28"));
        assert_eq!(shift_month(first_supported(), -1), first_supported());
        assert_eq!(shift_month(last_supported(), 1), last_supported());
        assert_eq!(shift_days(first_supported(), -7), first_supported());
        assert_eq!(shift_days(last_supported(), 7), last_supported());
    }

    #[test]
    fn grids_include_adjacent_months_only_inside_supported_years() {
        let grid = month_grid(date("2024-02-19"));
        assert_eq!(grid[0], Some(date("2024-01-28")));
        assert_eq!(grid[41], Some(date("2024-03-09")));
        assert_eq!(cursor_row(date("2024-02-19")), 5);
        assert!(
            month_grid(first_supported())[..4]
                .iter()
                .all(Option::is_none)
        );
        assert!(
            month_grid(last_supported())[38..]
                .iter()
                .all(Option::is_none)
        );
    }
}
