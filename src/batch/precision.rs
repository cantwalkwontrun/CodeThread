//! OpenEXR v2 single-part uncompressed scanlines. Emit offsets up front to
//! keep peak host memory independent of frame height, including on tiled renders.
use crate::{export, gpu::Renderer, scene::Scene};
use std::{
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) fn render(
    path: &Path,
    s: &Scene,
    r: &mut Renderer,
    frame: u32,
    cancel: &AtomicBool,
    hdr: bool,
) -> Result<(), String> {
    s.validate()?;
    render_validated(path, s, r, frame, cancel, hdr)
}
pub(super) fn render_validated(
    path: &Path,
    s: &Scene,
    r: &mut Renderer,
    frame: u32,
    cancel: &AtomicBool,
    hdr: bool,
) -> Result<(), String> {
    if cancel.load(Ordering::Acquire) {
        return Err("Export cancelled".into());
    }
    export::write_new(path, |file| {
        let mut buf = io::BufWriter::with_capacity(256 * 1024, file);
        if hdr {
            let mut out = Exr::new(&mut buf, s.width, s.height).map_err(|e| e.to_string())?;
            r.stream_precision_validated(s, frame, &mut out, cancel, true)?;
            if out.y != s.height || !out.line.is_empty() {
                return Err("Incomplete EXR scanlines".into());
            }
        } else {
            let mut enc = png::Encoder::new(&mut buf, s.width, s.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Sixteen);
            let mut w = enc.write_header().map_err(|e| e.to_string())?;
            {
                let mut stream = w.stream_writer().map_err(|e| e.to_string())?;
                r.stream_precision_validated(s, frame, &mut stream, cancel, false)?;
                stream.finish().map_err(|e| e.to_string())?;
            }
            w.finish().map_err(|e| e.to_string())?;
        }
        buf.flush().map_err(|e| e.to_string())?;
        if cancel.load(Ordering::Acquire) {
            Err("Export cancelled".into())
        } else {
            Ok(())
        }
    })
}

struct Exr<W> {
    out: W,
    stride: usize,
    y: u32,
    line: Vec<u8>,
    planes: Vec<u8>,
}
impl<W: Write> Exr<W> {
    fn new(mut out: W, width: u32, height: u32) -> io::Result<Self> {
        let header = header(width, height);
        out.write_all(&header)?;
        let stride = width as usize * 8;
        let first = header.len() as u64 + 8 * u64::from(height);
        for y in 0..u64::from(height) {
            out.write_all(&(first + y * (stride as u64 + 8)).to_le_bytes())?;
        }
        Ok(Self {
            out,
            stride,
            y: 0,
            line: Vec::with_capacity(stride),
            planes: vec![0; stride],
        })
    }
}

impl<W: Write> Write for Exr<W> {
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = buf.len().min(self.stride - self.line.len());
        self.line.extend_from_slice(&buf[..n]);
        if self.line.len() == self.stride {
            self.out.write_all(&self.y.to_le_bytes())?;
            self.out.write_all(&(self.stride as u32).to_le_bytes())?;
            for (plane, c) in self
                .planes
                .chunks_exact_mut(self.stride / 4)
                .zip([6, 4, 2, 0])
            {
                for (sample, rgba) in plane
                    .as_chunks_mut::<2>()
                    .0
                    .iter_mut()
                    .zip(self.line.as_chunks::<8>().0)
                {
                    sample.copy_from_slice(&rgba[c..c + 2]);
                }
            }
            self.out.write_all(&self.planes)?;
            self.line.clear();
            self.y += 1;
        }
        Ok(n)
    }
}

#[test]
fn exr_handles_arbitrary_chunk_boundaries() {
    let mut bytes = vec![];
    let mut writer = Exr::new(&mut bytes, 2, 2).unwrap();
    writer.write_all(&[1, 0, 2]).unwrap();
    writer
        .write_all(&[0, 3, 0, 4, 0, 5, 0, 6, 0, 7, 0, 8, 0])
        .unwrap();
    writer.write_all(&[0; 16]).unwrap();
    assert_eq!(writer.y, 2);
    let offset = bytes.len() - 48;
    assert_eq!(
        bytes[offset - 16..offset - 8],
        (offset as u64).to_le_bytes()
    );
    assert_eq!(
        bytes[offset - 8..offset],
        (offset as u64 + 24).to_le_bytes()
    );
    assert_eq!(
        bytes[offset + 8..offset + 24],
        [4, 0, 8, 0, 3, 0, 7, 0, 2, 0, 6, 0, 1, 0, 5, 0]
    );
}

// Recovery must verify both windows, channel order and encoding. Width
// and height are not uniquely recoverable from the scanline file length.
pub(super) fn header(width: u32, height: u32) -> Vec<u8> {
    let mut header = Vec::from([0x76, 0x2f, 0x31, 0x01, 2, 0, 0, 0]);
    let mut attr = |name: &str, kind: &str, value: &[u8]| {
        header.extend(format!("{name}\0{kind}\0").bytes());
        header.extend((value.len() as u32).to_le_bytes());
        header.extend(value);
    };
    let mut ch = vec![];
    for name in b"ABGR" {
        ch.extend([*name, 0]);
        for i in [1u32, 0, 1, 1] {
            ch.extend(i.to_le_bytes());
        }
    }
    ch.push(0);
    attr("channels", "chlist", &ch);
    attr("compression", "compression", &[0]);
    let bounds: Vec<_> = [0, 0, width - 1, height - 1]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    attr("dataWindow", "box2i", &bounds);
    attr("displayWindow", "box2i", &bounds);
    attr("lineOrder", "lineOrder", &[0]);
    attr("pixelAspectRatio", "float", &1f32.to_le_bytes());
    attr("screenWindowCenter", "v2f", &[0; 8]);
    attr("screenWindowWidth", "float", &1f32.to_le_bytes());
    header.push(0);
    header
}
