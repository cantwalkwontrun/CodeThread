//! Single-line labels. Keep source text in logical order until the final shape.
use super::{Pen, face};
use harfrust::{Buffer, Direction, Font, Script, ShapeOptions, ShaperFont};
use skrifa::{
    FontRef, MetadataProvider,
    instance::{LocationRef, Size},
    outline::DrawSettings,
};
use std::{cell::RefCell, collections::VecDeque, sync::LazyLock};
use tiny_skia::{Path, PathBuilder};
use unicode_bidi::BidiInfo;
use unicode_segmentation::UnicodeSegmentation;

struct Typeface {
    outline: FontRef<'static>,
    shaper: Font,
}
static FACES: LazyLock<Vec<(usize, Typeface)>> = LazyLock::new(|| {
    (0..4)
        .filter_map(|i| {
            let data = face(i)?;
            Some((
                i,
                Typeface {
                    outline: FontRef::new(data).ok()?,
                    shaper: Font::new(data, 0)?,
                },
            ))
        })
        .collect()
});

fn choose(index: usize, cluster: &str) -> usize {
    // A combining character must stay in the same font as its base.
    let supported = |font: &Typeface| {
        let map = font.outline.charmap();
        cluster.chars().all(|c| {
            matches!(c,'\u{200c}'|'\u{200d}'|'\u{fe00}'..='\u{fe0f}'|'\u{e0100}'..='\u{e01ef}')
                || map.map(c).is_some()
        })
    };
    FACES
        .iter()
        .position(|(i, f)| *i == index && supported(f))
        .or_else(|| FACES.iter().position(|(_, f)| supported(f)))
        .unwrap_or(0)
}
struct Span {
    font: usize,
    script: Option<Script>,
    start: usize,
    end: usize,
}

