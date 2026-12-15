//! Deterministic renderer for the mihengir solid-modelling engine.
//!
//! [`render`] turns a kernel [`Body`] into an [`Image`]: RGBA pixels, the
//! face seen at each pixel and its depth. [`Image::write_png`] encodes the
//! pixels as PNG into any [`std::io::Write`]. Renders are opt-in: plan
//! section 1 notes that models read images poorly, so the facts of a body
//! come from the kernel and a render only shows them. ADR 0010 records the
//! design.
//!
//! # Method
//!
//! 1. **Tessellate** the body with [`mesh::tessellate`] at the chord
//!    deviation of the [`RenderSettings`], [`ChordDeviation::PREVIEW`] by
//!    default, within its triangle budget.
//! 2. **Project** orthographically along the [`View`]: a fixed isometric
//!    view by default, or a view direction and an up vector. The projected
//!    bounding box of the mesh is centred and fills the image less a margin
//!    of 1/20 of each side.
//! 3. **Rasterise** at 2 × 2 samples per pixel (4× supersampling) with a
//!    depth buffer and a buffer of the triangle seen at each sample.
//!    Corners are snapped to 1/256 of a sample and coverage is decided by
//!    exact integer edge functions with the top-left rule, so no sample is
//!    covered twice by the triangles of one surface or missed between them.
//!    Triangles facing away from the camera are skipped, decided by the
//!    sign of their exact projected area. Triangles are drawn in mesh
//!    order and keep a sample only when strictly nearer, so ties go to the
//!    earlier triangle.
//! 4. **Shade** with the exact normals of [`Tessellation::normals`],
//!    interpolated across each triangle and lit by one fixed light from the
//!    upper left of the camera plus ambient light. A corner at a singular
//!    point such as a cone apex has no normal: it takes no weight, and
//!    the sample interpolates the normals of the other corners. The image
//!    counts such corners in [`Image::singular_corners`]. A triangle with
//!    no normal at any corner fails with [`RenderError::NoNormal`].
//! 5. **Draw edges** over the shading: the true B-rep edges, which are the
//!    mesh edges between triangles of different faces, and the silhouettes,
//!    which are the mesh edges between a triangle facing the camera and
//!    one facing away. A seam inside one face is not an edge. Edges are two
//!    samples (one pixel) wide. An edge sample is drawn if no triangle
//!    covers it, if the edge is strictly nearer than the triangle seen
//!    there, or if that triangle touches the edge and lies beside it on
//!    the surface; no depth tolerance is needed. A triangle that touches
//!    one end of an edge and covers the edge from there on hides it.
//! 6. **Resolve** each pixel from its four samples: the colour is their
//!    rounded mean; the face is the one seen by most of them, ties going
//!    to the nearer face, and the depth is that face's nearest sample;
//!    [`Image::edge_coverage`] counts the samples on an edge.
//!
//! # Determinism
//!
//! The same body and settings give a byte-identical PNG on every platform
//! (plan section 3.11): coverage is integer, floating-point work is plain
//! IEEE arithmetic without fused multiply-add, square roots go through
//! `libm`, triangles and edges are visited in mesh and key order, and the
//! PNG encoder runs with a fixed filter and compression level. Golden
//! hashes in the tests pin the output.
//!
//! # Budgets
//!
//! Images are at most [`MAX_IMAGE_SIDE`] pixels on a side. A render holds
//! about 100 bytes per pixel (four samples of depth, triangle, colour and
//! edge flag, then the resolved buffers), so about 100 MiB at the largest
//! size. The tessellation stops at the triangle budget of the settings,
//! [`DEFAULT_TRIANGLE_BUDGET`] by default.
//!
//! # Later work
//!
//! Plan section 3.9 asks for more than milestone M1 builds. Not here yet:
//! the multi-view sheet, section views with hatched caps, labels and text,
//! the scale bar, the axis triad, SVG technical drawings with hidden-line
//! removal and dimensions, exploded views, and selection highlight.

