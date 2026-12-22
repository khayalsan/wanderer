//! Linux-only, exact opener crop. The raster for the modal is the very frame
//! admitted by Quick Preview. Only a separate, frozen Save can publish.
use super::*;
#[cfg(all(test, feature = "dev-crop-scene"))]
#[path = "quick_preview_crop_dev_scene.rs"]
mod dev;
#[path = "quick_preview_crop_lock_edit.rs"]
mod lock_edit;
#[path = "quick_preview_crop_pointer.rs"]
mod pointer;
#[path = "quick_preview_crop_ratio.rs"]
mod ratio;
#[path = "quick_preview_crop_rotation.rs"]
mod rotation;
use gpui::{Corners, RenderImage};
use wanderer_gpui::{
    panes::EditPathOrigin,
    photo_crop::{Crop, Field, ImageBounds, ImageSize, PhotoCrop},
    quick_preview::{CropSaveOutcome, ReviewedPhotoCrop, validate_crop_name},
};

const STALE: &str = "The photo selection changed. Reopen Quick Preview to crop it.";
const BOUNDS: &str = "Enter a crop rectangle inside the photo, in whole pixels.";
const LOCK_BOUNDS: &str = "Finish the locked crop bounds in whole pixels inside the photo.";
const NAME: &str = "Enter a single file name ending in .png (up to 200 bytes).";
const LABELS: [&str; 4] = ["Left", "Top", "Width", "Height"];

enum CropPhase {
    Edit,
    Checking,
    Review(ReviewedPhotoCrop),
    Saving(String),
    Finished { message: String, warning: bool },
}

pub(super) struct Form {
    id: Rc<()>,
    origin: EditPathOrigin,
    source: Arc<RenderImage>,
    grid: ImageSize,
    fields: [Entity<FindInput>; 4],
    leaf: Entity<FindInput>,
    _events: Vec<Subscription>,
    stop: Arc<AtomicBool>,
    crop: Option<Crop>,
    pointer: Option<pointer::Pointer>,
    phase: CropPhase,
    message: Option<String>,
    status: FocusHandle,
    back: FocusHandle,
    action: FocusHandle,
    reset: FocusHandle,
    ratio: ratio::State,
    rotation: rotation::State,
    #[cfg(all(test, feature = "dev-crop-scene"))]
    dev: dev::State,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResetView {
    Original(gpui::ImageId),
    Inspect(gpui::ImageId),
}

fn full_bounds(grid: ImageSize) -> Crop {
    Crop {
        x: 0,
        y: 0,
        width: grid.width,
        height: grid.height,
    }
}

impl Form {
    fn can_reset_original(&self, cx: &App) -> bool {
        matches!(self.phase, CropPhase::Edit)
            && self.rotation.original()
            && !self.ratio.open()
            && !self.pointer.as_ref().is_some_and(pointer::Pointer::editing)
            && self.draft(cx).is_some()
    }

    pub(super) fn preserve_status(&self) -> bool {
        self.rotation.preserve_status()
            || matches!(
                self.phase,
                CropPhase::Saving(_) | CropPhase::Finished { .. }
            )
    }

    fn replace_bounds(&self, crop: Crop, cx: &mut Context<Browser>) {
        for (field, value) in self
            .fields
            .iter()
            .zip([crop.x, crop.y, crop.width, crop.height])
        {
            field.update(cx, |input, cx| input.replace_value(value.to_string(), cx));
        }
    }

    fn entered_bounds(&self, cx: &App) -> [Option<u32>; 4] {
        self.fields
            .each_ref()
            .map(|field| lock_edit::pixels(field.read(cx).submission()))
    }

    fn draft(&self, cx: &App) -> Option<PhotoCrop> {
        let entered = self.entered_bounds(cx);
        if let Some(lock) = self.ratio.lock {
            // An exact rectangle only, never an aspect-bearing proof.
            let crop = lock.candidate(entered)?.bounds();
            return draft(self.grid, crop).filter(|draft| draft.crop() == crop);
        }
        let [left, top, width, height] = entered;
        draft(
            self.grid,
            Crop {
                x: left?,
                y: top?,
                width: width?,
                height: height?,
            },
        )
    }

