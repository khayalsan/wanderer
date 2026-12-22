//! Developer-only native crop fixture. It paints a hard-coded colored mosaic;
//! no image loader, app integration, data access, destructive action or export.
use gpui::{
    App, Bounds, Context, CursorStyle, Div, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, Render, Role, Stateful, TitlebarOptions, Window, WindowBounds, WindowOptions,
    div, prelude::*, px, rgb, rgba, size,
};
use wanderer_gpui::photo_crop::{
    AspectRatio, Crop, Delta, Handle, ImageBounds, PhotoCrop, Point, TransformAction, Viewport,
};

const ORIGINAL: (u32, u32) = (120, 80);
const HANDLES: [Handle; 8] = [
    Handle::NorthWest,
    Handle::North,
    Handle::NorthEast,
    Handle::East,
    Handle::SouthEast,
    Handle::South,
    Handle::SouthWest,
    Handle::West,
];

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn fit(window: &Window, draft: PhotoCrop) -> Self {
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width);
        let height = f32::from(viewport.height);
        let size = draft.oriented_size();
        let (iw, ih) = (size.width as f32, size.height as f32);
        let available_w = (width - 44.).max(1.);
        let available_h = (height - 170.).max(1.);
        let scale = (available_w / iw).min(available_h / ih);
        let (w, h) = (iw * scale, ih * scale);
        Self {
            x: (width - w) / 2.,
            y: 104. + (available_h - h) / 2.,
            w,
            h,
        }
    }

    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }

    fn viewport(self) -> Option<Viewport> {
        Viewport::new(self.x.into(), self.y.into(), self.w.into(), self.h.into())
    }

    fn project(self, crop: Crop, draft: PhotoCrop) -> Self {
        let size = draft.oriented_size();
        let sx = self.w / size.width as f32;
        let sy = self.h / size.height as f32;
        Self {
            x: self.x + sx * crop.x as f32,
            y: self.y + sy * crop.y as f32,
            w: sx * crop.width as f32,
            h: sy * crop.height as f32,
        }
    }

    fn handle(self, handle: Handle) -> (f32, f32) {
        let x = match handle {
            Handle::NorthWest | Handle::West | Handle::SouthWest => self.x,
            Handle::NorthEast | Handle::East | Handle::SouthEast => self.x + self.w,
            _ => self.x + self.w / 2.,
        };
        let y = match handle {
            Handle::NorthWest | Handle::North | Handle::NorthEast => self.y,
            Handle::SouthWest | Handle::South | Handle::SouthEast => self.y + self.h,
            _ => self.y + self.h / 2.,
        };
        (x, y)
    }

    fn div(self) -> Div {
        div()
            .absolute()
            .left(px(self.x))
            .top(px(self.y))
            .w(px(self.w))
            .h(px(self.h))
    }
}

#[derive(Clone, Copy)]
enum GestureKind {
    Draw,
    Move,
    Resize(Handle),
}
#[derive(Clone, Copy)]
struct Gesture {
    frame: Rect,
    base: PhotoCrop,
    anchor: Point,
    kind: GestureKind,
}

#[derive(Clone, Copy)]
enum Command {
    Free,
    Square,
    Wide,
    Rotate,
    FlipX,
    FlipY,
    Reset,
}

struct Fixture {
    draft: PhotoCrop,
    gesture: Option<Gesture>,
    focus: FocusHandle,
    handles: [FocusHandle; 8],
}

