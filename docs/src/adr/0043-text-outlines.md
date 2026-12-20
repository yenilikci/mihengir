# 0043 Text outlines

- Status: proposed
- Date: 2026-12-20

## Context

[M3](../explanation/plan.md) calls for text outlines in sketches. A part number can have several disconnected letters, holes inside a letter and a separate dot above a stem. [ADR 0036](0036-sketch-profiles-and-extrude.md) gives a sketch one outer loop and zero or more holes. Its paths support lines and circular arcs. A general TrueType quadratic cannot be represented exactly by those segments.

## Decision

### What a script receives

`text_outlines("O8", size=10*mm)` returns a list of sketches. Each entry can be moved and extruded separately. A script can use those solids to raise or cut lettering under the usual boolean contracts. An O with one counter is one sketch with a hole. An 8 with two counters is one sketch with two holes. A detached dot is another sketch. A failure anywhere rejects the entire call.

Start the pen at the XY origin on the baseline, advance along +x and point up along +y. Scale one font em to the finite positive length `size`. Preserve bearings and use the stored horizontal advances, including spaces. The visible capital height depends on the font. Support one left-to-right line of precomposed characters, with no kerning, shaping, normalization or font substitution. Support printable ASCII (U+0020 through U+007E) and ÇçĞğİıÖöŞşÜü. Check every requested character before returning any sketches.

### Font and distribution

Use the unmodified [Chakra Petch Regular file and notice](https://github.com/google/fonts/tree/ba5b6e57f9ba58c967fbe54dafb5eaa12fcc77c9/ofl/chakrapetch). The SHA-256 of `ChakraPetch-Regular.ttf` is `98fcd638baa5c81ff0316b7538ce330ee3b23b1302726de3526d5933a8ecf986`. Silkscreen lacks six Turkish letters. Chakra Petch has straight edges throughout the chosen repertoire, including its composite glyphs. At the stored advances, two underscores touch, as do a backslash followed by a slash. Refuse such contact without changing the spacing.

The [font licence](https://github.com/google/fonts/blob/ba5b6e57f9ba58c967fbe54dafb5eaa12fcc77c9/ofl/chakrapetch/OFL.txt) is SIL OFL 1.1. Keep the font under that licence and retain the upstream copyright and full OFL text wherever the font is distributed, including crate, binary and WebAssembly packages that contain it. Record the source revision and file digest. Do not subset, rename, modify or sell the font separately. Identify the font separately from the project's MIT OR Apache-2.0 code. Ordinary objects made with the lettering do not inherit the OFL, as explained in the [official FAQ, questions 1.1 and 1.1.1](https://openfontlicense.org/ofl-faq/).

The asset exception is documented in `deny.toml`. Keep the Cargo dependency allowlist unchanged. Cargo licence checks cover crates, so check the font digest and the packaged notice separately. An original polygonal alphabet under the project licence would avoid a third-party font but would require designing and maintaining every glyph.

### Geometry and errors

Use `skrifa` 0.50 (MIT OR Apache-2.0) without hinting, scaling or shaping. The planned `ttf-parser` has [no maintained release](https://rustsec.org/advisories/RUSTSEC-2026-0192.html) and fails the dependency check. RustSec recommends `skrifa`. Keep the advisory policy intact. Read glyph outlines directly. Never consult installed fonts or accept a path. Expand into ordinary sketch data before graph construction so evaluation and replay use the existing sketch representation. No new solid operation or graph tag is required.

Preserve contour boundaries and reject unsupported curves. Verify closure and separation, including between distinct components. Classify contours by containment independent of winding. Each even-depth loop starts a sketch with its immediate odd-depth children as holes. Order components by character position and then by source contour order. Validate every sketch with the kernel profile rules. Reject ambiguous containment, touching or crossing boundaries, unresolved dimensions and any change in topology after scaling. A raster mask or a chord approximation would change the part.

Limit the input to 256 characters before copying it. The pinned glyphs have at most 44 vertices and five contours, with an advance of at least 196 units. The leftmost bearing is −50 and no outline passes its advance on the right. Hence only neighbouring characters can touch. Use integral font units to classify containment and test separation, including an allowance for linear resolution. Require one font unit to exceed that resolution. Charge sketches against the existing storage budget. Check cancellation during layout and validation. Report typed diagnostics for invalid size, empty or blank input, unsupported characters or outlines, invalid geometry and exhausted budgets. Include the character index and code point where applicable. Never drop a missing glyph or return partial text.

## Verification

The first failing test measured O8 at a 10 mm em. In a 1,000-unit em, O encloses 143,536 square units after removing its counter. The two counters of 8 leave 157,638 square units. Their centres are 338 and 983 units from the pen origin. The example checks the extruded volumes and bounds at three sizes.

Exercise all 107 supported characters including space and test all ordered pairs for contact. Check the separate dot of İ, leading and internal spaces, invalid characters, small sizes, limits and cancellation. Pin the serialized graph digest across native and WebAssembly tests. The CLI exposes the bundled notice with `mihengir docs font-licence` and WebAssembly exposes `font_licence()`.