    fn commit_locked_bounds(&mut self, cx: &mut Context<Browser>) -> bool {
        let Some(lock) = self.ratio.lock else {
            return true;
        };
        let Some(crop) = lock.candidate(self.entered_bounds(cx)) else {
            self.message = Some(LOCK_BOUNDS.into());
            cx.notify();
            return false;
        };
        if lock.pending().is_some() {
            self.replace_bounds(crop.bounds(), cx);
            self.ratio.lock = Some(lock_edit::LockEdit::new(crop));
            if let Some(pointer) = self.pointer.as_mut() {
                pointer.invalidate();
            }
            self.message = None;
            cx.notify();
        }
        true
    }
}

impl Drop for Form {
    fn drop(&mut self) {
        self.rotation.invalidate();
        #[cfg(all(test, feature = "dev-crop-scene"))]
        self.dev.cancel();
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn draft(grid: ImageSize, crop: Crop) -> Option<PhotoCrop> {
    if crop.width == 0
        || crop.height == 0
        || crop.x.checked_add(crop.width)? > grid.width
        || crop.y.checked_add(crop.height)? > grid.height
    {
        return None;
    }
    PhotoCrop::new(ImageBounds::new(grid.width, grid.height)?)
        .set_pixel(Field::Width, crop.width.into())?
        .set_pixel(Field::Height, crop.height.into())?
        .set_pixel(Field::Left, crop.x.into())?
        .set_pixel(Field::Top, crop.y.into())
}

impl Browser {
    pub(super) fn visible_crop_control(&self) -> Option<FocusHandle> {
        let preview = self.quick_preview.as_ref()?;
        let opener = preview.crop_opener.as_ref()?;
        (preview.crop.is_none() && opener.bound.is_some() && self.crop_opener_is_current(preview))
            .then(|| opener.control.clone())
    }

    pub(super) fn crop_opener_button(
        control: FocusHandle,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let focused = control.is_focused(window);
        button(cx, "open-preview-crop", "Crop…")
            .track_focus(&control)
            .key_context("PhotoCropControl")
            .role(gpui::Role::Button)
            .when(focused, |button| {
                button.bg(rgb(workspace_palette::get(cx).accent_soft))
            })
            .on_click(cx.listener(|this, _, window, cx| this.start_crop(window, cx)))
    }

    pub(super) fn preview_crop_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .quick_preview
            .as_ref()
            .is_some_and(|p| p.crop.is_some())
        {
            // The active form owns its keys. Do not route them to normal zoom,
            // pan, text-copy, archive interaction, or the stepped cursor.
            return true;
        }
        let Some(control) = self
            .visible_crop_control()
            .filter(|focus| focus.is_rendered(window))
        else {
            return false;
        };
        let stroke = &event.keystroke;
        match stroke.key.as_str() {
            "tab"
                if !stroke.modifiers.alt
                    && !stroke.modifiers.control
                    && !stroke.modifiers.platform
                    && !stroke.modifiers.function =>
            {
                if control.is_focused(window) {
                    self.preview_focus.focus(window, cx);
                } else {
                    control.focus(window, cx);
                }
            }
            "enter" | "space"
                if !event.is_held && !stroke.modifiers.modified() && control.is_focused(window) =>
            {
                self.start_crop(window, cx);
            }
            _ => return false,
        }
        cx.stop_propagation();
        true
    }

    fn start_crop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.preview_reader_busy || self.visible_crop_control().is_none() {
            return;
        }
        let Some(origin) = self.state.edit_path_origin() else {
            return;
        };
        let Some(preview) = self.quick_preview.as_mut() else {
            return;
        };
        let Some(checked) = preview
            .crop_opener
            .as_ref()
            .and_then(|opener| opener.bound.as_ref())
        else {
            return;
        };
        let source = Arc::clone(checked.image());
        let dimensions = source.size(0);
        let (Ok(width), Ok(height)) = (
            u32::try_from(dimensions.width.0),
            u32::try_from(dimensions.height.0),
        ) else {
            return;
        };
        if ImageBounds::new(width, height).is_none() {
            return;
        }
        let grid = ImageSize { width, height };
        let values = lock_edit::values(full_bounds(grid));
        #[cfg(all(test, feature = "dev-crop-scene"))]
        let values = dev::initial_fields(&preview.scope.path, values, cx);
        let fields = std::array::from_fn(|i| {
            cx.new(|cx| FindInput::new_bounded_labeled(values[i].to_string(), LABELS[i], 4, cx))
        });
        let Some(stem) = preview
            .scope
            .path
            .file_stem()
            .and_then(|part| part.to_str())
        else {
            return;
        };
        let suggested = format!("{stem} crop.png");
        let suggested = if validate_crop_name(&suggested).is_ok() {
            suggested
        } else {
            "Cropped copy.png".into()
        };
        let leaf =
            cx.new(|cx| FindInput::new_bounded_labeled(suggested, "Output file name", 200, cx));
        let id = Rc::new(());
        let mut events = Vec::new();
        for (index, input) in fields.iter().chain(std::iter::once(&leaf)).enumerate() {
            events.push(cx.subscribe_in(input, window, {
                let id = id.clone();
                move |this, _, event: &FindEvent, window, cx| {
                    let Some(form) = this
                        .quick_preview
                        .as_mut()
                        .and_then(|p| p.crop.as_mut())
                        .filter(|f| {
                            Rc::ptr_eq(&f.id, &id)
                                && matches!(f.phase, CropPhase::Edit)
                                && f.rotation.original()
                        })
                    else {
                        return;
                    };
                    match event {
                        FindEvent::Active => {
                            if let Some(prior) =
                                form.ratio.lock.and_then(lock_edit::LockEdit::pending)
                                && prior != index
                                && !form.commit_locked_bounds(cx)
                            {
                                let focus = form.fields[prior].read(cx).focus.clone();
                                focus.focus(window, cx);
                            }
                        }
                        FindEvent::Changed(_) => {
                            form.message = None;
                            if index < LABELS.len() {
                                form.ratio.edited();
                                if let Some(lock) = form.ratio.lock.as_mut()
                                    && !lock.mark(index)
                                {
                                    form.message = Some(LOCK_BOUNDS.into());
                                }
                            } else {
                                form.ratio.close();
                            }
                            if let Some(pointer) = form.pointer.as_mut() {
                                if index < LABELS.len() && form.ratio.lock.is_some() {
                                    pointer.invalidate();
                                } else {
                                    pointer.abort();
                                }
                            }
                            cx.notify();
                        }
                        FindEvent::Done => {
                            if form.commit_locked_bounds(cx) {
                                form.action.focus(window, cx);
                            }
                        }
                        FindEvent::Dismiss => {
                            this.back_from_crop(window, cx);
                        }
                    }
                }
            }));
        }
        // Numeric editing remains available on unverified compositors.
        let pointer = if cx.compositor_name() == "X11" {
            events.push(cx.observe_window_bounds(window, {
                let id = id.clone();
                move |this, _, cx| {
                    this.invalidate_crop_draw(&id, cx);
                    this.invalidate_rotation(&id, cx);
                    #[cfg(all(test, feature = "dev-crop-scene"))]
                    this.invalidate_dev_crop_scene(&id, false, cx);
                }
            }));
            events.push(cx.observe_window_activation(window, {
                let id = id.clone();
                move |this, window, cx| {
                    if !window.is_window_active() {
                        this.invalidate_crop_draw(&id, cx);
                        this.invalidate_rotation(&id, cx);
                        #[cfg(all(test, feature = "dev-crop-scene"))]
                        this.invalidate_dev_crop_scene(&id, true, cx);
                    }
                }
            }));
            Some(pointer::Pointer::default())
        } else {
            None
        };
        let focus = fields[0].read(cx).focus.clone();
        preview.crop = Some(Form {
            id,
            origin,
            source,
            grid,
            fields,
            leaf,
            _events: events,
            stop: Arc::new(AtomicBool::new(false)),
            crop: None,
            pointer,
            phase: CropPhase::Edit,
            message: None,
            status: cx.focus_handle(),
            back: cx.focus_handle(),
            action: cx.focus_handle(),
            reset: cx.focus_handle(),
            ratio: ratio::State::new(cx),
            rotation: rotation::State::new(cx),
            #[cfg(all(test, feature = "dev-crop-scene"))]
            dev: dev::State::for_opener(&preview.scope.path, cx),
        });
        focus.focus(window, cx);
        cx.notify();
    }

