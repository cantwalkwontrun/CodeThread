use base64::{Engine, engine::general_purpose::STANDARD};
use image::{DynamicImage, ImageDecoder, ImageReader, RgbaImage};
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::Arc};
#[derive(Default, Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub enum Background {
    #[default]
    Vignette,
    Solid,
    Picture,
    Transparent,
}
#[derive(Default, Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub enum Fit {
    #[default]
    Cover,
    Contain,
    Stretch,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Picture {
    source: Arc<Vec<u8>>,
    pixels: Arc<RgbaImage>,
}
impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture {:?}", self.pixels.dimensions())
    }
}
impl PartialEq for Picture {
    fn eq(&self, b: &Self) -> bool {
        Arc::ptr_eq(&self.source, &b.source) || self.source == b.source
    }
}
impl From<Picture> for String {
    fn from(value: Picture) -> String {
        STANDARD.encode(&*value.source)
    }
}
impl TryFrom<String> for Picture {
    type Error = String;
    fn try_from(value: String) -> Result<Self, String> {
        Self::decode(STANDARD.decode(value).map_err(|e| e.to_string())?)
    }
}
impl Picture {
    pub fn load(path: &Path) -> Result<Self, String> {
        if path.metadata().map_err(|e| e.to_string())?.len() > 134217728 {
            return Err("Choose a picture under 128 MiB.".into());
        }
        Self::decode(std::fs::read(path).map_err(|e| e.to_string())?)
    }
    fn decode(src: Vec<u8>) -> Result<Self, String> {
        if src.len() > 134217728 {
            return Err("Image exceeds 128 MiB".into());
        }
        let mut reader = ImageReader::new(std::io::Cursor::new(&src))
            .with_guessed_format()
            .map_err(|e| e.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(32768);
        limits.max_image_height = Some(32768);
        limits.max_alloc = Some(768 * 1024 * 1024);
        reader.limits(limits.clone());
        let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
        let (width, height) = decoder.dimensions();
        if width == 0 || height == 0 {
            return Err("Empty picture".into());
        }
        // Match ImageReader::decode's allocation checks and account for conversion to RGBA.
        let rgba_bytes = u64::from(width) * u64::from(height) * 4;
        limits
            .reserve(decoder.total_bytes().max(rgba_bytes))
            .map_err(|e| e.to_string())?;
        decoder.set_limits(limits).map_err(|e| e.to_string())?;
        let orientation = decoder.orientation().map_err(|e| e.to_string())?;
        let mut decoded = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
        decoded.apply_orientation(orientation);
        let mut image = decoded.into_rgba8();
        // Filter premultiplied pixels so RGB under transparent edges cannot bleed.
        // Keep the original encoded bytes for lossless scene round trips.
        for pixel in image.pixels_mut() {
            let alpha = u16::from(pixel[3]);
            if alpha != 255 {
                for channel in &mut pixel.0[..3] {
                    *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
                }
            }
        }
        Ok(Self {
            source: Arc::new(src),
            pixels: Arc::new(image),
        })
    }
    pub fn blend(&self, s: &crate::scene::Scene, data: &mut [u8], x: i32, y: i32, w: u32) {
        let (iw, ih) = self.pixels.dimensions();
        let (sx, sy) = (iw as f32 / s.width as f32, ih as f32 / s.height as f32);
        let (sx, sy) = match s.fit {
            Fit::Cover => (sx.min(sy), sx.min(sy)),
            Fit::Contain => (sx.max(sy), sx.max(sy)),
            Fit::Stretch => (sx, sy),
        };
        for (j, row) in data.chunks_exact_mut(w as usize * 4).enumerate() {
            let v = (y as f32 + j as f32 + 0.5 - s.height as f32 * 0.5) * sy + ih as f32 * 0.5;
            for (i, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let u = (x as f32 + i as f32 + 0.5 - s.width as f32 * 0.5) * sx + iw as f32 * 0.5;
                let tex = if u >= 0. && v >= 0. && u < iw as f32 && v < ih as f32 {
                    image::imageops::interpolate_bilinear(
                        &*self.pixels,
                        (u - 0.5).clamp(0., (iw - 1) as f32),
                        (v - 0.5).clamp(0., (ih - 1) as f32),
                    )
                    .unwrap_or(image::Rgba([0; 4]))
                    .0
                } else {
                    [0; 4]
                };
                let alpha = p[3] as f32 / 255.;
                let mix = tex[3] as f32 / 255. * s.picture_opacity;
                for c in 0..3 {
                    let bg =
                        s.palette[0][c] as f32 * (1. - mix) + tex[c] as f32 * s.picture_opacity;
                    p[c] = (bg * (1. - alpha) + p[c] as f32 * alpha).round() as u8;
                }
                p[3] = 255;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::Scene;
    use image::{
        ExtendedColorType, ImageEncoder, codecs::jpeg::JpegEncoder, codecs::png::PngEncoder,
    };

    #[test]
    fn transparent_rgb_cannot_tint_scaled_picture() {
        let mut scene = Scene {
            width: 320,
            height: 180,
            fit: Fit::Stretch,
            picture_opacity: 0.5,
            ..Scene::default()
        };
        scene.palette[0] = [0, 100, 0];
        for (alpha, blue, expected) in [
            (255, 0, [64, 75, 0, 255]),
            (255, 255, [64, 75, 0, 255]),
            (128, 255, [32, 87, 0, 255]),
        ] {
            let mut bytes = Vec::new();
            PngEncoder::new(&mut bytes)
                .write_image(
                    &[255, 0, 0, alpha, 0, 0, blue, 0],
                    2,
                    1,
                    ExtendedColorType::Rgba8,
                )
                .unwrap();
            let picture = Picture::decode(bytes).unwrap();
            let mut pixel = [0; 4];
            picture.blend(&scene, &mut pixel, 159, 0, 1);
            assert_eq!(pixel, expected);
        }
    }

    #[test]
    fn exif_rotation_is_applied_once_across_scene_roundtrip() {
        let mut bytes = Vec::new();
        let mut jpeg = JpegEncoder::new_with_quality(&mut bytes, 100);
        // Big-endian TIFF IFD with a single EXIF Orientation = 6 (90° clockwise).
        jpeg.set_exif_metadata(vec![
            77, 77, 0, 42, 0, 0, 0, 8, 0, 1, 1, 18, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0,
        ])
        .unwrap();
        let row = [[255, 0, 0].repeat(8), [0, 255, 0].repeat(8)].concat();
        jpeg.encode(&row.repeat(8), 16, 8, ExtendedColorType::Rgb8)
            .unwrap();
        let picture = Picture::decode(bytes.clone()).unwrap();
        let restored: Picture =
            serde_json::from_str(&serde_json::to_string(&picture).unwrap()).unwrap();
        for image in [picture, restored] {
            assert_eq!(*image.source, bytes);
            assert_eq!(image.pixels.dimensions(), (8, 16));
            assert!(image.pixels.get_pixel(4, 0)[0] > 240);
            assert!(image.pixels.get_pixel(4, 15)[1] > 240);
        }
    }
}