impl Fixture {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            draft: PhotoCrop::new(
                ImageBounds::new(ORIGINAL.0, ORIGINAL.1).expect("bounded fixture"),
            ),
            gesture: None,
            focus: cx.focus_handle(),
            handles: std::array::from_fn(|_| cx.focus_handle()),
        }
    }

    fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(drag) = self.gesture.take() {
            self.draft = drag.base;
        }
        self.draft = match command {
            Command::Free => self.draft.choose_aspect(None).unwrap_or(self.draft),
            Command::Square => self
                .draft
                .choose_aspect(AspectRatio::preset(1, 1))
                .unwrap_or(self.draft),
            Command::Wide => self
                .draft
                .choose_aspect(AspectRatio::preset(16, 9))
                .unwrap_or(self.draft),
            Command::Rotate => self.draft.transform_by(TransformAction::RotateClockwise),
            Command::FlipX => self.draft.transform_by(TransformAction::FlipHorizontal),
            Command::FlipY => self.draft.transform_by(TransformAction::FlipVertical),
            Command::Reset => self.draft.reset(),
        };
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn begin(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.gesture.is_some() {
            return;
        }
        let frame = Rect::fit(window, self.draft);
        let crop = frame.project(self.draft.crop(), self.draft);
        let (x, y) = (f32::from(ev.position.x), f32::from(ev.position.y));
        let hit = HANDLES
            .into_iter()
            .enumerate()
            .filter_map(|(i, handle)| {
                let (hx, hy) = crop.handle(handle);
                let (dx, dy) = ((hx - x).abs(), (hy - y).abs());
                (dx <= 8. && dy <= 8.).then_some((i, handle, dx * dx + dy * dy))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2));
        if hit.is_none() && !frame.contains(x, y) {
            return;
        }
        let Some(anchor) = frame
            .viewport()
            .and_then(|v| self.draft.map_point(v, x.into(), y.into()))
        else {
            return;
        };
        let size = self.draft.oriented_size();
        let selected = self.draft.crop();
        let kind = if let Some((i, handle, _)) = hit {
            self.handles[i].focus(window, cx);
            GestureKind::Resize(handle)
        } else {
            self.focus.focus(window, cx);
            if crop.contains(x, y) && (selected.width < size.width || selected.height < size.height)
            {
                GestureKind::Move
            } else {
                GestureKind::Draw
            }
        };
        self.gesture = Some(Gesture {
            frame,
            base: self.draft,
            anchor,
            kind,
        });
        cx.notify();
    }

    fn drag(&mut self, ev: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(start) = self.gesture else {
            return;
        };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.gesture = None;
            return;
        }
        if start.frame != Rect::fit(window, self.draft) {
            self.draft = start.base;
            self.gesture = None;
            cx.notify();
            return;
        }
        let point = start.frame.viewport().and_then(|v| {
            start.base.map_point(
                v,
                f32::from(ev.position.x).into(),
                f32::from(ev.position.y).into(),
            )
        });
        let Some(point) = point else {
            return;
        };
        let delta = Delta {
            x: i64::from(point.x) - i64::from(start.anchor.x),
            y: i64::from(point.y) - i64::from(start.anchor.y),
        };
        self.draft = match start.kind {
            GestureKind::Draw => start
                .base
                .draw(start.anchor, delta, ev.modifiers.shift)
                .unwrap_or(start.base),
            GestureKind::Move => start.base.move_by(delta),
            GestureKind::Resize(handle) => start.base.resize(handle, delta, ev.modifiers.shift),
        };
        cx.notify();
    }

    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let m = ev.keystroke.modifiers;
        if m.alt || m.control || m.platform || m.function {
            return;
        }
        let by = if m.shift { 10 } else { 1 };
        match ev.keystroke.key.as_str() {
            "tab" => {
                let order = [self.focus.clone()]
                    .into_iter()
                    .chain(self.handles.iter().cloned())
                    .collect::<Vec<_>>();
                let current = order.iter().position(|f| f.is_focused(window)).unwrap_or(0);
                let next = (current + if m.shift { order.len() - 1 } else { 1 }) % order.len();
                order[next].focus(window, cx);
            }
            "escape" => {
                if let Some(start) = self.gesture.take() {
                    self.draft = start.base;
                }
                self.focus.focus(window, cx);
            }
            "left" | "right" | "up" | "down" if self.gesture.is_none() => {
                let delta = match ev.keystroke.key.as_str() {
                    "left" => Delta { x: -by, y: 0 },
                    "right" => Delta { x: by, y: 0 },
                    "up" => Delta { x: 0, y: -by },
                    _ => Delta { x: 0, y: by },
                };
                self.draft = if let Some(i) = self.handles.iter().position(|f| f.is_focused(window))
                {
                    self.draft.resize(HANDLES[i], delta, false)
                } else {
                    self.draft.move_by(delta)
                };
            }
            key if !ev.is_held => {
                let command = match key {
                    "0" => Command::Free,
                    "1" => Command::Square,
                    "2" => Command::Wide,
                    "r" => Command::Rotate,
                    "h" => Command::FlipX,
                    "v" => Command::FlipY,
                    "backspace" => Command::Reset,
                    _ => return,
                };
                self.command(command, window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn control(
        &self,
        id: &'static str,
        label: &'static str,
        cmd: Command,
        on: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .role(Role::Button)
            .aria_selected(on)
            .flex()
            .items_center()
            .h(px(30.))
            .px_2()
            .rounded_md()
            .cursor_pointer()
            .bg(rgb(if on { 0x354a69 } else { 0x262c36 }))
            .hover(|b| b.bg(rgb(0x43536d)))
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| this.command(cmd, window, cx)))
    }
}