    fn current_crop(&self) -> bool {
        self.quick_preview.as_ref().is_some_and(|preview| {
            self.crop_opener_is_current(preview)
                && preview
                    .crop
                    .as_ref()
                    .is_some_and(|form| self.state.is_edit_path_current(&form.origin))
        })
    }

    pub(super) fn cancel_stale_crop(&mut self) {
        if !self.current_crop() {
            if let Some(form) = self.quick_preview.as_ref().and_then(|p| p.crop.as_ref()) {
                form.stop.store(true, Ordering::Relaxed);
                form.rotation.invalidate();
                #[cfg(all(test, feature = "dev-crop-scene"))]
                form.dev.cancel();
            }
        }
    }

    pub(super) fn back_from_crop(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let crop_current = self.current_crop();
        let Some(preview) = self.quick_preview.as_mut() else {
            return false;
        };
        let Some(form) = preview.crop.as_mut() else {
            return false;
        };
        #[cfg(all(test, feature = "dev-crop-scene"))]
        if form.dev.back(window, cx) && crop_current {
            let id = form.id.clone();
            form.status.focus(window, cx);
            self.invalidate_crop_draw(&id, cx);
            return true;
        }
        match form.rotation.back(window) {
            rotation::Back::Restored if crop_current => {
                let id = form.id.clone();
                form.status.focus(window, cx);
                self.invalidate_crop_draw(&id, cx);
                cx.notify();
                return true;
            }
            rotation::Back::Waiting if crop_current || form.rotation.preserve_status() => {
                cx.notify();
                return true;
            }
            _ => {}
        }
        if form.pointer.as_mut().is_some_and(pointer::Pointer::abort) {
            cx.notify();
            return true;
        }
        if matches!(form.phase, CropPhase::Saving(_)) {
            // Keep the outcome visible: cancellation can't undo a link.
            form.stop.store(true, Ordering::Relaxed);
            cx.notify();
            return true;
        }
        let finished = matches!(form.phase, CropPhase::Finished { .. }) || form.rotation.finished();
        preview.crop.take();
        if finished {
            self.close_quick_preview(window, cx);
        } else {
            let target = self
                .visible_crop_control()
                .unwrap_or_else(|| self.preview_focus.clone());
            target.focus(window, cx);
            cx.notify();
        }
        true
    }