struct Glyph {
    font: usize,
    id: harfrust::GlyphId,
    x: f32,
    y: f32,
}
#[derive(Default)]
struct Line {
    glyphs: Vec<Glyph>,
    width: f32,
    missing: bool,
}
fn shape(index: usize, text: &str) -> Line {
    const UNITS: i32 = 8192;
    let mut line = Line::default();
    if text.is_empty() || FACES.is_empty() {
        line.missing = !text.is_empty();
        return line;
    }
    // Choose fallback faces after canonical composition. Otherwise a decomposed
    // accent could select a different font from the same precomposed letter.
    use unicode_normalization::UnicodeNormalization;
    let normalised = text.nfc().collect::<String>();
    let text = normalised.as_str();
    let bidi = BidiInfo::new(text, None);
    for para in &bidi.paragraphs {
        if para.range.is_empty() {
            continue;
        }
        let (levels, runs) = bidi.visual_runs(para, para.range.clone());
        for run in runs {
            if run.is_empty() {
                continue;
            }
            let rtl = levels[run.start].is_rtl();
            let mut spans: Vec<Span> = vec![];
            for (at, cluster) in text[run.clone()].grapheme_indices(true) {
                let font = choose(index, cluster);
                let script = cluster
                    .chars()
                    .map(|c| harfrust::unicode::script(c as u32))
                    .find(|s| !matches!(*s, Script::COMMON | Script::INHERITED | Script::UNKNOWN));
                let start = run.start + at;
                let end = start + cluster.len();
                if let Some(prev) = spans.last_mut()
                    && prev.font == font
                    && (prev.script.is_none() || script.is_none() || prev.script == script)
                {
                    prev.script = prev.script.or(script);
                    prev.end = end;
                } else {
                    spans.push(Span {
                        font,
                        script,
                        start,
                        end,
                    });
                }
            }
            if rtl {
                spans.reverse();
            }
            for span in spans {
                let font = ShaperFont::new(&FACES[span.font].1.shaper).with_scale(UNITS);
                let mut buf = Buffer::new();
                buf.push_str(&text[span.start..span.end]);
                buf.set_direction(if rtl {
                    Direction::RightToLeft
                } else {
                    Direction::LeftToRight
                });
                buf.set_script(span.script);
                buf.guess_segment_properties();
                if harfrust::shape(&font, &mut buf, ShapeOptions::new()).is_err() {
                    line.missing = true;
                    continue;
                }
                for (info, pos) in buf.glyph_infos().iter().zip(buf.glyph_positions()) {
                    line.missing |= info.glyph_id == 0;
                    line.glyphs.push(Glyph {
                        font: span.font,
                        id: harfrust::GlyphId::new(info.glyph_id),
                        x: line.width + pos.x_offset as f32 / UNITS as f32,
                        y: -(pos.y_offset as f32) / UNITS as f32,
                    });
                    line.width += pos.x_advance as f32 / UNITS as f32;
                }
            }
        }
    }
    line
}
fn fit(index: usize, text: &str, width: f32, full: Line) -> Line {
    if full.width <= width {
        return full;
    }
    let mut best = shape(index, "…");
    if best.width > width {
        return Line::default();
    }
    // Truncate logically, then re-shape the surviving text (joining forms
    // and the visual placement of an RTL ellipsis can change at the cut).
    let ends: Vec<_> = text.grapheme_indices(true).map(|(i, _)| i).collect();
    let (mut lo, mut hi) = (1, ends.len());
    while lo < hi {
        let mid = (lo + hi) / 2;
        let line = shape(index, &format!("{}…", &text[..ends[mid]]));
        if line.width <= width {
            best = line;
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    best
}
struct Entry {
    index: usize,
    text: String,
    size: f32,
    max: f32,
    path: Option<Path>,
    width: f32,
    missing: bool,
}
const LIMIT: usize = 48;
thread_local! {
    static CACHE:RefCell<VecDeque<Entry>>=const {RefCell::new(VecDeque::new())};
}
fn cached(index: usize, text: &str, size: f32, max: f32, probe: bool) -> (Option<Path>, f32, bool) {
    CACHE.with_borrow_mut(|cache| {
        if let Some(e) = cache.iter().find(|e| {
            e.index == index && e.text == text && (probe || (e.size == size && e.max == max))
        }) {
            return (
                if probe { None } else { e.path.clone() },
                e.width,
                e.missing,
            );
        }
        let full = shape(index, text);
        let missing = full.missing;
        let mut path = PathBuilder::new();
        let mut width = 0.;
        if !probe {
            let line = fit(index, text, max / size, full);
            for g in line.glyphs {
                let font = &FACES[g.font].1.outline;
                if let Some(outline) = font.outline_glyphs().get(g.id) {
                    let _ = outline.draw(
                        DrawSettings::unhinted(Size::new(size), LocationRef::default()),
                        &mut Pen(&mut path, g.x * size, g.y * size),
                    );
                }
            }
            width = line.width * size;
        }
        let path = path.finish();
        if cache.len() >= LIMIT {
            cache.pop_front();
        }
        cache.push_back(Entry {
            index,
            text: text.to_owned(),
            size,
            max,
            path: path.clone(),
            width,
            missing,
        });
        (path, width, missing)
    })
}
pub(super) fn lettering(index: usize, text: &str, size: f32, max: f32) -> (Option<Path>, f32) {
    let (path, width, _) = cached(index, text, size, max, false);
    (path, width)
}
pub(super) fn missing(index: usize, text: &str) -> bool {
    cached(index, text, 0., 0., true).2
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bidi_and_graphemes() {
        let a = shape(0, "e\u{301}");
        let b = shape(0, "é");
        assert!(!a.missing && (a.width - b.width).abs() < 0.002);
        assert!(!missing(99, "Source"));
        assert!(missing(0, "\u{10ffff}"));
        if !missing(0, "אב") {
            let run = shape(0, "אב");
            assert_eq!(run.glyphs[0].id, shape(0, "ב").glyphs[0].id);
        }
    }
    #[test]
    fn fitting_and_cache() {
        assert!(lettering(0, "", 25., 80.).0.is_none());
        let s = "file_name_e\u{301}_source";
        assert!(!missing(0, s));
        let (p, w) = lettering(0, s, 25., 80.);
        assert!(p.is_some() && w > 0. && w <= 80.);
        assert_eq!(lettering(0, s, 25., 80.).1, w);
        assert!(lettering(0, s, 25., 600.).1 > w);
        assert!(lettering(0, s, 25., 1.).0.is_none());
        for i in 0..100 {
            let _ = lettering(1, &i.to_string(), 14., 120.);
        }
        CACHE.with_borrow(|c| assert_eq!(c.len(), LIMIT));
    }
}
