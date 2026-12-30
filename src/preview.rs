//! GPU preview request lifecycle, source invalidation and presentation.
use super::*;

type FrameResult = Result<ColorImage, String>;
type ThumbnailRequest = (mpsc::Sender<FrameResult>, Arc<AtomicBool>);
type FrameRequest = (Scene, u32, Context, Option<ThumbnailRequest>);
pub(super) struct PreviewWorker {
    pub(super) tx: mpsc::Sender<FrameRequest>,
    rx: mpsc::Receiver<(FrameResult, Duration)>,
    pub(super) busy: bool,
    #[cfg(test)]
    synchronous: bool,
    #[cfg(test)]
    worker: Option<std::thread::JoinHandle<()>>,
}
#[cfg(test)]
impl Drop for PreviewWorker {
    fn drop(&mut self) {
        // Finish renderer teardown before the test releases its adapter guard.
        let (closed, _) = mpsc::channel();
        self.tx = closed;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
impl PreviewWorker {
    pub(super) fn new() -> Self {
        let (tx, req) = mpsc::channel::<FrameRequest>();
        let (reply, rx) = mpsc::channel();
        let _worker = std::thread::spawn(move || {
            let mut renderer = None;
            let mut adapter = String::new();
            while let Ok((scene, frame, ctx, thumbnail)) = req.recv() {
                let normal = AtomicBool::new(false);
                let cancel = thumbnail
                    .as_ref()
                    .map_or(&normal, |(_, flag)| flag.as_ref());
                if cancel.load(Ordering::Relaxed) {
                    continue;
                }
                let start = Instant::now();
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    if adapter != scene.visual.gpu {
                        adapter.clone_from(&scene.visual.gpu);
                        renderer = None;
                    }
                    match renderer.get_or_insert_with(|| Renderer::for_adapter(&adapter)) {
                        Ok(r) => r
                            .draw_cancellable_preview(&scene, frame, cancel)
                            .map(|data| {
                                ColorImage::from_rgba_unmultiplied(
                                    [scene.width as usize, scene.height as usize],
                                    &data,
                                )
                            }),
                        Err(e) => Err(e.clone()),
                    }
                }))
                .unwrap_or_else(|_| {
                    renderer = None;
                    Err("Preview renderer stopped unexpectedly. Retry preview.".into())
                });
                if let Some((out, _)) = thumbnail {
                    let _ = out.send(result);
                } else if reply.send((result, start.elapsed())).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
        });
        Self {
            tx,
            rx,
            busy: false,
            #[cfg(test)]
            synchronous: true,
            #[cfg(test)]
            worker: Some(_worker),
        }
    }
    pub(super) fn poll(&mut self) -> Option<(FrameResult, Duration)> {
        if !self.busy {
            return None;
        }
        #[cfg(test)]
        if self.synchronous {
            self.busy = false;
            return Some(
                self.rx
                    .recv_timeout(Duration::from_secs(20))
                    .unwrap_or_else(|_| (Err("Preview timeout".into()), Duration::ZERO)),
            );
        }
        let response = match self.rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(_) => (Err("Preview worker stopped".into()), Duration::ZERO),
        };
        self.busy = false;
        Some(response)
    }
}
impl Studio {
    fn clear_preview(&mut self) {
        self.cache = None;
        self.texture = None;
        self.presented = None;
        self.displayed = None;
    }
    fn draw_texture(&mut self, ui: &mut Ui) {
        let rect = ui.max_rect();
        let size = self.preview_size;
        if let Some(tex) = &self.texture {
            let zoom = if self.cinema || self.take.is_some() || self.desk.focus {
                1.
            } else {
                ui.data(|d| d.get_temp::<u32>(Id::unique("preview-zoom")))
                    .unwrap_or(100) as f32
                    / 100.
            };
            let scale = (rect.width() / size.x).min(rect.height() / size.y) * zoom;
            let dpi = ui.ctx().pixels_per_point();
            let extent = (size * scale * dpi).round() / dpi;
            let top_left = ((rect.center() - extent * 0.5).to_vec2() * dpi).round() / dpi;
            let dst = Rect::from_min_size(top_left.to_pos2(), extent);
            ui.painter().with_clip_rect(rect).image(
                tex.id(),
                dst,
                Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                Color32::WHITE,
            );
            self.preview_gestures(ui, dst.intersect(rect));
        }
    }
    // Work in physical pixels. At 2x an aligned bilinear lookup averages
    // exactly four adjacent texels, even at fractional desktop DPI scales.
    // Resolve the source before applying viewport-only scaling.
    pub(super) fn render_scene(&self) -> Scene {
        let Some(w) = self.preview_import() else {
            return self.scene.clone();
        };
        let mut cache = self.resolved.borrow_mut();
        if let Some((base, rendered)) = cache.as_ref()
            && Arc::ptr_eq(&base.workflow.profile, &self.scene.workflow.profile)
            && Arc::ptr_eq(&rendered.workflow.profile, &w.profile)
            && base == &self.scene
        {
            return rendered.clone();
        }
        let mut scene = self.scene.clone();
        Self::map_import(&mut scene, w.clone(), self.refresh);
        *cache = Some((self.scene.clone(), scene.clone()));
        scene
    }
    #[cfg(test)]
    pub(super) fn preview_scene(&self) -> Scene {
        self.resize_preview(self.desk.with_draft(self.render_scene()), 4096)
    }
    pub(super) fn resize_preview(&self, mut scene: Scene, texture_limit: usize) -> Scene {
        let source = vec2(scene.width as f32, scene.height as f32);
        let fit = self.preview_pixels / source;
        let size = (source * fit.x.min(fit.y)).round().max(Vec2::splat(1.));
        let constrained = self.playing && self.desk.adaptive && !self.cinema && self.take.is_none();
        let limit = if self.batch.active() && !self.cinema {
            640.
        } else if constrained {
            self.desk.limit as f32
        } else {
            4096.
        };
        let max_scale = (limit / size.max_elem()).min((9_437_184.0 / (size.x * size.y)).sqrt());
        let double = (!self.playing || self.desk.smooth_playback) && max_scale >= 2.;
        let target = size * if double { 2. } else { max_scale.min(1.) };
        let target = target * (texture_limit as f32 / target.max_elem()).min(1.);
        scene.width = (target.x.round() as u32).max(1);
        scene.height = (target.y.round() as u32).max(1);
        scene
    }
    fn intermediate_zoom(&self, issued: &Scene, target: &Scene) -> bool {
        if self.zoom_motion.is_none() {
            return false;
        }
        // A slower GPU may finish several UI ticks behind the wheel. Allow only
        // zoom to differ and keep the exact presented scene for export checks.
        let mut at_target = issued.clone();
        at_target.camera.view[2] = target.camera.view[2];
        at_target == *target
    }
    fn poll_visible(&mut self, target: &Scene, frame: u32) -> Option<FrameResult> {
        let (reply, elapsed) = self.preview_worker.poll()?;
        let (issued, index) = self.cache.as_ref()?;
        // A playing preview may trail the transport. A paused seek or a
        // source change must never present the previous request as current.
        if !Arc::ptr_eq(&issued.workflow.profile, &target.workflow.profile)
            || (issued != target && !self.drag_preview && !self.intermediate_zoom(issued, target))
            || (!self.playing && *index != frame)
        {
            self.cache = None;
            return None;
        }
        if reply.is_ok() {
            self.presented = Some(issued.clone());
            self.displayed = Some((*index, self.issued_size));
            if self.desk.adaptive
                && self.take.is_none()
                && self.playing
                && !self.cinema
                && !self.batch.active()
            {
                self.desk.observe_preview(elapsed);
            }
        }
        Some(reply)
    }
    pub(super) fn preview(&mut self, ui: &mut Ui) {
        let source = self.desk.with_draft(self.render_scene());
        if self
            .presented
            .as_ref()
            .is_some_and(|old| !Arc::ptr_eq(&old.workflow.profile, &source.workflow.profile))
        {
            self.clear_preview();
        }
        if self.desk.suspend && !ui.ctx().input(|i| i.focused) && self.take.is_none() {
            self.draw_texture(ui);
            return;
        }
        if !self.gallery_visible() {
            self.desk.leave_gallery();
        }
        if self.gallery_visible() {
            self.gallery(ui);
            return;
        }

        if source.validate().is_err() {
            if self.cinema {
                self.toggle(ui.ctx());
                return;
            }
            self.draw_texture(ui);
            ui.colored_label(AMBER, "Preview on hold  ·  showing last valid frame");
            return;
        }
        self.preview_pixels = ui.max_rect().size() * ui.ctx().pixels_per_point();
        let output_size = [source.width, source.height];
        let mut s = self.resize_preview(source, ui.input(|i| i.max_texture_side));
        s.preview_repository = Self::repository_highlight(ui.ctx(), &s.workflow);
        let frame = self.frame();
        self.drag_preview = ui.ctx().dragged_id().is_some();
        let result = self.poll_visible(&s, frame);
        if !self.preview_worker.busy
            && self.cache.as_ref().is_none_or(|(old, i)| {
                !Arc::ptr_eq(&old.workflow.profile, &s.workflow.profile)
                    || self.issued_size != output_size
                    || old != &s
                    || frame != *i
            })
        {
            if self
                .preview_worker
                .tx
                .send((s.clone(), frame, ui.ctx().clone(), None))
                .is_ok()
            {
                self.preview_worker.busy = true;
                self.issued_size = output_size;
                #[cfg(test)]
                let submitted = s.clone();
                #[cfg(not(test))]
                let submitted = s;
                self.cache = Some((submitted, frame));
            } else {
                self.preview_error = Some("GPU preview unavailable".into());
                self.playing = false;
            }
        }
        #[cfg(test)]
        let result = result.or_else(|| self.poll_visible(&s, frame));
        if let Some(reply) = result {
            match reply {
                Ok(image) => {
                    self.preview_error = None;
                    ui.ctx().request_repaint();
                    self.preview_size =
                        vec2(image.resolution()[0] as f32, image.resolution()[1] as f32);
                    if let Some(t) = &mut self.texture {
                        t.set(image, TextureOptions::LINEAR);
                    } else {
                        self.texture = Some(ui.ctx().load_texture(
                            "Weave",
                            image,
                            TextureOptions::LINEAR,
                        ));
                    }
                }
                Err(e) => {
                    self.preview_error = Some(e);
                    self.playing = false;
                }
            }
        }
        self.draw_texture(ui);
        if self.preview_error.is_some() && self.cinema {
            self.toggle(ui.ctx());
            return;
        }
        if let Some(e) = &self.preview_error {
            ui.colored_label(AMBER, format!("Preview stopped · {e}"));
            if ui
                .button("Retry preview")
                .on_hover_text("Attempt to render the preview again with the current settings.")
                .clicked()
            {
                self.preview_worker = PreviewWorker::new();
                self.clear_preview();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retry_clears_texture_and_identity_together() {
        let mut studio = Studio::new().unwrap();
        let ctx = Context::default();
        studio.texture = Some(ctx.load_texture(
            "old",
            ColorImage::filled([1, 1], Color32::WHITE),
            TextureOptions::LINEAR,
        ));
        studio.presented = Some(studio.scene.clone());
        studio.clear_preview();
        assert!(studio.texture.is_none() && studio.presented.is_none());
    }
    #[test]
    fn delayed_preview_never_replaces_a_new_source_or_seek() {
        let mut a = Studio::new().unwrap();
        let (reply, rx) = mpsc::channel();
        a.preview_worker.rx = rx;
        a.preview_worker.synchronous = false;
        let scene = a.scene.clone();
        let push = |a: &mut Studio, frame| {
            a.cache = Some((scene.clone(), frame));
            a.preview_worker.busy = true;
            assert!(a.poll_visible(&scene, frame).is_none());
            reply
                .send((
                    Ok(ColorImage::filled([1, 1], Color32::WHITE)),
                    Duration::from_millis(10),
                ))
                .unwrap();
        };
        push(&mut a, 0);
        let mut identical = scene.clone();
        Arc::make_mut(&mut identical.workflow.profile);
        assert_eq!(scene, identical);
        assert!(a.poll_visible(&identical, 0).is_none());
        assert!(a.cache.is_none());
        push(&mut a, 0);
        let mut b = scene.clone();
        b.workflow = activity::from_text("changed").unwrap();
        assert!(a.poll_visible(&b, 0).is_none());
        assert!(a.presented.is_none());
        push(&mut a, 0);
        assert!(a.poll_visible(&scene, 1).is_none());
        let mut zoomed = scene.clone();
        zoomed.camera.view[2] =
            motion::ZoomMotion::step(&mut a.zoom_motion, scene.camera.view[2], 0.2, 0., false);
        push(&mut a, 1);
        assert!(a.poll_visible(&zoomed, 1).unwrap().is_ok());
        zoomed.exposure += 0.1;
        push(&mut a, 1);
        assert!(a.poll_visible(&zoomed, 1).is_none());
        a.zoom_motion = None;
        push(&mut a, 1);
        assert!(a.poll_visible(&scene, 1).unwrap().is_ok());
        assert_eq!(a.presented, Some(scene.clone()));
        a.drops.push("one.rs".into());
        a.drops.push("two.rs".into());
        a.cinema = true;
        assert!(!a.can_choose_drop());
        a.cinema = false;
        assert!(a.can_choose_drop());
        assert_eq!(a.drops.len(), 2);
        a.issued_size = [scene.width, scene.height];
        a.playing = true;
        push(&mut a, 4);
        assert!(a.poll_visible(&scene, 7).unwrap().is_ok());
        a.texture = Some(Context::default().load_texture(
            "test",
            ColorImage::filled([1, 1], Color32::BLACK),
            TextureOptions::LINEAR,
        ));
        assert_eq!(a.displayed_frame(&scene), Some(4));
        assert_eq!(a.displayed_frame(&identical), None);
        let mut resized = scene.clone();
        resized.width *= 2;
        assert_eq!(a.displayed_frame(&resized), None);
    }
}