    fn reset_crop(
        &mut self,
        id: &Rc<()>,
        view: ResetView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(all(test, feature = "dev-crop-scene"))]
        if dev::fixture_mode(cx) {
            return;
        }
        if !window.is_window_active() || !self.current_crop() || self.preview_reader_busy {
            return;
        }
        let Some(form) = self
            .quick_preview
            .as_mut()
            .and_then(|preview| preview.crop.as_mut())
            .filter(|form| {
                Rc::ptr_eq(&form.id, id)
                    && matches!(form.phase, CropPhase::Edit)
                    && !form.stop.load(Ordering::Relaxed)
            })
        else {
            return;
        };
        match view {
            ResetView::Original(image)
                if image == form.source.id && form.can_reset_original(cx) => {}
            ResetView::Inspect(image)
                if cx.compositor_name() == "X11" && form.rotation.reset_inspect(image, window) => {}
            _ => return,
        }
        // This is draft state only. Keep the original receipt and name
        // intact, and never reuse a measured gesture or projected scene.
        if let Some(pointer) = form.pointer.as_mut() {
            pointer.invalidate();
        }
        form.ratio.edited();
        form.ratio.lock = None;
        form.replace_bounds(full_bounds(form.grid), cx);
        form.message = None;
        // Held activation must not fall through to Review or Save.
        form.status.focus(window, cx);
        cx.notify();
    }