use core::cmp::Ordering;
use core::f64::consts::PI;
use std::collections::BTreeMap;
use std::io::Write;

use glam::DVec3;
use mihengir_kernel::math::{Length, Point3, UnitVector3};
use mihengir_kernel::mesh::{self, Tessellation, TessellationSettings, TriMesh};
use mihengir_kernel::tol::{self, ChordDeviation};
use mihengir_kernel::topo::{Body, FaceId};

mod error;
mod raster;

pub use error::RenderError;
use raster::{NO_TRIANGLE, SUBSAMPLE, Target, Vertex};

/// The largest accepted width or height, in pixels.
pub const MAX_IMAGE_SIDE: u32 = 1024;

/// The default width and height, in pixels.
pub const DEFAULT_IMAGE_SIDE: u32 = 512;

/// The default triangle budget of the tessellation behind a render.
pub const DEFAULT_TRIANGLE_BUDGET: u32 = 1 << 20;

/// Samples per pixel along each axis: 2 × 2 = 4× supersampling.
const SAMPLES_PER_SIDE: usize = 2;

/// The margin on each side is the image size divided by this.
const MARGIN_DIVISOR: f64 = 20.0;

/// The colour of pixels that show no face.
const BACKGROUND: [u8; 3] = [255, 255, 255];

/// The colour of a face lit head-on.
const SURFACE: [u8; 3] = [170, 190, 215];

/// The colour of edges and silhouettes.
const EDGE: [u8; 3] = [20, 24, 28];

/// The share of [`SURFACE`] that every face gets.
const AMBIENT: f64 = 0.35;

/// The share of [`SURFACE`] scaled by the cosine to the light.
const DIFFUSE: f64 = 0.65;

/// The direction to the light in the camera frame: (right, up, towards the
/// camera). Upper left, so that the faces of an isometric cuboid differ.
const LIGHT: [f64; 3] = [-0.25, 0.5, 1.0];

/// The zlib compression level of the PNG encoder.
const PNG_LEVEL: u8 = 6;

/// The direction a render looks along.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum View {
    /// Along (−1, 1, −1) with +z up: the right (+x), front (−y) and top
    /// (+z) faces of a box face the camera.
    Isometric,
    /// Along `direction`, with `up` pointing up in the image. The two must
    /// not be parallel.
    Along {
        /// The direction the camera looks.
        direction: UnitVector3,
        /// The direction that points up in the image.
        up: UnitVector3,
    },
}

/// What to render and how large.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderSettings {
    width: u32,
    height: u32,
    chord: ChordDeviation,
    view: View,
    triangle_budget: u32,
}

impl RenderSettings {
    /// [`DEFAULT_IMAGE_SIDE`] square, [`ChordDeviation::PREVIEW`], the
    /// isometric view and [`DEFAULT_TRIANGLE_BUDGET`].
    #[must_use]
    pub const fn new() -> Self {
        Self {
            width: DEFAULT_IMAGE_SIDE,
            height: DEFAULT_IMAGE_SIDE,
            chord: ChordDeviation::PREVIEW,
            view: View::Isometric,
            triangle_budget: DEFAULT_TRIANGLE_BUDGET,
        }
    }

    /// These settings with an image of `width` × `height` pixels. The size
    /// is checked by [`render`].
    #[must_use]
    pub const fn with_size(self, width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            ..self
        }
    }

    /// These settings with tessellation chord deviation `chord`.
    #[must_use]
    pub const fn with_chord(self, chord: ChordDeviation) -> Self {
        Self { chord, ..self }
    }

    /// These settings looking along `view`.
    #[must_use]
    pub const fn with_view(self, view: View) -> Self {
        Self { view, ..self }
    }

    /// These settings with at most `budget` triangles in the tessellation.
    #[must_use]
    pub const fn with_triangle_budget(self, budget: u32) -> Self {
        Self {
            triangle_budget: budget,
            ..self
        }
    }

    /// The image width, in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// The image height, in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The chord deviation of the tessellation.
    #[must_use]
    pub const fn chord(&self) -> ChordDeviation {
        self.chord
    }

    /// The view.
    #[must_use]
    pub const fn view(&self) -> View {
        self.view
    }

    /// The triangle budget of the tessellation.
    #[must_use]
    pub const fn triangle_budget(&self) -> u32 {
        self.triangle_budget
    }
}

