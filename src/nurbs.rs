//! Read NURBS surfaces, patches and curves from the [FBX syntax tree](crate::syntax).
//!
//! Use [`surfaces`] or [`patches`] to inspect a control net and [`Surface::tessellate`]
//! for a triangle mesh with one position, normal and UV per vertex. Output
//! stays in **source geometry space**, before axis, unit or node transforms.
//! Sample [`curves`] with [`Curve::tessellate`]. These opt-in operations leave
//! [`crate::Scene`] and its cache format unchanged.
//!
//! ```no_run
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use fbx_rs::{nurbs, syntax};
//! let bytes = std::fs::read("surface.fbx")?;
//! let document = syntax::parse(&bytes, &syntax::Limits::default())
//!     .map_err(|error| format!("{error:?}"))?;
//! let limits = nurbs::Limits::default();
//! for surface in nurbs::surfaces(&document, &limits)? {
//!     if !surface.is_trimmed() {
//!         let mesh = surface.tessellate([4, 4], &limits)?;
//!         println!("{} triangles", mesh.triangles.len());
//!     }
//! }
//! # Ok(()) }
//! ```
use crate::allocation;
use std::fmt;

mod read;
mod tessellate;
pub use read::{curves, patches, surfaces};

/// Per-call limits. Extraction and each tessellation have independent budgets.
/// Set a lower application-wide limit when retaining several outputs at once.
#[derive(Clone, Debug)]
pub struct Limits {
    /// Maximum vector bytes, including temporary indexing storage during extraction.
    pub max_allocation: usize,
    /// Maximum total control points extracted by one call.
    pub max_control_points: usize,
    /// Maximum subdivisions per non-empty knot span in either direction.
    pub max_subdivision: u32,
    /// Maximum sampled vertices, including both copies of a UV seam.
    pub max_vertices: usize,
    /// Maximum triangles, charging two per grid cell even at collapsed poles.
    pub max_triangles: usize,
    /// Maximum basis and control point work in one tessellation. Each
    /// surface vertex costs `order_u² + order_v² + order_u * order_v` units.
    /// A curve vertex costs `order² + order` units.
    pub max_work: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_allocation: 256 << 20,
            max_control_points: 1 << 22,
            max_subdivision: 1024,
            max_vertices: 1 << 21,
            max_triangles: 1 << 22,
            max_work: 1 << 27,
        }
    }
}

/// A surface extraction or tessellation failure.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// Invalid FBX object or connection index.
    InvalidDocument,
    /// An invalid or missing field on a Geometry node.
    InvalidSurface {
        /// Geometry node index in the syntax document.
        node: usize,
        /// Name of the field that could not be interpreted.
        field: &'static str,
    },
    /// An unsupported Patch basis, closure or cap was requested.
    UnsupportedPatch {
        /// Geometry node index in the syntax document.
        node: usize,
        /// Name of the field describing the unsupported kind.
        field: &'static str,
    },
    /// A trim boundary must be applied before this surface can be drawn.
    Trimmed,
    /// Zero requested subdivisions.
    ZeroSubdivision,
    /// A resource budget, representable index or supported order was exceeded.
    LimitExceeded(&'static str),
    /// A vector reservation failed.
    AllocationFailed,
    /// Invalid numerical result or a sampled surface with no usable normal.
    Degenerate,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDocument => f.write_str("invalid FBX object or connection"),
            Self::InvalidSurface { node, field } => {
                write!(f, "invalid NURBS {field} at DOM node {node}")
            }
            Self::UnsupportedPatch { node, field } => {
                write!(f, "unsupported Patch {field} at DOM node {node}")
            }
            Self::Trimmed => f.write_str("trimmed NURBS tessellation is unsupported"),
            Self::ZeroSubdivision => f.write_str("subdivisions must be positive"),
            Self::LimitExceeded(name) => write!(f, "NURBS limit exceeded for {name}"),
            Self::AllocationFailed => f.write_str("NURBS allocation failed"),
            Self::Degenerate => f.write_str("degenerate or non-finite NURBS sample"),
        }
    }
}
impl std::error::Error for Error {}

// The load scope accounts for simultaneous vectors including the scene index.
fn reserve<T>(vec: &mut Vec<T>, count: usize, limits: &Limits) -> Result<(), Error> {
    let mut used = vec
        .capacity()
        .checked_mul(size_of::<T>())
        .ok_or(Error::LimitExceeded("max_allocation"))?;
    allocation::reserve(vec, count, &mut used, limits.max_allocation).map_err(|e| match e {
        allocation::Error::Limit => Error::LimitExceeded("max_allocation"),
        allocation::Error::Failed => Error::AllocationFailed,
    })
}

/// FBX object identity. Names borrow the document and preserve the original
/// namespace and bytes, including binary FBX class suffixes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Object<'a> {
    /// Numeric FBX ID, absent on name-based 6.x objects.
    pub source_id: Option<i64>,
    /// Raw object name, including any class prefix or suffix.
    pub name: &'a [u8],
}