    fn review_crop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(all(test, feature = "dev-crop-scene"))]
        if dev::fixture_mode(cx) {
            return;
        }
        let current = self.current_crop();
        if self.preview_reader_busy {
            return;
        }
        let Some(preview) = self.quick_preview.as_mut() else {
            return;
        };
        let Some(form) = preview
            .crop
            .as_mut()
            .filter(|f| matches!(f.phase, CropPhase::Edit) && f.rotation.original())
        else {
            return;
        };
        if form.pointer.as_ref().is_some_and(pointer::Pointer::editing) {
            return;
        }
        let result = (|| {
            if !current {
                return Err(STALE.into());
            }
            if !form.commit_locked_bounds(cx) {
                return Err(LOCK_BOUNDS.into());
            }
            let draft = form.draft(cx).ok_or(BOUNDS)?;
            let name = form.leaf.read(cx).submission().ok_or(NAME)?.to_owned();
            validate_crop_name(&name)?;
            Ok::<_, String>((draft, name))
        })();
        let (draft, name) = match result {
            Ok(value) => value,
            Err(error) => {
                form.message = Some(error);
                cx.notify();
                return;
            }
        };
        let Some(bound) = preview
            .crop_opener
            .as_mut()
            .and_then(|opener| opener.bound.take())
        else {
            return;
        };
        form.phase = CropPhase::Checking;
        form.message = None;
        form.ratio.close();
        form.crop = Some(draft.crop());
        form.status.focus(window, cx);
        let id = form.id.clone();
        let preview_id = preview.id;
        let stop = form.stop.clone();
        self.preview_reader_busy = true;
        let job = cx
            .background_executor()
            .spawn(async move { bound.review_crop(draft, &name, &stop) });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                this.preview_reader_busy = false;
                let current = this.current_crop();
                if let Some(form) = this
                    .quick_preview
                    .as_mut()
                    .filter(|p| p.id == preview_id)
                    .and_then(|p| p.crop.as_mut())
                    .filter(|f| Rc::ptr_eq(&f.id, &id) && matches!(f.phase, CropPhase::Checking))
                {
                    form.phase = match result {
                        Ok(reviewed) if current && !form.stop.load(Ordering::Relaxed) => {
                            CropPhase::Review(reviewed)
                        }
                        Err(error) if current => CropPhase::Finished {
                            message: error,
                            warning: true,
                        },
                        _ => CropPhase::Finished {
                            message: STALE.into(),
                            warning: true,
                        },
                    };
                    // Review completion must not turn the triggering key
                    // into Save or Cancel, even across X11 key repeats.
                    form.status.focus(window, cx);
                    cx.notify();
                }
                this.read_latest_preview(window, cx);
            });
        })
        .detach();
        cx.notify();
    }

    fn save_crop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(all(test, feature = "dev-crop-scene"))]
        if dev::fixture_mode(cx) {
            return;
        }
        if self.preview_reader_busy {
            return;
        }
        let current = self.current_crop();
        let Some(preview) = self.quick_preview.as_mut() else {
            return;
        };
        let Some(form) = preview
            .crop
            .as_mut()
            .filter(|f| matches!(f.phase, CropPhase::Review(_)) && f.rotation.original())
        else {
            return;
        };
        if !current || form.stop.load(Ordering::Relaxed) {
            form.phase = CropPhase::Finished {
                message: STALE.into(),
                warning: true,
            };
            form.status.focus(window, cx);
            cx.notify();
            return;
        }
        let CropPhase::Review(reviewed) = std::mem::replace(&mut form.phase, CropPhase::Checking)
        else {
            return;
        };
        let target = extract::visible_path(reviewed.destination());
        form.phase = CropPhase::Saving(target.clone());
        form.status.focus(window, cx);
        let origin = form.origin.clone();
        let stop = form.stop.clone();
        let id = form.id.clone();
        let preview_id = preview.id;
        self.preview_reader_busy = true;
        let job = cx
            .background_executor()
            .spawn(async move { reviewed.save(&stop) });
        cx.spawn_in(window, async move |browser, cx| {
            let result = job.await;
            let _ = browser.update_in(cx, |this, window, cx| {
                this.preview_reader_busy = false;
                if let Some(preview) = this.quick_preview.as_mut().filter(|p| p.id == preview_id)
                    && let Some(form) = preview.crop.as_mut()
                    && Rc::ptr_eq(&form.id, &id)
                    && matches!(form.phase, CropPhase::Saving(_))
                {
                    let (message, warning) = match result {
                        Ok(CropSaveOutcome::Created(path)) => {
                            preview.refresh_after_crop = Some(origin);
                            (format!("Created {}", extract::visible_path(&path)), false)
                        }
                        Ok(CropSaveOutcome::MayExist) => (
                            format!("A copy may exist at {target}. The final location or sync could not be verified. Check the folder before trying again."),
                            true,
                        ),
                        Err(error) => (error, true),
                    };
                    form.phase = CropPhase::Finished { message, warning };
                    form.status.focus(window, cx);
                    cx.notify();
                }
                this.read_latest_preview(window, cx);
            });
        }).detach();
        cx.notify();
    }

    pub(super) fn photo_crop_form(
        form: &Form,
        window: &Window,
        cx: &Context<Self>,
        stable: bool,
    ) -> Div {
        #[cfg(all(test, feature = "dev-crop-scene"))]
        if let Some(inspect) = dev::inspect(form, cx) {
            return inspect;
        }
        if let Some(rotated) = rotation::surface(form, window, cx, stable) {
            return rotated;
        }
        let palette = workspace_palette::get(cx);
        let edit = matches!(form.phase, CropPhase::Edit);
        let review = matches!(form.phase, CropPhase::Review(_));
        let file_action = edit || review;
        #[cfg(all(test, feature = "dev-crop-scene"))]
        let file_action = file_action && !dev::fixture_mode(cx);
        let back = form.back.clone();
        let action = form.action.clone();
        let rotate = edit.then(|| form.rotation.rotate_focus(cx)).flatten();
        let rotate_key = rotate.clone();
        let original_view = ResetView::Original(form.source.id);
        let reset_available = edit && form.can_reset_original(cx);
        let reset_key = reset_available.then(|| (form.reset.clone(), original_view));
        let mirror = rotate.is_some().then(|| form.id.clone());
        let mut focus: Vec<_> = if edit {
            form.fields
                .iter()
                .chain(std::iter::once(&form.leaf))
                .map(|field| field.read(cx).focus.clone())
                .collect()
        } else {
            vec![]
        };
        focus.extend(rotate.iter().cloned());
        focus.push(back.clone());
        if file_action {
            focus.push(action.clone());
        }
        if edit {
            focus.extend(form.ratio.focus_order(form.draft(cx)));
        }
        focus.extend(reset_key.iter().map(|(handle, _)| handle.clone()));
        let picture = if edit {
            form.draft(cx)
                .map(PhotoCrop::crop)
                .or_else(|| form.ratio.lock.map(|lock| lock.committed().bounds()))
        } else {
            form.crop
        };
        let pending_draw = form
            .pointer
            .as_ref()
            .and_then(|pointer| pointer.pending(window, form.source.id.0));
        let can_draw = form.ratio.lock.is_none() || form.draft(cx).is_some();
        let drawing = if edit && can_draw && !form.ratio.open() {
            pointer::Drawing::new(form, cx)
        } else {
            None
        };
        let idle_pointer = can_draw
            && form
                .pointer
                .as_ref()
                .is_some_and(|pointer| !pointer.editing());
        let form_id = form.id.clone();
        let mut body = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .key_context("PhotoCrop")
            .track_focus(&form.status)
            .on_key_down(
                cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                    let stroke = &event.keystroke;
                    #[cfg(all(test, feature = "dev-crop-scene"))]
                    if stroke.key == "q"
                        && !stroke.modifiers.modified()
                        && this.finish_dev_crop_scene(window, cx)
                    {
                        return;
                    }
                    if edit && this.crop_ratio_key(&form_id, event, window, cx) {
                        cx.stop_propagation();
                        return;
                    }
                    match stroke.key.as_str() {
                        "tab"
                            if !stroke.modifiers.alt
                                && !stroke.modifiers.control
                                && !stroke.modifiers.platform
                                && !stroke.modifiers.function =>
                        {
                            this.abort_crop_draw(&form_id, cx);
                            if edit
                                && let Some(form) = this
                                    .quick_preview
                                    .as_mut()
                                    .and_then(|preview| preview.crop.as_mut())
                                    .filter(|form| {
                                        Rc::ptr_eq(&form.id, &form_id)
                                            && matches!(form.phase, CropPhase::Edit)
                                            && form.rotation.original()
                                    })
                                && !form.commit_locked_bounds(cx)
                            {
                                cx.stop_propagation();
                                return;
                            }
                            let current = focus.iter().position(|item| item.is_focused(window));
                            let next = match current {
                                Some(index) if stroke.modifiers.shift => {
                                    (index + focus.len() - 1) % focus.len()
                                }
                                Some(index) => (index + 1) % focus.len(),
                                None if stroke.modifiers.shift => focus.len() - 1,
                                None => 0,
                            };
                            focus[next].focus(window, cx);
                        }
                        "escape" => {
                            this.back_from_crop(window, cx);
                        }
                        "enter" | "space"
                            if !stroke.modifiers.modified() && back.is_focused(window) =>
                        {
                            if !event.is_held {
                                this.back_from_crop(window, cx);
                            }
                        }
                        "enter" | "space"
                            if !stroke.modifiers.modified()
                                && rotate_key
                                    .as_ref()
                                    .is_some_and(|item| item.is_focused(window)) =>
                        {
                            if !event.is_held {
                                this.rotate_crop(window, cx);
                            }
                        }
                        "enter" | "space"
                            if !stroke.modifiers.modified() && action.is_focused(window) =>
                        {
                            if !event.is_held {
                                if edit {
                                    this.review_crop(window, cx);
                                }
                                if review {
                                    this.save_crop(window, cx);
                                }
                            }
                        }
                        "enter" | "space"
                            if !stroke.modifiers.modified()
                                && let Some((handle, view)) = &reset_key
                                && handle.is_rendered(window)
                                && handle.is_focused(window) =>
                        {
                            if !event.is_held {
                                this.reset_crop(&form_id, *view, window, cx);
                            }
                        }
                        "left" | "right" if stroke.modifiers.alt => {}
                        _ => return,
                    }
                    cx.stop_propagation();
                }),
            )
            .child(div().text_lg().child("Crop photo"));

        #[cfg(all(test, feature = "dev-crop-scene"))]
        if form.dev.ready() {
            body = body.child(
                button(cx, "fixture-rotate-crop", "Rotate 90° (fixture)")
                    .role(gpui::Role::Button)
                    .on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                        if event.click_count() == 1 {
                            this.start_dev_crop_scene(window, cx);
                        }
                    })),
            );
        }
        if edit || review {
            body = body.child(crop_picture(
                form.source.clone(),
                form.grid,
                picture,
                pending_draw,
                drawing,
                idle_pointer,
                #[cfg(all(test, feature = "dev-crop-scene"))]
                form.dev.original_paint(form, cx),
                cx,
            ));
        }
        if edit {
            let fields = div()
                .flex()
                .gap_2()
                .children(form.fields.iter().zip(LABELS).map(|(field, label)| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().text_color(rgb(palette.muted)).child(label))
                        .child(field.clone())
                }));
            let locked_preview = form
                .ratio
                .lock
                .filter(|state| state.pending().is_some())
                .and_then(|_| form.draft(cx))
                .map(|draft| {
                    let crop = draft.crop();
                    format!(" · locked preview {} × {}", crop.width, crop.height)
                })
                .unwrap_or_default();
            body = body
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette.muted))
                        .child(format!(
                            "{} · photo {} × {} pixels{}",
                            if form.pointer.is_some() {
                                "Drag to select, move inside, resize at handles, or enter bounds"
                            } else {
                                "Crop bounds"
                            },
                            form.grid.width,
                            form.grid.height,
                            locked_preview
                        )),
                )
                .child(fields)
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.muted))
                        .child("Output file name"),
                )
                .child(form.leaf.clone());
        }
        match &form.phase {
            CropPhase::Edit => {}
            CropPhase::Checking => {
                body = body.child(div().child("Checking the crop and destination…"))
            }
            CropPhase::Review(ready) => {
                let size = ready.size();
                body = body
                    .child(div().text_sm().child(format!(
                        "{} × {} pixels · PNG copy", size.width, size.height
                    )))
                    .child(div().text_sm().whitespace_normal().child(extract::visible_path(ready.destination())))
                    .child(div().text_xs().text_color(rgb(palette.muted)).child(
                        "The original stays unchanged. Existing files won’t be replaced. Source metadata isn’t copied."
                    ));
            }
            CropPhase::Saving(path) => {
                body = body.child(div().text_sm().whitespace_normal().child(
                    if form.stop.load(Ordering::Relaxed) {
                        "Stopping if the copy hasn’t been created yet…".into()
                    } else {
                        format!("Saving {path}…")
                    },
                ));
            }
            CropPhase::Finished { message, warning } => {
                body = body.child(
                    div()
                        .id("preview-crop-result")
                        .role(gpui::Role::Alert)
                        .text_sm()
                        .whitespace_normal()
                        .text_color(rgb(if *warning {
                            palette.warning()
                        } else {
                            palette.ink
                        }))
                        .child(message.clone()),
                );
            }
        }
        body.when_some(form.message.clone(), |body, error| {
            body.child(
                div()
                    .id("preview-crop-error")
                    .role(gpui::Role::Alert)
                    .text_color(rgb(palette.warning()))
                    .child(error),
            )
        })
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    button(
                        cx,
                        "preview-crop-back",
                        match form.phase {
                            CropPhase::Saving(_) => "Stop saving",
                            CropPhase::Finished { .. } => "Done",
                            _ => "Cancel",
                        },
                    )
                    .track_focus(&form.back)
                    .role(gpui::Role::Button)
                    .when(form.back.is_focused(window), |button| {
                        button.bg(rgb(palette.control_hover))
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.back_from_crop(window, cx);
                    })),
                )
                .when_some(rotate, |footer, focus| {
                    footer.child(
                        button(cx, "rotate-crop-clockwise", "Rotate 90°")
                            .track_focus(&focus)
                            .role(gpui::Role::Button)
                            .when(focus.is_focused(window), |b| {
                                b.bg(rgb(palette.control_hover))
                            })
                            .on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                                if rotation::single_left_click(event) {
                                    this.rotate_crop(window, cx);
                                }
                            })),
                    )
                })
                .when_some(mirror, |footer, id| {
                    let vertical_id = id.clone();
                    footer
                        .child(
                            button(cx, "flip-crop-horizontal", "Flip horizontal")
                                .role(gpui::Role::Button)
                                .on_click(cx.listener(
                                    move |this, event: &gpui::ClickEvent, window, cx| {
                                        if rotation::single_left_click(event) {
                                            this.flip_crop_horizontal(&id, window, cx);
                                        }
                                    },
                                )),
                        )
                        .child(
                            button(cx, "flip-crop-vertical", "Flip vertical")
                                .role(gpui::Role::Button)
                                .on_click(cx.listener(
                                    move |this, event: &gpui::ClickEvent, window, cx| {
                                        if rotation::single_left_click(event) {
                                            this.flip_crop_vertical(&vertical_id, window, cx);
                                        }
                                    },
                                )),
                        )
                })
                .when(file_action, |footer| {
                    footer.child(
                        button(
                            cx,
                            if edit {
                                "review-preview-crop"
                            } else {
                                "save-preview-crop"
                            },
                            if edit { "Review copy" } else { "Save copy" },
                        )
                        .track_focus(&form.action)
                        .role(gpui::Role::Button)
                        .bg(rgb(palette.accent_soft))
                        .when(form.action.is_focused(window), |button| {
                            button.bg(rgb(palette.control_hover))
                        })
                        .on_click(cx.listener(
                            move |this, event: &gpui::ClickEvent, window, cx| {
                                // A repeated click at the old Review position
                                // must not become a Save after state changes.
                                if event.click_count() != 1 {
                                    return;
                                }
                                if edit {
                                    this.review_crop(window, cx);
                                }
                                if review {
                                    this.save_crop(window, cx);
                                }
                            },
                        )),
                    )
                })
                .when(edit, |footer| {
                    footer.child(ratio::trigger(form, window, cx))
                })
                .when(edit, |footer| {
                    // Preserve footer geometry even during a pointer gesture
                    // or invalid numeric input, when Reset is unavailable.
                    footer.child(reset_button(
                        form,
                        original_view,
                        reset_available,
                        window,
                        cx,
                    ))
                }),
        )
        .when_some(
            edit.then(|| ratio::menu(form, cx)).flatten(),
            |body, menu| body.child(menu),
        )
    }
}