impl Default for RenderSettings {
    fn default() -> Self {
        Self::new()
    }
}

/// A rendered image with its face and depth buffers.
///
/// Pixel (0, 0) is the top left corner; x grows to the right and y down.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    faces: Vec<Option<FaceId>>,
    depth: Vec<Option<Length>>,
    edges: Vec<u8>,
    frame: Frame,
    triangles: usize,
    singular_corners: usize,
}

impl Image {
    /// The width, in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// The height, in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The pixels, row by row from the top, four bytes (red, green, blue,
    /// alpha) each. Every pixel is opaque.
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// The face seen at pixel (`x`, `y`), or `None` for the background or
    /// a pixel outside the image.
    #[must_use]
    pub fn face_at(&self, x: u32, y: u32) -> Option<FaceId> {
        self.index(x, y).and_then(|i| self.faces[i])
    }

    /// The depth of the surface seen at pixel (`x`, `y`): its signed
    /// distance along the view direction from the plane through the origin,
    /// smaller being nearer. `None` for the background or a pixel outside
    /// the image.
    #[must_use]
    pub fn depth_at(&self, x: u32, y: u32) -> Option<Length> {
        self.index(x, y).and_then(|i| self.depth[i])
    }

    /// How many of the four samples of pixel (`x`, `y`) show a drawn edge
    /// or silhouette; 0 outside the image.
    #[must_use]
    pub fn edge_coverage(&self, x: u32, y: u32) -> u8 {
        self.index(x, y).map_or(0, |i| self.edges[i])
    }

    /// Where `point` appears in the image, as continuous pixel
    /// coordinates: pixel (x, y) spans [x, x + 1) × [y, y + 1).
    #[must_use]
    pub fn pixel_of(&self, point: Point3) -> [f64; 2] {
        self.frame.pixel(point.to_mm_dvec3())
    }

    /// The number of triangles in the tessellation that was rendered.
    #[must_use]
    pub const fn triangle_count(&self) -> usize {
        self.triangles
    }

    /// The number of triangle corners at a singular point, which have no
    /// normal and were shaded from the other corners.
    #[must_use]
    pub const fn singular_corners(&self) -> usize {
        self.singular_corners
    }

    /// Encodes the image as an 8-bit RGBA PNG into `out`.
    ///
    /// The encoder uses the Paeth filter and zlib level 6 on every row, so
    /// equal images give equal bytes.
    ///
    /// # Errors
    ///
    /// [`RenderError::Write`] if `out` fails, [`RenderError::Encode`] if the
    /// encoder rejects the image.
    pub fn write_png<W: Write>(&self, out: W) -> Result<(), RenderError> {
        let mut encoder = png::Encoder::new(out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_deflate_compression(png::DeflateCompression::Level(PNG_LEVEL));
        encoder.set_filter(png::Filter::Paeth);
        let mut writer = encoder.write_header()?;
        writer.write_image_data(&self.rgba)?;
        writer.finish()?;
        Ok(())
    }

    fn index(&self, x: u32, y: u32) -> Option<usize> {
        (x < self.width && y < self.height).then(|| y as usize * self.width as usize + x as usize)
    }
}

/// The orthographic projection of a render: a camera frame and the
/// placement of the projected body in the image.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    right: DVec3,
    up: DVec3,
    forward: DVec3,
    /// The projected centre of the bounding box, in mm along right and up.
    centre: [f64; 2],
    /// Pixels per mm.
    scale: f64,
    width: f64,
    height: f64,
}