const TILES: [(u32, Crop); 8] = [
    (
        0xea6160,
        Crop {
            x: 0,
            y: 0,
            width: 40,
            height: 40,
        },
    ),
    (
        0x78c375,
        Crop {
            x: 40,
            y: 0,
            width: 40,
            height: 40,
        },
    ),
    (
        0x668ae3,
        Crop {
            x: 80,
            y: 0,
            width: 40,
            height: 40,
        },
    ),
    (
        0xf2be67,
        Crop {
            x: 0,
            y: 40,
            width: 40,
            height: 40,
        },
    ),
    (
        0xaf87ce,
        Crop {
            x: 40,
            y: 40,
            width: 40,
            height: 40,
        },
    ),
    (
        0x6cd0be,
        Crop {
            x: 80,
            y: 40,
            width: 40,
            height: 40,
        },
    ),
    (
        0xf6f1da,
        Crop {
            x: 7,
            y: 5,
            width: 8,
            height: 6,
        },
    ),
    (
        0x182034,
        Crop {
            x: 103,
            y: 67,
            width: 10,
            height: 5,
        },
    ),
];

/// The fixture's renderer applies the draft's transform to each synthetic
/// rectangle: clockwise rotation of source geometry, then final-axis flips.
fn transform_tile(mut tile: Crop, draft: PhotoCrop) -> Crop {
    let (mut w, mut h) = ORIGINAL;
    let t = draft.transform();
    for _ in 0..t.turns {
        tile = Crop {
            x: h - tile.y - tile.height,
            y: tile.x,
            width: tile.height,
            height: tile.width,
        };
        (w, h) = (h, w);
    }
    if t.flip_x {
        tile.x = w - tile.x - tile.width;
    }
    if t.flip_y {
        tile.y = h - tile.y - tile.height;
    }
    tile
}

fn masks(view: Rect, selected: Rect) -> [Rect; 4] {
    let right = selected.x + selected.w;
    let bottom = selected.y + selected.h;
    [
        Rect {
            x: view.x,
            y: view.y,
            w: view.w,
            h: (selected.y - view.y).max(0.),
        },
        Rect {
            x: view.x,
            y: bottom,
            w: view.w,
            h: (view.y + view.h - bottom).max(0.),
        },
        Rect {
            x: view.x,
            y: selected.y,
            w: (selected.x - view.x).max(0.),
            h: selected.h,
        },
        Rect {
            x: right,
            y: selected.y,
            w: (view.x + view.w - right).max(0.),
            h: selected.h,
        },
    ]
}