fn reset_button(
    form: &Form,
    view: ResetView,
    available: bool,
    window: &Window,
    cx: &Context<Browser>,
) -> Stateful<Div> {
    let key = match view {
        ResetView::Original(_) => "reset-original-crop",
        ResetView::Inspect(_) => "reset-transformed-crop",
    };
    if !available {
        return button_body(key, "Reset crop").opacity(0.45);
    }
    let id = form.id.clone();
    button(cx, key, "Reset crop")
        .track_focus(&form.reset)
        .role(gpui::Role::Button)
        .when(form.reset.is_focused(window), |b| {
            b.bg(rgb(workspace_palette::get(cx).control_hover))
        })
        .on_click(
            cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                if rotation::single_left_click(event) {
                    this.reset_crop(&id, view, window, cx);
                }
            }),
        )
}

fn crop_picture(
    source: Arc<RenderImage>,
    original: ImageSize,
    crop: Option<Crop>,
    pending_draw: Option<Crop>,
    drawing: Option<pointer::Drawing>,
    idle_pointer: bool,
    #[cfg(all(test, feature = "dev-crop-scene"))] dev_paint: Option<dev::Paint>,
    cx: &App,
) -> Div {
    let palette = workspace_palette::get(cx);
    let scrim = rgba(palette.scrim);
    let accent = rgb(palette.accent);
    let stage = div()
        .relative()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .bg(rgb(palette.canvas));
    let stage = if let Some(hook) = &drawing {
        hook.stage(stage)
    } else {
        stage
    };
    stage.child(
        canvas(
            move |bounds, window, _| {
                picture::fit_image_bounds(&source, bounds).map(|target| {
                    let grip = crop
                        .filter(|crop| idle_pointer && pointer::movable(original, *crop))
                        .and_then(|crop| {
                            let inside = pointer::projected(target, original, crop);
                            // Leave the visible stroke out of the affordance.
                            // Normal hitbox is cursor-only, does not occlude
                            // paint or the stage's real mouse-down handling.
                            let inset = px(0.5);
                            (inside.size.width > px(1.) && inside.size.height > px(1.)).then(|| {
                                window.insert_hitbox(
                                    Bounds::from_corners(
                                        point(inside.left() + inset, inside.top() + inset),
                                        point(inside.right() - inset, inside.bottom() - inset),
                                    ),
                                    gpui::HitboxBehavior::Normal,
                                )
                            })
                        });
                    let resize = crop
                        .filter(|_| idle_pointer)
                        .and_then(|crop| {
                            pointer::grips(target, original, crop, window.scale_factor())
                        })
                        .map(|all| {
                            all.map(|grip| {
                                (
                                    grip.cursor(),
                                    window.insert_hitbox(grip.hit, gpui::HitboxBehavior::Normal),
                                )
                            })
                        });
                    (source.clone(), target, grip, resize)
                })
            },
            move |bounds, measured, window, _cx| {
                #[cfg(all(test, feature = "dev-crop-scene"))]
                if let Some(dev) = &dev_paint {
                    dev.clear();
                }
                let Some((source, target, grip, resize)) = measured else {
                    if let Some(hook) = &drawing {
                        hook.paint(window, bounds, None);
                    }
                    return;
                };
                let image_id = source.id.0;
                #[cfg(all(test, feature = "dev-crop-scene"))]
                if let Some(dev) = &dev_paint
                    && dev.paint_rotated(window, _cx, bounds, target, scrim, accent)
                {
                    return;
                }
                let painted = window
                    .paint_image(bounds, target, Corners::all(px(0.)), source, 0, false)
                    .is_ok();
                let draw_stays_visible = drawing.as_ref().is_some_and(|hook| {
                    hook.paint(window, bounds, painted.then_some((target, image_id)))
                });
                if !painted {
                    return;
                }
                let mouse_enabled = drawing.as_ref().is_some_and(pointer::Drawing::has_fit);
                if mouse_enabled {
                    if let Some(grip) = grip {
                        window.set_cursor_style(gpui::CursorStyle::OpenHand, &grip);
                    }
                    if let Some(all) = resize {
                        for (cursor, hitbox) in all {
                            // The last matching cursor wins over OpenHand.
                            window.set_cursor_style(cursor, &hitbox);
                        }
                    }
                }
                let overlay = pending_draw.filter(|_| draw_stays_visible).or(crop);
                if let Some(crop) = overlay {
                    let selected = pointer::projected(target, original, crop);
                    let (left, right, top, bottom) = (
                        selected.left(),
                        selected.right(),
                        selected.top(),
                        selected.bottom(),
                    );
                    for (x1, y1, x2, y2) in [
                        (target.left(), target.top(), target.right(), top),
                        (target.left(), bottom, target.right(), target.bottom()),
                        (target.left(), top, left, bottom),
                        (right, top, target.right(), bottom),
                    ] {
                        if x2 > x1 && y2 > y1 {
                            window.paint_quad(gpui::fill(
                                Bounds::from_corners(point(x1, y1), point(x2, y2)),
                                scrim,
                            ));
                        }
                    }
                    window.paint_quad(
                        gpui::fill(selected, rgba(0))
                            .border_widths(px(1.))
                            .border_color(accent),
                    );
                    if mouse_enabled
                        && let Some(grips) =
                            pointer::grips(target, original, crop, window.scale_factor())
                    {
                        for grip in grips {
                            window.paint_quad(
                                gpui::fill(grip.mark(), accent)
                                    .border_widths(px(1.))
                                    .border_color(rgb(palette.canvas)),
                            );
                        }
                    }
                }
                #[cfg(all(test, feature = "dev-crop-scene"))]
                if let Some(dev) = &dev_paint {
                    dev.record(window, bounds, target, image_id, original, overlay);
                }
            },
        )
        .absolute()
        .inset_0(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_reset_is_exact_on_the_already_oriented_grid() {
        let oriented = ImageSize {
            width: 100,
            height: 140,
        };
        let reset = draft(oriented, full_bounds(oriented)).unwrap();
        assert_eq!([0, 0, 100, 140], lock_edit::values(reset.crop()));
        assert_eq!(reset.source_size(), oriented);
        assert!(reset.aspect().is_none());
    }

    #[test]
    fn numeric_bounds_are_exact_and_never_clamp_out_of_range_input() {
        let size = ImageSize {
            width: 9,
            height: 6,
        };
        let valid = Crop {
            x: 1,
            y: 2,
            width: 4,
            height: 2,
        };
        assert_eq!(draft(size, valid).unwrap().crop(), valid);
        for invalid in [
            Crop { x: 8, ..valid },
            Crop { width: 0, ..valid },
            Crop {
                y: u32::MAX,
                ..valid
            },
            Crop { height: 6, ..valid },
        ] {
            assert!(draft(size, invalid).is_none());
        }
    }
}