impl Frame {
    /// Continuous pixel coordinates of `p` (mm), y down.
    fn pixel(&self, p: DVec3) -> [f64; 2] {
        [
            self.width / 2.0 + (p.dot(self.right) - self.centre[0]) * self.scale,
            self.height / 2.0 - (p.dot(self.up) - self.centre[1]) * self.scale,
        ]
    }

    /// The rasteriser vertex of `p`: snapped fixed-point sample coordinates
    /// with y up, and the depth.
    fn vertex(&self, p: DVec3) -> Vertex {
        let [x, y] = self.pixel(p);
        let per_pixel = exact_count(SAMPLES_PER_SIDE) * exact(SUBSAMPLE);
        Vertex {
            x: snap(x * per_pixel),
            y: snap((self.height - y) * per_pixel),
            depth: p.dot(self.forward),
        }
    }
}

/// `v` scaled to unit length, with the square root from `libm`.
fn unit(v: DVec3) -> DVec3 {
    v / libm::sqrt(v.dot(v))
}

/// A fixed-point coordinate rounded to the nearest whole step. The image
/// size cap keeps it far inside `i64`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "coordinates are bounded by the image size cap"
)]
fn snap(x: f64) -> i64 {
    libm::round(x) as i64
}

/// An `i64` far below 2⁵³ as `f64`, exactly.
#[expect(clippy::cast_precision_loss, reason = "small constants")]
fn exact(n: i64) -> f64 {
    n as f64
}

/// A count far below 2⁵³ as `f64`, exactly.
#[expect(clippy::cast_precision_loss, reason = "counts are capped")]
fn exact_count(n: usize) -> f64 {
    n as f64
}

/// The camera frame (right, up, forward) of `view`.
fn camera(view: View) -> Result<[DVec3; 3], RenderError> {
    let (forward, up) = match view {
        View::Isometric => (unit(DVec3::new(-1.0, 1.0, -1.0)), DVec3::Z),
        View::Along { direction, up } => {
            let angle = direction.angle_to(up).radians();
            let limit = tol::ANGULAR_RESOLUTION.radians();
            if angle < limit || angle > PI - limit {
                return Err(RenderError::DegenerateView);
            }
            (direction.to_dvec3(), up.to_dvec3())
        }
    };
    let right = unit(forward.cross(up));
    Ok([right, right.cross(forward), forward])
}

/// Places the projected bounding box of `positions` in the image.
fn frame(
    [right, up, forward]: [DVec3; 3],
    positions: &[Point3],
    width: u32,
    height: u32,
) -> Result<Frame, RenderError> {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in positions {
        let p = p.to_mm_dvec3();
        for (axis, value) in [p.dot(right), p.dot(up)].into_iter().enumerate() {
            lo[axis] = lo[axis].min(value);
            hi[axis] = hi[axis].max(value);
        }
    }
    let (width, height) = (f64::from(width), f64::from(height));
    let usable = |side: f64| side - 2.0 * (side / MARGIN_DIVISOR);
    let scale = (usable(width) / (hi[0] - lo[0])).min(usable(height) / (hi[1] - lo[1]));
    if !(scale.is_finite() && scale > 0.0) {
        return Err(RenderError::DegenerateView);
    }
    Ok(Frame {
        right,
        up,
        forward,
        centre: [f64::midpoint(lo[0], hi[0]), f64::midpoint(lo[1], hi[1])],
        scale,
        width,
        height,
    })
}

