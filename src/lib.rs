//! A pure-Rust FBX loader with skins, blend shapes and animation evaluation.
//!
//! [`load`] parses a binary or ASCII FBX file (FBX 5.8/6.x and 7.1–7.7) and
//! converts it into an owned [`Scene`]: the node hierarchy with local and
//! world transforms, meshes with every UV and color set and a triangulated
//! index buffer, materials (FBX and PBR maps), textures, cameras, lights,
//! settings, bones, skins, blend shapes, poses, and the list of content it
//! does not convert yet.
//!
//! ```
//! let fbx = br#"; FBX 7.4.0 project file
//! FBXHeaderExtension:  {
//!     FBXVersion: 7400
//! }
//! Objects:  {
//!     Geometry: 1, "Geometry::Tri", "Mesh" {
//!         Vertices: *9 { a: 0,0,0, 1,0,0, 0,1,0 }
//!         PolygonVertexIndex: *3 { a: 0,1,-3 }
//!     }
//!     Model: 2, "Model::Tri", "Mesh" {
//!     }
//! }
//! Connections:  {
//!     C: "OO",1,2
//!     C: "OO",2,0
//! }
//! "#;
//! let scene = fbx_rs::load(fbx, &fbx_rs::LoadOptions::default())?;
//! let node = &scene.nodes()[1];
//! assert_eq!(node.name(), "Tri");
//! let mesh = &scene.meshes()[node.mesh().unwrap()];
//! assert_eq!(mesh.positions().values().len(), 3);
//! assert_eq!(mesh.triangles(), &[0, 1, 2]);
//! # Ok::<(), fbx_rs::Error>(())
//! ```
//!
//! # What is supported
//!
//! - Binary and ASCII FBX 5.8/6.x and 7.1–7.7.
//! - Static scenes: the node hierarchy and transforms, meshes (positions,
//!   normals, UV sets with tangents, color sets, faces, material parts,
//!   triangulation), materials, textures (paths and embedded content),
//!   cameras and lights, and the scene settings.
//! - Stored skins, bind/rest poses, bones and blend shapes are converted;
//!   source positions stay undeformed. Use [`Scene::deformed_positions`] for
//!   world-space control points with linear, rigid, dual-quaternion or blended
//!   skinning. Animation curves, layers and pose evaluation
//!   are exposed through [`Scene`]. NURBS geometry, caches, constraints and audio
//!   are listed in [`Scene::unsupported`]. Use [`nurbs::surfaces`] separately
//!   to turn untrimmed surfaces into indexed triangles in source space.
//! - Files older than FBX 5.8 and FBX 7.0 are rejected with [`Error::Parse`].
//! - Only the default [`LoadOptions`] (right-handed Y-up, 1 m units) are
//!   implemented; other values return [`Error::UnsupportedOptions`].
//!
//! # Order of the lists
//!
//! The order of every [`Scene`] list is part of the public contract and is the
//! order ufbx 0.23.1 exposes for the same file:
//!
//! - Objects keep file order: [`Scene::meshes`], [`Scene::materials`],
//!   [`Scene::textures`], [`Scene::cameras`], [`Scene::lights`], bones,
//!   deformers, poses and the animation lists (stacks, layers, values, curves)
//!   follow the order of their objects in the `Objects` section.
//!   Source object IDs play no part, so a file whose IDs are not ascending is
//!   still listed in file order.
//! - [`Scene::nodes`] is sorted by hierarchy depth, then by the file position
//!   of the parent, then scale helper nodes before ordinary siblings, then by
//!   file position. Index 0 is the root and a parent always precedes its
//!   children, so the root's children (the roots of the scene) are the nodes
//!   with [`Node::parent`] equal to `Some(0)`, in node order.
//! - A node's children, a mesh's materials and every connection list keep
//!   connection order.
//! - Generated elements (scale helper nodes, legacy blend-shape deformers)
//!   come after all objects of the file, in the order they are generated.
//! - Baked output follows the same order: [`BakedAnimation::nodes`] by node
//!   index and [`BakedAnimation::properties`] by object order, then property
//!   name.
//!
//! Every [`load`] call is bounded by [`Limits`]: input size, node counts,
//! array lengths and decompressed sizes are checked before allocation. Every
//! limit that can reject a file is a [`Limits`] field, and a refusal reports
//! which one as [`Error::LimitExceeded`]. The crate contains no `unsafe` code.
//!
//! The [`syntax`] module is the lower layer: a bounded binary and ASCII FBX
//! parser producing a node/property tree.
//!
//! [`Scene::import_report`] summarizes what a load did to one asset: the axis
//! and unit conversion, generated scale helpers and baked geometric
//! transforms, and per mesh the degenerate triangles, boundary and
//! non-manifold edges, generated normals and missing UVs, plus the material
//! texture links.
//!
//! The non-default `meshoptimizer` feature adds `Mesh::to_meshopt`, which
//! converts a mesh into welded, validated vertex streams and a triangle list
//! grouped by material slot, ready for the meshoptimizer-rs crate
//! (re-exported as `fbx_rs::meshoptimizer_rs`).
//!
//! The non-default `parity` feature exposes the converter's internal modules
//! (scene records and the canonical `fbx-scene-canon/1` writer) to the
//! unpublished `fbx-parity` crate. It is unstable, outside semver, and builds
//! only from the source repository.
#![forbid(unsafe_code)]
#![deny(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]
#![warn(missing_docs)]

