//! Single-line lettering in the pinned polygonal face (ADR 0043).
use glam::DVec2;
use mihengir_kernel::profile::{Profile, Segment, Sketch, SketchLoop};
use mihengir_kernel::tol;
use skrifa::{
    FontRef, MetadataProvider,
    instance::{LocationRef, Size},
    outline::{DrawSettings, OutlinePen},
};
use starlark::values::{Value, list::AllocList};

use crate::call::Call;
use crate::diagnostic::Diagnostic;
use crate::values::{Failed, SketchValue};
use crate::{codes, sketch};

const FONT: &[u8] = include_bytes!("../fonts/ChakraPetch-Regular.ttf");
const TURKISH: &str = "ÇçĞğİıÖöŞşÜü";
const LIMIT: usize = 256;

// The pinned repertoire has at most 44 vertices and five contours per
// character. Leave room for an explicit return to the start of each loop.
#[derive(Default)]
struct Glyph {
    rings: Vec<Vec<DVec2>>,
    points: usize,
    open: bool,
    invalid: bool,
}

impl OutlinePen for Glyph {
    fn move_to(&mut self, x: f32, y: f32) {
        if self.open || self.rings.len() >= 5 {
            self.invalid = true;
            return;
        }
        self.rings.push(Vec::new());
        self.open = true;
        self.line_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.points += 1;
        if let Some(ring) = self.rings.last_mut()
            && self.open
            && self.points <= 49
            && x.fract() == 0.
            && y.fract() == 0.
        {
            ring.push(DVec2::new(x.into(), y.into()));
        } else {
            self.invalid = true;
        }
    }

    fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {
        self.invalid = true;
    }

    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        self.invalid = true;
    }

    fn close(&mut self) {
        if let Some(ring) = self.rings.last_mut()
            && self.open
        {
            if ring.first() == ring.last() {
                ring.pop();
            }
            self.invalid |= ring.len() < 3;
        } else {
            self.invalid = true;
        }
        self.open = false;
    }
}

fn edges(ring: &[DVec2]) -> impl Iterator<Item = (DVec2, DVec2)> {
    ring.iter()
        .copied()
        .zip(ring.iter().copied().cycle().skip(1))
}

// All orientation tests use integral font units, including the pen offset.
// Even a full line keeps the products and their differences exact in f64.
fn contains(ring: &[DVec2], p: DVec2) -> bool {
    let mut inside = false;
    for (a, b) in edges(ring) {
        if (a.y > p.y) != (b.y > p.y) && ((b - a).perp_dot(p - a) > 0.) == (b.y > a.y) {
            inside = !inside;
        }
    }
    inside
}

fn apart(left: &[DVec2], right: &[DVec2], gap: f64) -> bool {
    edges(left).all(|(a, b)| {
        edges(right).all(|(c, d)| {
            if (a.max(b) + gap).cmplt(c.min(d)).any() || (c.max(d) + gap).cmplt(a.min(b)).any() {
                return true;
            }
            // A separating axis normal to either edge suffices. The margin
            // also excludes near contact after scaling to millimetres.
            let separates = |p: DVec2, q: DVec2, u: DVec2, v: DVec2| {
                let edge = q - p;
                let margin = gap * edge.length();
                let x = edge.perp_dot(u - p);
                let y = edge.perp_dot(v - p);
                x.min(y) > margin || x.max(y) < -margin
            };
            separates(a, b, c, d) || separates(c, d, a, b)
        })
    })
}

fn path(ring: &[DVec2], scale: f64) -> SketchLoop {
    SketchLoop::Path {
        start: (ring[0] * scale).to_array().into(),
        segments: edges(ring)
            .map(|(_, p)| Segment::Line {
                end: (p * scale).to_array().into(),
            })
            .collect(),
    }
}

impl Glyph {
    fn read(face: &FontRef<'_>, ch: char, pen: f64) -> Option<(Self, f64)> {
        let id = face.charmap().map(ch)?;
        let advance = f64::from(
            face.glyph_metrics(Size::unscaled(), LocationRef::default())
                .advance_width(id)?,
        );
        let mut glyph = Self::default();
        if ch != ' ' {
            let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
            face.outline_glyphs()
                .get(id)?
                .draw(settings, &mut glyph)
                .ok()?;
            if glyph.open || glyph.invalid || glyph.rings.is_empty() {
                return None;
            }
            for point in glyph.rings.iter_mut().flatten() {
                point.x += pen;
            }
        }
        Some((glyph, pen + advance))
    }

    fn separated(&self, previous: &Self, gap: f64) -> bool {
        self.rings.iter().all(|a| {
            previous
                .rings
                .iter()
                .all(|b| apart(a, b, gap) && !contains(a, b[0]) && !contains(b, a[0]))
        })
    }

    fn sketches(&self, scale: f64, gap: f64) -> Result<Vec<Sketch>, String> {
        let rings = &self.rings;
        let mut depths = vec![0_usize; rings.len()];
        for (i, ring) in rings.iter().enumerate() {
            for (j, other) in rings[..i].iter().enumerate() {
                if !apart(ring, other, gap) {
                    return Err("contours touch or cross".into());
                }
                depths[i] += usize::from(contains(other, ring[0]));
                depths[j] += usize::from(contains(ring, other[0]));
            }
        }
        let mut result = Vec::new();
        for (i, outer) in rings.iter().enumerate() {
            if !depths[i].is_multiple_of(2) {
                continue;
            }
            let holes = rings
                .iter()
                .enumerate()
                .filter(|(j, ring)| depths[*j] == depths[i] + 1 && contains(outer, ring[0]))
                .map(|(_, ring)| path(ring, scale))
                .collect();
            let sketch = Sketch {
                outer: path(outer, scale),
                holes,
            };
            Profile::new(&sketch).map_err(|e| e.to_string())?;
            result.push(sketch);
        }
        Ok(result)
    }
}