/// Renders `body` within `settings`.
///
/// # Errors
///
/// - [`RenderError::ImageSize`] for an empty image or a side above
///   [`MAX_IMAGE_SIDE`].
/// - [`RenderError::DegenerateView`] if the view direction is parallel to
///   the up vector.
/// - [`RenderError::Tessellation`] if the body cannot be tessellated or
///   needs more triangles than the budget
///   (`E_TRIANGLE_BUDGET_EXCEEDED`).
/// - [`RenderError::NoNormal`] for a triangle without a normal to shade.
/// - [`RenderError::UnknownFace`] if a triangle names a face the body does
///   not have.
pub fn render(body: &Body, settings: &RenderSettings) -> Result<Image, RenderError> {
    let (width, height) = (settings.width, settings.height);
    if width == 0 || height == 0 || width > MAX_IMAGE_SIDE || height > MAX_IMAGE_SIDE {
        return Err(RenderError::ImageSize { width, height });
    }
    let camera = camera(settings.view)?;
    let tessellation = mesh::tessellate(
        body,
        &TessellationSettings::new(settings.chord).with_triangle_budget(settings.triangle_budget),
    )?;
    let frame = frame(camera, tessellation.mesh().positions(), width, height)?;
    let mut target = Target::new(
        width as usize * SAMPLES_PER_SIDE,
        height as usize * SAMPLES_PER_SIDE,
        BACKGROUND,
    );
    let vertices: Vec<Vertex> = tessellation
        .mesh()
        .positions()
        .iter()
        .map(|p| frame.vertex(p.to_mm_dvec3()))
        .collect();
    let singular_corners = shade(&mut target, &tessellation, &vertices, light(camera))?;
    draw_edges(&mut target, tessellation.mesh(), &vertices);
    let faces: BTreeMap<u32, FaceId> = body.faces().map(|(id, _)| (id.get(), id)).collect();
    let tags: Vec<u32> = tessellation.mesh().tags().iter().map(|t| t.get()).collect();
    resolve(&target, &tags, &faces, frame, width, height).map(|image| Image {
        triangles: tags.len(),
        singular_corners,
        ..image
    })
}

/// The unit direction to the light, in model space.
fn light([right, up, forward]: [DVec3; 3]) -> DVec3 {
    unit(right * LIGHT[0] + up * LIGHT[1] - forward * LIGHT[2])
}

/// Rasterises and shades every triangle in mesh order; returns the number
/// of singular corners.
fn shade(
    target: &mut Target,
    tessellation: &Tessellation,
    vertices: &[Vertex],
    light: DVec3,
) -> Result<usize, RenderError> {
    let mut singular_corners = 0;
    let triangles = tessellation.mesh().triangles();
    // Triangle indices fit in u32 below NO_TRIANGLE: the tessellation has at
    // most the budget, a u32, of triangles.
    for ((triangle, normals), index) in triangles.iter().zip(tessellation.normals()).zip(0_u32..) {
        let index_usize = index as usize;
        let normals = normals.map(|n| n.map(UnitVector3::to_dvec3));
        let missing = normals.iter().filter(|n| n.is_none()).count();
        if missing == 3 {
            return Err(RenderError::NoNormal {
                triangle: index_usize,
            });
        }
        singular_corners += missing;
        let corners = triangle.map(|v| vertices[v as usize]);
        let shade = |weights: [f64; 3]| {
            let mut normal = DVec3::ZERO;
            for (weight, corner) in weights.into_iter().zip(normals) {
                if let Some(corner) = corner {
                    normal += corner * weight;
                }
            }
            let length = libm::sqrt(normal.dot(normal));
            if length.partial_cmp(&0.0) != Some(Ordering::Greater) {
                return None;
            }
            let lambert = (normal.dot(light) / length).max(0.0);
            let intensity = AMBIENT + DIFFUSE * lambert;
            Some(SURFACE.map(|c| quantize(f64::from(c) * intensity)))
        };
        target
            .triangle(index, corners, shade)
            .ok_or(RenderError::NoNormal {
                triangle: index_usize,
            })?;
    }
    Ok(singular_corners)
}

