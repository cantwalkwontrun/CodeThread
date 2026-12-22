use super::*;

const WIDTH: u32 = 512;
const HEIGHT: u32 = 320;
#[derive(Default)]
pub(super) struct Proof {
    origin: Option<[u32; 2]>,
    result: Option<(TextureHandle, Box<Scene>, u32, [u32; 2])>,
}

impl Studio {
    pub(super) fn proof_ready(
        &mut self,
        ctx: &Context,
        image: ColorImage,
        scene: Box<Scene>,
        frame: u32,
    ) {
        let Some(origin) = self.proof.origin else {
            return;
        };
        let texture = ctx.load_texture("Output detail", image, TextureOptions::NEAREST);
        self.proof.result = Some((texture, scene, frame, origin));
        self.note(Ok("Full-resolution detail ready in Output.".into()));
    }
    pub(super) fn proof_ui(&mut self, ui: &mut Ui, scene: &Scene) {
        let name = "Output detail · 1:1";
        let show = target(ui) == Some(name);
        CollapsingHeader::new((Icon::Lens.atom(),name))
            .open(show.then_some(true))
            .show(ui, |ui| {
                if show {
                    let control = if scene.width > WIDTH {
                        "Crop X"
                    } else if scene.height > HEIGHT {
                        "Crop Y"
                    } else {
                        "Centre crop"
                    };
                    ui.data_mut(|d| d.insert_temp(Id::unique("settings-target"), control));
                }
                let bounds = [
                    scene.width.saturating_sub(WIDTH),
                    scene.height.saturating_sub(HEIGHT),
                ];
                let centre = bounds.map(|v| v / 2);
                let mut origin = self.proof.origin.unwrap_or(centre);
                ui.small(
                "Inspect the visible frame before encoding. X and Y set the top-left output pixel.",
            );
                for i in 0..2 {
                    origin[i] = origin[i].min(bounds[i]);
                    if bounds[i] > 0 {
                        value_reset(
                            ui,
                            ["Crop X", "Crop Y"][i],
                            &mut origin[i],
                            0..=bounds[i],
                            centre[i],
                        );
                    }
                }
                let ready = self.export_ready() && scene.validate().is_ok();
                let shown = self
                    .displayed_frame(scene)
                    .filter(|&f| ready && (self.playing || f == self.frame()));
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(shown.is_some(), Button::new("Render detail")).on_hover_text("Render the selected area of the displayed frame at output resolution.")
                        .on_disabled_hover_text(
                            "Wait for the current preview and resolve any output errors.",
                        )
                        .clicked()
                        && let Some(frame) = shown
                    {
                        self.seek_frame(frame);
                        let scene = Box::new(scene.clone());
                        self.proof.result = None;
                        self.proof.origin = Some(origin);
                        self.start(ui.ctx(), "Rendering detail", 0, move |_, cancel| {
                            let (w,h)=(scene.width.min(WIDTH),scene.height.min(HEIGHT));
                            let data = Renderer::for_adapter(&scene.visual.gpu)?.proof(&scene,frame,cancel,[origin[0],origin[1],w,h])?;
                            let image = ColorImage::from_rgba_unmultiplied([w as usize,h as usize],&data);
                            Ok(ResultKind::Proof(image, scene, frame))
                        });
                    }
                    let centre_button = ui.button("Centre crop").on_hover_text("Move the inspection area to the middle of the frame.");
                    reveal(&centre_button, "Centre crop");
                    if centre_button.clicked() {
                        origin = centre;
                    }
                });
                self.proof.origin = Some(origin);
                if let Some((tex, snapshot, frame, pos)) = &self.proof.result {
                    if shown != Some(*frame)
                        || *pos != origin
                        || !Arc::ptr_eq(&snapshot.workflow.profile, &scene.workflow.profile)
                        || snapshot.as_ref() != scene
                    {
                        ui.small("Detail out of date. Render again to inspect the new view.");
                        return;
                    }
                    let [w, h] = tex.resolution();
                    ui.label(format!("Frame {frame} · {w} × {h} pixels"));
                    ScrollArea::horizontal()
                        .id_salt("native detail")
                        .show(ui, |ui| {
                            let size = tex.resolution_vec2() / ui.ctx().pixels_per_point();
                            ui.add(
                                Image::new((tex.id(), size))
                                    .alt_text("Full-resolution output crop"),
                            );
                        });
                }
            }).header_response.on_hover_text("Inspect a small area at final output resolution, one image pixel per output pixel.");
    }
}
