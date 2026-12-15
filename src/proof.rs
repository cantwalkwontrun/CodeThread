use super::*;
use std::io::{self, Write};

const WIDTH: u32 = 512;
const HEIGHT: u32 = 320;
#[derive(Default)]
pub(super) struct Proof {
    origin: Option<[u32; 2]>,
    result: Option<(TextureHandle, Box<Scene>, u32, [u32; 2])>,
}

// Renderer::stream may split a frame at any byte. Only keep the intersecting
// spans of up to HEIGHT rows, never a full output-size image.
struct Crop {
    stride: usize,
    start: usize,
    width: usize,
    height: usize,
    consumed: usize,
    bytes: Vec<u8>,
}
impl Crop {
    fn new(width: u32, height: u32, [x, y]: [u32; 2]) -> Self {
        let stride = width as usize * 4;
        let w = width.min(WIDTH) as usize;
        let h = height.min(HEIGHT) as usize;
        Self {
            stride,
            start: y as usize * stride + x as usize * 4,
            width: w,
            height: h,
            consumed: 0,
            bytes: Vec::with_capacity(w * h * 4),
        }
    }
    fn image(self) -> Result<ColorImage, String> {
        if self.bytes.len() != self.width * self.height * 4 {
            return Err("Incomplete output crop".into());
        }
        Ok(ColorImage::from_rgba_unmultiplied(
            [self.width, self.height],
            &self.bytes,
        ))
    }
}
impl Write for Crop {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        let end = self.consumed + chunk.len();
        for row in self.consumed.saturating_sub(self.start) / self.stride..self.height {
            let left = self.start + row * self.stride;
            if left >= end {
                break;
            }
            let a = left.max(self.consumed);
            let b = (left + self.width * 4).min(end);
            if a < b {
                self.bytes
                    .extend_from_slice(&chunk[a - self.consumed..b - self.consumed]);
            }
        }
        self.consumed = end;
        Ok(chunk.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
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
        CollapsingHeader::new(name)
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
                        .add_enabled(shown.is_some(), Button::new("Render detail"))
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
                            let mut crop = Crop::new(scene.width, scene.height, origin);
                            Renderer::for_adapter(&scene.visual.gpu)?
                                .stream(&scene, frame, &mut crop, cancel)?;
                            Ok(ResultKind::Proof(crop.image()?, scene, frame))
                        });
                    }
                    let centre_button = ui.button("Centre crop");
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
            });
    }
}
#[test]
fn crop_handles_split_rows_and_non_aligned_chunks() {
    let mut crop = Crop::new(519, 325, [7, 5]);
    let bytes = (0..519 * 325 * 4)
        .map(|n| (n % 251) as u8)
        .collect::<Vec<_>>();
    for part in bytes.chunks(173) {
        crop.write_all(part).unwrap();
    }
    let expected = bytes
        .as_chunks::<{ 519 * 4 }>()
        .0
        .iter()
        .skip(5)
        .flat_map(|row| row[28..].iter().copied())
        .collect::<Vec<_>>();
    assert_eq!(crop.bytes.len(), 512 * 320 * 4);
    assert!(crop.bytes == expected);
    assert_eq!(crop.image().unwrap().resolution(), [512, 320]);
    let mut small = Crop::new(64, 64, [0, 0]);
    small.write_all(&bytes[..64 * 64 * 4]).unwrap();
    assert_eq!(small.image().unwrap().resolution(), [64, 64]);
}