/// A channel value in [0, 255] rounded to the nearest byte.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "callers pass values in [0, 255]"
)]
fn quantize(value: f64) -> u8 {
    libm::round(value) as u8
}

/// The triangles around each mesh edge, by its ends in ascending order.
type MeshEdges = BTreeMap<[u32; 2], Vec<usize>>;

/// The edges of a triangle as keys of [`MeshEdges`].
fn sides([a, b, c]: [u32; 3]) -> [[u32; 2]; 3] {
    [[a, b], [b, c], [c, a]].map(|[a, b]| [a.min(b), a.max(b)])
}

/// Which triangles face the camera.
///
/// The area of a sliver may lose its sign in the projection. Taken for a
/// triangle that faces away, a sliver on the near side would draw its two long
/// sides as silhouettes. So connected slivers of one face go by the triangles
/// of that face around them: they face the camera if some of those do and
/// none faces away. Otherwise the silhouette runs along their near side.
fn facing(mesh: &TriMesh, edges: &MeshEdges, vertices: &[Vertex]) -> Vec<bool> {
    let (triangles, tags) = (mesh.triangles(), mesh.tags());
    let sure: Vec<Option<bool>> = triangles
        .iter()
        .map(|t| raster::facing(t.map(|v| vertices[v as usize])))
        .collect();
    let mut front: Vec<bool> = sure.iter().map(|&f| f == Some(true)).collect();
    let mut visited = vec![false; triangles.len()];
    for start in 0..triangles.len() {
        if sure[start].is_some() || visited[start] {
            continue;
        }
        visited[start] = true;
        let mut slivers = vec![start];
        let mut next = 0;
        let (mut near, mut far) = (false, false);
        while let Some(&sliver) = slivers.get(next) {
            next += 1;
            for side in sides(triangles[sliver]) {
                for &other in &edges[&side] {
                    match sure[other] {
                        _ if tags[other] != tags[sliver] => {}
                        Some(true) => near = true,
                        Some(false) => far = true,
                        None if !visited[other] => {
                            visited[other] = true;
                            slivers.push(other);
                        }
                        None => {}
                    }
                }
            }
        }
        for sliver in slivers {
            front[sliver] = near && !far;
        }
    }
    front
}

/// Draws the B-rep edges and silhouettes over the shading.
fn draw_edges(target: &mut Target, mesh: &TriMesh, vertices: &[Vertex]) {
    let (triangles, tags) = (mesh.triangles(), mesh.tags());
    let corners = |t: &[u32; 3]| t.map(|v| vertices[v as usize]);
    let mut edges = MeshEdges::new();
    // The triangles that face the camera around each vertex, which is their
    // first corner here.
    let mut around_vertex: Vec<Vec<[u32; 3]>> = vec![Vec::new(); vertices.len()];
    for (index, &t) in triangles.iter().enumerate() {
        for side in sides(t) {
            edges.entry(side).or_default().push(index);
        }
        if raster::doubled_area(corners(&t)) > 0 {
            let [a, b, c] = t;
            for turned in [[a, b, c], [b, c, a], [c, a, b]] {
                around_vertex[turned[0] as usize].push(turned);
            }
        }
    }
    let front = facing(mesh, &edges, vertices);
    // Whether the surface around `v` hides the edge from `v` to `w` at `v`.
    let hidden = |v: u32, w: u32| {
        around_vertex[v as usize]
            .iter()
            .any(|t| !t.contains(&w) && raster::hides_from_corner(corners(t), vertices[w as usize]))
    };
    for (ends, around) in &edges {
        let drawn = match around.as_slice() {
            &[s, t] => (front[s] || front[t]) && (tags[s] != tags[t] || front[s] != front[t]),
            // A closed tessellation has none; an open edge is a boundary.
            others => others.iter().any(|&t| front[t]),
        };
        if drawn {
            let ends_xy = ends.map(|v| vertices[v as usize]);
            let [a, b] = *ends;
            let hidden = [hidden(a, b), hidden(b, a)];
            target.edge(*ends, hidden, ends_xy, triangles, EDGE);
        }
    }
}