/// Reject large input before copying it off the Starlark heap.
pub(crate) fn label(text: &str) -> Result<String, Diagnostic> {
    if text.chars().take(LIMIT + 1).count() > LIMIT || text.chars().all(|ch| ch == ' ') {
        return Err(Diagnostic::error(
            codes::TEXT_LENGTH,
            "expected 1 to 256 characters with at least one visible glyph",
        ));
    }
    Ok(text.to_owned())
}

pub(crate) fn outlines<'v>(call: &Call<'_, 'v>) -> Result<Value<'v>, Diagnostic> {
    let text = call.text("text")?;
    let face = FontRef::new(FONT)
        .map_err(|_| Diagnostic::error(codes::INTERNAL, "cannot read Chakra Petch Regular"))?;
    let scale = call.length("size")?.mm()
        / f64::from(
            face.metrics(Size::unscaled(), LocationRef::default())
                .units_per_em,
        );
    let gap = tol::LINEAR_RESOLUTION.mm() / scale;
    let mut previous = Glyph::default();
    let mut pen = 0.;
    let mut result = Vec::new();
    for (i, ch) in text.chars().enumerate() {
        if call.model.lock().interrupted() {
            return Ok(Failed::alloc(call.model, call.heap));
        }
        let problem = |code, reason: &str| {
            Diagnostic::error(
                code,
                format_args!("character {} (U+{:04X}): {reason}", i + 1, u32::from(ch)),
            )
        };
        if !ch.is_ascii_graphic() && ch != ' ' && !TURKISH.contains(ch) {
            return Err(problem(
                codes::TEXT_CHARACTER,
                "use printable ASCII or precomposed Turkish letters",
            ));
        }
        let (glyph, next) = Glyph::read(&face, ch, pen)
            .ok_or_else(|| problem(codes::TEXT_OUTLINE, "unsupported font outline"))?;
        pen = next;
        if gap >= 1.
            || glyph
                .rings
                .iter()
                .flatten()
                .any(|p| p.abs().max_element() * scale > tol::MAX_MODEL_EXTENT.mm())
        {
            return Err(problem(
                codes::TEXT_OUTLINE,
                "one font unit must exceed the linear resolution and lettering must fit the model extent",
            ));
        }
        // The repertoire test proves a full intervening advance clears
        // both side bearings, even for the overhanging j.
        if !glyph.separated(&previous, gap) {
            return Err(problem(
                codes::TEXT_OUTLINE,
                "outlines meet the preceding character, insert a space",
            ));
        }
        let bytes = sketch::sketch_bytes(glyph.points + glyph.rings.len())
            + glyph.rings.len() * size_of::<Sketch>();
        if !call.model.lock().store(bytes) {
            return Ok(Failed::alloc(call.model, call.heap));
        }
        for sketch in glyph
            .sketches(scale, gap)
            .map_err(|reason| problem(codes::TEXT_OUTLINE, &reason))?
        {
            result.push(SketchValue::new(sketch, call.model));
        }
        previous = glyph;
    }
    Ok(call.heap.alloc(AllocList(result)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_and_notice_are_the_reviewed_pair() {
        assert_eq!(
            blake3::hash(FONT).to_hex().as_str(),
            "10797bc3e4662542fdeb9547c865995a6fa63946a51706d0e0115ccadec7c450"
        );
        assert_eq!(
            blake3::hash(crate::FONT_LICENCE.as_bytes())
                .to_hex()
                .as_str(),
            "e5f4def49e78308d9925067a776948a26423ce3b75e59c82101f0e032e67c92d"
        );
    }

    #[test]
    fn every_glyph_and_adjacent_pair_in_the_repertoire() {
        let face = FontRef::new(FONT).unwrap();
        assert_eq!(
            face.metrics(Size::unscaled(), LocationRef::default())
                .units_per_em,
            1000
        );
        let chars: Vec<_> = (' '..='~').chain(TURKISH.chars()).collect();
        let mut contacts = Vec::new();
        for &ch in &chars {
            let (glyph, advance) = Glyph::read(&face, ch, 0.).unwrap();
            // A single intervening character advances at least 196 units.
            assert!(advance >= 196.);
            for point in glyph.rings.iter().flatten() {
                assert!((-50.0..=advance).contains(&point.x), "{ch}: {point:?}");
            }
            let sketches = glyph
                .sketches(0.01, 1.)
                .unwrap_or_else(|e| panic!("{ch}: {e}"));
            assert_eq!(sketches.is_empty(), ch == ' ');
            match ch {
                'O' => assert_eq!(sketches[0].holes.len(), 1),
                '8' => assert_eq!(sketches[0].holes.len(), 2),
                'İ' => assert_eq!(sketches.len(), 2),
                _ => {}
            }
            for &next in &chars {
                let (other, _) = Glyph::read(&face, next, advance).unwrap();
                if !other.separated(&glyph, 0.) {
                    contacts.push((ch, next));
                }
            }
        }
        assert_eq!(contacts, [('\\', '/'), ('_', '_')]);
    }
}