/// How a basis uses control points at the seam.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// No extra control points.
    Open,
    /// Repeat the first control point at the end.
    Closed,
    /// Repeat the first `order - 1` control points at the end.
    Periodic,
}

/// A validated univariate B-spline basis.
#[derive(Debug)]
pub struct Basis {
    count: usize,
    order: usize,
    form: Form,
    knots: Vec<f64>,
    spans: usize,
}

impl Basis {
    /// Control point count before wrapping.
    pub fn count(&self) -> usize {
        self.count
    }
    /// Degree plus one, from 2 through 16.
    pub fn order(&self) -> usize {
        self.order
    }
    /// Knot vector, including repeated knots. Patch bases use generated
    /// knots with an active domain from zero to one.
    pub fn knots(&self) -> &[f64] {
        &self.knots
    }
    /// First and last parameter values exposed as texture coordinates.
    pub fn domain(&self) -> [f64; 2] {
        [
            self.knots[self.order - 1],
            self.knots[self.knots.len() - self.order],
        ]
    }
    /// Number of positive-length spans in the parameter domain.
    pub fn spans(&self) -> usize {
        self.spans
    }
    /// Authored seam type.
    pub fn form(&self) -> Form {
        self.form
    }
}

/// An FBX Patch basis, converted to an equivalent polynomial B-spline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchType {
    /// Piecewise linear.
    Linear,
    /// Uniform cubic B-spline.
    BSpline,
    /// Open chain of cubic Bézier segments.
    Bezier,
}

/// A 2D or 3D source NURBS curve. Retrieve one with [`curves`].
#[derive(Debug)]
pub struct Curve<'a> {
    source: Object<'a>,
    models: Vec<Object<'a>>,
    dimension: u8,
    basis: Basis,
    points: Vec<[f64; 4]>,
}

impl<'a> Curve<'a> {
    /// The FBX Geometry object.
    pub fn source(&self) -> Object<'a> {
        self.source
    }
    /// Model instances in connection order.
    pub fn models(&self) -> &[Object<'a>] {
        &self.models
    }
    /// Authored dimension, two or three. Control points retain all coordinates.
    pub fn dimension(&self) -> u8 {
        self.dimension
    }
    /// The curve's B-spline basis.
    pub fn basis(&self) -> &Basis {
        &self.basis
    }
    /// Control points in source units, with the weight in the last component.
    pub fn control_points(&self) -> &[[f64; 4]] {
        &self.points
    }
}

/// A source surface. Retrieve one with [`surfaces`] or [`patches`].
#[derive(Debug)]
pub struct Surface<'a> {
    patch: Option<[PatchType; 2]>,
    source: Object<'a>,
    models: Vec<Object<'a>>,
    trimmed: bool,
    bases: [Basis; 2],
    step: [u32; 2],
    flip_normals: bool,
    points: Vec<[f64; 4]>,
}

impl<'a> Surface<'a> {
    /// The FBX Geometry object.
    pub fn source(&self) -> Object<'a> {
        self.source
    }
    /// Models connected to this surface, in connection order. For FBX 7.x,
    /// match their source IDs to [`crate::Node::source_id`] to find the
    /// corresponding scene nodes and [material slots](crate::Node::materials).
    pub fn models(&self) -> &[Object<'a>] {
        &self.models
    }
    /// U and V Patch types, or `None` for native NURBS.
    pub fn patch_types(&self) -> Option<[PatchType; 2]> {
        self.patch
    }
    /// Whether a TrimNurbsSurface references this control net. Tessellation
    /// refuses these surfaces instead of filling the cutouts.
    pub fn is_trimmed(&self) -> bool {
        self.trimmed
    }
    /// Control points in source units, U varying fastest. The first three
    /// components are Cartesian coordinates and the fourth is a positive weight.
    pub fn control_points(&self) -> &[[f64; 4]] {
        &self.points
    }
    /// The U and V bases in order.
    pub fn bases(&self) -> &[Basis; 2] {
        &self.bases
    }
    /// Suggested subdivisions per span, with a fallback of four per axis
    /// for missing or nonpositive hints. Each cubic Bézier span takes
    /// three authored steps. These settings are never applied implicitly.
    pub fn step(&self) -> [u32; 2] {
        self.step
    }
    /// Whether the authored normals should point against the U × V direction.
    pub fn flip_normals(&self) -> bool {
        self.flip_normals
    }
}

/// Indexed sampled geometry in source coordinates. UV seams have duplicated
/// vertices with the same position and normal but distinct knot coordinates.
#[derive(Debug)]
pub struct Mesh {
    /// One Cartesian position per vertex.
    pub positions: Vec<[f64; 3]>,
    /// One unit normal per vertex. `FlipNormals` reverses these normals.
    pub normals: Vec<[f64; 3]>,
    /// Knot-domain parameters. Patch parameters range from zero to one.
    pub uvs: Vec<[f64; 2]>,
    /// Triples indexing all three arrays. NURBS winding follows U × V,
    /// independent of `FlipNormals`. Patches use the reverse winding.
    pub triangles: Vec<[u32; 3]>,
}

const MAX_ORDER: usize = 16;