/// Averages the samples of each pixel and picks the face it shows.
fn resolve(
    target: &Target,
    tags: &[u32],
    faces: &BTreeMap<u32, FaceId>,
    frame: Frame,
    width: u32,
    height: u32,
) -> Result<Image, RenderError> {
    let pixels = width as usize * height as usize;
    let mut rgba = Vec::with_capacity(pixels * 4);
    let mut face_buffer = Vec::with_capacity(pixels);
    let mut depth_buffer = Vec::with_capacity(pixels);
    let mut edges = Vec::with_capacity(pixels);
    let stride = target.width;
    for y in 0..height as usize {
        for x in 0..width as usize {
            let first = y * SAMPLES_PER_SIDE * stride + x * SAMPLES_PER_SIDE;
            let samples = [first, first + 1, first + stride, first + stride + 1];
            let colour: [u8; 3] =
                core::array::from_fn(|channel| mean(samples.map(|s| target.colour[s][channel])));
            rgba.extend(colour);
            rgba.push(u8::MAX);
            edges.push(samples.iter().map(|&s| u8::from(target.edge[s])).sum());
            let seen = samples.map(|s| {
                let t = target.triangle[s];
                (t != NO_TRIANGLE).then(|| tags[t as usize])
            });
            let (tag, depth) = majority(seen, samples.map(|s| target.depth[s]));
            let face = tag.map(|tag| {
                faces
                    .get(&tag)
                    .copied()
                    .ok_or(RenderError::UnknownFace { tag })
            });
            face_buffer.push(face.transpose()?);
            depth_buffer.push(depth.is_finite().then(|| Length::from_mm(depth)));
        }
    }
    Ok(Image {
        width,
        height,
        rgba,
        faces: face_buffer,
        depth: depth_buffer,
        edges,
        frame,
        triangles: 0,
        singular_corners: 0,
    })
}

/// The rounded mean of four bytes.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the mean of bytes is at most 255"
)]
fn mean(values: [u8; 4]) -> u8 {
    ((values.iter().map(|&v| u16::from(v)).sum::<u16>() + 2) / 4) as u8
}

/// The tag seen by most of a pixel's samples, ties going to the nearer
/// one, and its nearest depth. The background (`None`) is infinitely far.
fn majority(seen: [Option<u32>; 4], depth: [f64; 4]) -> (Option<u32>, f64) {
    let mut best = (seen[0], 0, f64::INFINITY);
    for candidate in seen {
        let count = seen.iter().filter(|&&s| s == candidate).count();
        let nearest = seen
            .iter()
            .zip(depth)
            .filter(|&(&s, _)| s == candidate)
            .fold(f64::INFINITY, |acc, (_, d)| acc.min(d));
        if count > best.1 || (count == best.1 && nearest < best.2) {
            best = (candidate, count, nearest);
        }
    }
    (best.0, best.2)
}

#[cfg(test)]
mod tests {
    use mihengir_kernel::mesh::SourceTag;

    use super::*;

    /// A strip of two wide triangles with a sliver between them, whose long
    /// sides run from (4, 0) to (4, 8). The right one faces the camera if
    /// `right` is true.
    fn strip(right: bool, tags: [u32; 3]) -> Vec<bool> {
        let x = if right { 8.0 } else { 0.0 };
        let points = [[0.0, 4.0], [4.0, 0.0], [4.0, 8.0], [4.0, 4.0], [x, 4.0]];
        let positions = points.map(|[x, y]| Point3::from_mm(x, y, 0.0)).to_vec();
        // 1–3–2 is the sliver: the left triangle shares 1–2 with it, the
        // right one 1–3.
        let triangles = vec![[0, 1, 2], [2, 1, 3], [3, 1, 4]];
        let mesh = TriMesh::new(positions, triangles, tags.map(SourceTag::new).to_vec()).unwrap();
        let vertices = points.map(|[x, y]| Vertex {
            x: snap(x * 256.0),
            y: snap(y * 256.0),
            depth: 0.0,
        });
        let mut edges = MeshEdges::new();
        for (index, &t) in mesh.triangles().iter().enumerate() {
            for side in sides(t) {
                edges.entry(side).or_default().push(index);
            }
        }
        facing(&mesh, &edges, &vertices)
    }