impl Render for Fixture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = Rect::fit(window, self.draft);
        let selected = view.project(self.draft.crop(), self.draft);
        let r = self.draft.crop();
        let s = self.draft.oriented_size();
        let t = self.draft.transform();
        let ratio = self
            .draft
            .aspect()
            .map(|a| {
                let (w, h) = a.parts();
                format!("{w}:{h}")
            })
            .unwrap_or("Free".into());
        div().size_full().relative().bg(rgb(0x171b22)).text_color(rgb(0xe9eef6))
            .track_focus(&self.focus).key_context("CropFixture")
            .on_mouse_down(MouseButton::Left,cx.listener(|this,event,window,cx|this.begin(event,window,cx)))
            .on_mouse_move(cx.listener(|this,event,window,cx|this.drag(event,window,cx)))
            .on_mouse_up(MouseButton::Left,cx.listener(|this,_,_,_| {this.gesture=None;}))
            .on_mouse_up_out(MouseButton::Left,cx.listener(|this,_,_,_| {this.gesture=None;}))
            .on_key_down(cx.listener(|this,event,window,cx|this.key(event,window,cx)))
            .child(div().absolute().left(px(22.)).top(px(15.)).text_lg().font_weight(gpui::FontWeight::SEMIBOLD).child("Photo crop fixture"))
            .child(div().absolute().left(px(22.)).top(px(51.)).flex().items_center().gap_1().text_sm()
                .child(self.control("aspect-free","Free",Command::Free,self.draft.aspect().is_none(),cx))
                .child(self.control("aspect-square","1:1",Command::Square,self.draft.aspect()==AspectRatio::preset(1,1),cx))
                .child(self.control("aspect-wide","16:9",Command::Wide,self.draft.aspect()==AspectRatio::preset(16,9),cx))
                .child(self.control("rotate","Rotate",Command::Rotate,false,cx))
                .child(self.control("flip-x","Flip X",Command::FlipX,t.flip_x,cx))
                .child(self.control("flip-y","Flip Y",Command::FlipY,t.flip_y,cx))
                .child(self.control("reset","Reset",Command::Reset,false,cx)))
            .children(TILES.into_iter().map(|(color,tile)|view.project(transform_tile(tile,self.draft),self.draft).div().bg(rgb(color))))
            .children(masks(view,selected).map(|rect|rect.div().bg(rgba(0x15192299))))
            .child(selected.div().border_1().border_color(rgb(0xfaf4ea)))
            .children(HANDLES.into_iter().enumerate().map(|(i,handle)| {
                let (x,y)=selected.handle(handle);
                let active=self.handles[i].is_focused(window);
                Rect{x:x-4.,y:y-4.,w:8.,h:8.}.div()
                    .id(("crop-handle",i)).role(Role::Button)
                    .aria_label(format!("Resize {handle:?}"))
                    .track_focus(&self.handles[i])
                    .cursor(CursorStyle::Crosshair)
                    .border_1().border_color(rgb(if active{0x302508}else{0x2b303a}))
                    .bg(rgb(if active{0xffed9e}else{0xfffaf0}))
            }))
            .child(div().absolute().bottom(px(39.)).left(px(22.)).text_sm()
                .child(format!("{} × {} at ({}, {})   ·   {}   ·   {} × {} image   ·   {}°",r.width,r.height,r.x,r.y,ratio,s.width,s.height,u16::from(t.turns)*90)))
            .child(div().absolute().bottom(px(16.)).left(px(22.)).text_xs().text_color(rgb(0xaab5c6))
                .child("Tab: focus handles · arrows: adjust · Shift: larger keys / lock drag ratio · R/H/V: transform"))
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        #[cfg(target_os = "linux")]
        if cx.compositor_name() != "X11" {
            cx.quit();
            return;
        }
        let bounds = Bounds::centered(None, size(px(900.), px(640.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Photo crop fixture".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |window, cx| {
                cx.new(|cx| {
                    let view = Fixture::new(cx);
                    view.focus.focus(window, cx);
                    view
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}