mod allocation;
mod api_alloc;
mod bake;
mod fallible_map;
pub use bake::{BakeOptions, BakedAnimation, BakedKey, BakedNode, BakedProperty};
mod animation;
#[cfg(feature = "parity")]
mod animation_canon;
mod api;
pub mod cache;
mod conn_table;
mod conversion_budget;
mod numeric;
#[cfg(test)]
mod scaling_tests;
mod scene_animation;
pub use animation::{
    AnimationBinding, AnimationCurve, AnimationLayer, AnimationStack, AnimationValue,
    EvaluatedNode, EvaluatedProperty, EvaluatedScene, Extrapolation, ExtrapolationMode,
    Interpolation, Keyframe, Tangent,
};
mod deform;
mod scene_deform;
pub use deform::*;
mod mesh_data;
pub use mesh_data::{MeshAttribute, MeshDataError};
#[cfg(feature = "meshoptimizer")]
mod mesh_path;
#[cfg(feature = "meshoptimizer")]
pub use mesh_path::{AttributeStream, MeshoptMesh, MeshoptOptions, MeshoptPart};
/// The meshoptimizer-rs version this crate converts to (feature
/// `meshoptimizer`).
#[cfg(feature = "meshoptimizer")]
pub use meshoptimizer_rs;
mod report;
pub use report::{ImportReport, MeshReport, ScaleHelper, SpaceReport, TextureLink};
pub mod constraints;
pub mod nurbs;
pub mod syntax;

// Converter internals: public only for the parity tooling (unstable). Without
// the feature, the parts that serve only the canonical dump (record variants,
// DOM projection constants, mesh validation helpers) are allowed to be unused.
// With the feature they are hidden from the documentation and exempt from the
// missing-docs lint: they are not part of the supported API.
#[cfg(feature = "parity")]
#[doc(hidden)]
#[allow(missing_docs)]
pub mod canon;
#[cfg(not(feature = "parity"))]
#[allow(dead_code)]
mod canon;
#[cfg(feature = "parity")]
#[doc(hidden)]
#[allow(missing_docs)]
pub mod canon_dom;
#[cfg(not(feature = "parity"))]
#[allow(dead_code)]
mod canon_dom;
#[cfg(feature = "parity")]
#[doc(hidden)]
#[allow(missing_docs)]
pub mod canon_scene;
#[cfg(not(feature = "parity"))]
#[allow(dead_code)]
mod canon_scene;
#[cfg(feature = "parity")]
#[doc(hidden)]
#[allow(missing_docs)]
pub mod scene;
#[cfg(not(feature = "parity"))]
#[allow(dead_code)]
mod scene;
mod scene_attribute;
mod scene_geometry;
mod scene_material;
#[cfg(feature = "parity")]
#[doc(hidden)]
#[allow(missing_docs)]
pub mod scene_mesh;
#[cfg(not(feature = "parity"))]
#[allow(dead_code)]
mod scene_mesh;
#[cfg(feature = "parity")]
#[doc(hidden)]
#[allow(missing_docs)]
pub mod scene_node;
#[cfg(not(feature = "parity"))]
mod scene_node;
#[cfg(feature = "parity")]
#[doc(hidden)]
#[allow(missing_docs)]
pub mod scene_property;
#[cfg(not(feature = "parity"))]
mod scene_property;

// Parity-only: canonical stream framing and schema, and the early draft
// converters that feed the dump's triangles section and the tests.
#[cfg(feature = "parity")]
mod canon_schema;
#[cfg(feature = "parity")]
#[doc(hidden)]
#[allow(missing_docs)]
pub mod canonical_writer;
#[cfg(feature = "parity")]
mod import_profile;
#[cfg(feature = "parity")]
#[doc(hidden)]
#[allow(missing_docs)]
pub mod scene_draft;
#[cfg(feature = "parity")]
#[doc(hidden)]
#[allow(missing_docs)]
pub mod scene_surface;
#[cfg(feature = "parity")]
#[doc(hidden)]
#[allow(missing_docs)]
pub mod scene_transform;

pub use api::{
    load, load_detailed, load_with_limits, Axis, Camera, ColorSet, CoordinateAxes, Error, Face,
    GeometryTransformHandling, InheritModeHandling, Light, LightKind, Limit, Limits, LoadOptions,
    Material, MaterialFeature, MaterialMap, MaterialTexture, Matrix, Mesh, MeshPart, Node, Scene,
    SceneSettings, SourceProperty, SpaceConversion, Texture, TextureLayer, Transform, Unsupported,
    UnsupportedKind, UvSet, VertexAttribute,
};

// Compile the public usage examples as part of the crate doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
mod readme {}

mod legacy;