    #[test]
    fn a_sliver_goes_by_the_triangles_around_it() {
        assert_eq!(strip(true, [0; 3]), [true, true, true]);
        // At the limb of a round face the silhouette is its near side.
        assert_eq!(strip(false, [0; 3]), [true, false, false]);
        // The triangles of another face do not count.
        assert_eq!(strip(false, [0, 0, 1]), [true, true, false]);
        assert_eq!(strip(true, [0, 1, 0]), [true, false, true]);
    }

    /// Draws a valley of two flat faces that meet in an edge 300 samples
    /// long, `turn` radians from the x axis. On each side a sliver lies along
    /// the edge, with its third corner `gap` samples from it. Returns the
    /// share of the steps along the edge at which it is drawn.
    fn valley(turn: f64, gap: f64) -> f64 {
        let (sin, cos) = (libm::sin(turn), libm::cos(turn));
        // `s` along the edge, `t` across it; both sides rise to the camera.
        let at = |s: f64, t: f64| {
            let (x, y) = (200.3 + s * cos - t * sin, 200.6 + s * sin + t * cos);
            Vertex {
                x: snap(x * 256.0),
                y: snap(y * 256.0),
                depth: 10.0 + 0.01 * s - 0.02 * t.abs(),
            }
        };
        let vertices = [
            at(-150.0, 0.0),
            at(150.0, 0.0),
            at(-37.0, gap),
            at(0.0, 90.0),
            at(41.0, -gap),
            at(0.0, -90.0),
        ];
        let triangles = vec![
            [0, 1, 2],
            [0, 2, 3],
            [2, 1, 3],
            [1, 0, 4],
            [1, 4, 5],
            [4, 0, 5],
        ];
        // The rendering uses the projected vertices only.
        let positions = vec![Point3::from_mm(0.0, 0.0, 0.0); vertices.len()];
        let tags = [0, 0, 0, 1, 1, 1].map(SourceTag::new).to_vec();
        let mesh = TriMesh::new(positions, triangles, tags).unwrap();
        let mut target = Target::new(400, 400, BACKGROUND);
        for (index, t) in (0_u32..).zip(mesh.triangles()) {
            let corners = t.map(|v| vertices[v as usize]);
            target
                .triangle(index, corners, |_| Some(BACKGROUND))
                .unwrap();
        }
        draw_edges(&mut target, &mesh, &vertices);
        let steps = -140..=140;
        let drawn = steps.clone().filter(|&s| {
            let p = at(f64::from(s), 0.0);
            let (col, row) = (p.x / 256, 399 - p.y / 256);
            target.edge[usize::try_from(row * 400 + col).unwrap()]
        });
        f64::from(u32::try_from(drawn.count()).unwrap()) / 281.0
    }

    /// The rounding to the grid can put the third corner of a sliver on the
    /// other side of the edge, and the triangle behind the sliver with it.
    #[test]
    fn slivers_on_both_sides_do_not_hide_an_edge() {
        let mut lost = Vec::new();
        for gap in [0.0, 0.0005, 0.002, 0.01, 1.0] {
            for step in 0..40 {
                let turn = 0.0785 * f64::from(step);
                let share = valley(turn, gap);
                if share < 0.95 {
                    lost.push((gap, step, share));
                }
            }
        }
        assert!(lost.is_empty(), "{} lost: {lost:?}", lost.len());
    }
}
