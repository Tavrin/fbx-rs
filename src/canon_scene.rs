//! Rust scene to `fbx-scene-canon/1` (engine-converted profile) projection.
//!
//! Element identities, ordering, domains, connections and the element header
//! follow reference/canon.c; element semantics follow ufbx 0.23.1 (MIT,
//! <https://github.com/ufbx/ufbx/blob/v0.23.1/ufbx.c>, `ufbxi_read_object`,
//! `ufbxi_read_property(ies)`). Fields this projection does not yet derive are
//! emitted as zero values and show up as differences in the corpus comparison
//! (docs/VERIFICATION.md describes the comparison).
use crate::canon::{s, Obj, V};
use crate::scene::{self, ConnectionKind};
use crate::scene_property::{self, AuthoredProperty};
use crate::syntax::{self, Document, Property};
#[cfg(feature = "parity")]
use crate::{canon::Emitter, canonical_writer::CanonicalWriter};
#[cfg(feature = "parity")]
use serde_json::json;
#[cfg(feature = "parity")]
use sha2::{Digest, Sha256};
#[cfg(feature = "parity")]
use std::io::{self, Write};

/// Limits for one canonical dump (on top of the syntax and index limits).
#[derive(Debug, Clone)]
pub struct DumpLimits {
    pub syntax: syntax::Limits,
    pub index: scene::Limits,
    /// Mesh/triangulation draft limits used for the triangles section.
    #[cfg(feature = "parity")]
    pub draft: crate::scene_draft::Limits,
    pub max_properties: usize,
    pub max_keys: usize,
    pub max_allocation: usize,
    /// Bound on deformer traversal, lookup and sorting work.
    pub max_deformer_work: usize,
    /// Maximum animation traversal, lookup and sorting work per stage.
    pub max_animation_work: usize,
    pub max_line: usize,
    pub max_output: usize,
}
impl Default for DumpLimits {
    fn default() -> Self {
        Self {
            syntax: syntax::Limits::default(),
            index: scene::Limits::default(),
            #[cfg(feature = "parity")]
            draft: crate::scene_draft::Limits::default(),
            max_keys: 1 << 24,
            max_properties: 1 << 20,
            max_allocation: crate::allocation::DEFAULT_MAX_ALLOCATION,
            max_deformer_work: 1 << 28,
            max_animation_work: 1 << 28,
            max_line: 64 << 20,
            // 8 GiB, saturated to the address space on 32-bit targets (wasm32).
            max_output: usize::try_from(8u64 << 30).unwrap_or(usize::MAX),
        }
    }
}

/// `ufbx_element_type` discriminants (ufbx.h 0.23.1 declaration order).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ElementType {
    Unknown = 0,
    Node = 1,
    Mesh = 2,
    Light = 3,
    Camera = 4,
    Bone = 5,
    Empty = 6,
    LineCurve = 7,
    NurbsCurve = 8,
    NurbsSurface = 9,
    NurbsTrimSurface = 10,
    NurbsTrimBoundary = 11,
    StereoCamera = 13,
    CameraSwitcher = 14,
    Marker = 15,
    LodGroup = 16,
    SkinDeformer = 17,
    SkinCluster = 18,
    BlendDeformer = 19,
    BlendChannel = 20,
    BlendShape = 21,
    CacheDeformer = 22,
    CacheFile = 23,
    Material = 24,
    Texture = 25,
    Video = 26,
    Shader = 27,
    ShaderBinding = 28,
    AnimStack = 29,
    AnimLayer = 30,
    AnimValue = 31,
    AnimCurve = 32,
    DisplayLayer = 33,
    SelectionSet = 34,
    SelectionNode = 35,
    Character = 36,
    Constraint = 37,
    AudioLayer = 38,
    AudioClip = 39,
    Pose = 40,
    MetadataObject = 41,
}
impl ElementType {
    /// Largest `ufbx_element_type` discriminant.
    pub(crate) const MAX_ID: usize = ElementType::MetadataObject as usize;
    fn schema(self) -> &'static str {
        use ElementType::*;
        match self {
            Unknown => "ufbx_unknown",
            Node => "ufbx_node",
            Mesh => "ufbx_mesh",
            Light => "ufbx_light",
            Camera => "ufbx_camera",
            Bone => "ufbx_bone",
            Empty => "ufbx_empty",
            LineCurve => "ufbx_line_curve",
            NurbsCurve => "ufbx_nurbs_curve",
            NurbsSurface => "ufbx_nurbs_surface",
            NurbsTrimSurface => "ufbx_nurbs_trim_surface",
            NurbsTrimBoundary => "ufbx_nurbs_trim_boundary",
            StereoCamera => "ufbx_stereo_camera",
            CameraSwitcher => "ufbx_camera_switcher",
            Marker => "ufbx_marker",
            LodGroup => "ufbx_lod_group",
            SkinDeformer => "ufbx_skin_deformer",
            SkinCluster => "ufbx_skin_cluster",
            BlendDeformer => "ufbx_blend_deformer",
            BlendChannel => "ufbx_blend_channel",
            BlendShape => "ufbx_blend_shape",
            CacheDeformer => "ufbx_cache_deformer",
            CacheFile => "ufbx_cache_file",
            Material => "ufbx_material",
            Texture => "ufbx_texture",
            Video => "ufbx_video",
            Shader => "ufbx_shader",
            ShaderBinding => "ufbx_shader_binding",
            AnimStack => "ufbx_anim_stack",
            AnimLayer => "ufbx_anim_layer",
            AnimValue => "ufbx_anim_value",
            AnimCurve => "ufbx_anim_curve",
            DisplayLayer => "ufbx_display_layer",
            SelectionSet => "ufbx_selection_set",
            SelectionNode => "ufbx_selection_node",
            Character => "ufbx_character",
            Constraint => "ufbx_constraint",
            AudioLayer => "ufbx_audio_layer",
            AudioClip => "ufbx_audio_clip",
            Pose => "ufbx_pose",
            MetadataObject => "ufbx_metadata_object",
        }
    }
    /// canon.c `domain()`.
    pub fn domain(self) -> &'static str {
        use ElementType::*;
        match self {
            Node | Bone | Empty => "graph",
            Mesh => "meshes",
            SkinDeformer | SkinCluster | Pose => "skins",
            BlendDeformer | BlendChannel | BlendShape => "blend_shapes",
            Material | Texture | Video | Shader | ShaderBinding => "materials",
            Light | Camera => "cameras_lights",
            AnimStack | AnimLayer | AnimValue | AnimCurve => "curves",
            _ => "advanced",
        }
    }
    /// Compatibility query for the former animation deferral. Animation
    /// records are now supported, so no element requires that deferral.
    pub fn needs_later_phase(self) -> bool {
        false
    }
}

/// ufbx object dispatch (`ufbxi_read_object`) for 7.x objects.
fn element_type(name: &[u8], sub: &[u8]) -> Option<ElementType> {
    use ElementType::*;
    Some(match name {
        b"Model" => Node,
        b"NodeAttribute" => match sub {
            b"Light" => Light,
            b"Camera" => Camera,
            b"LimbNode" | b"Limb" | b"Root" => Bone,
            b"Null" | b"Marker" => Empty,
            b"CameraStereo" => StereoCamera,
            b"CameraSwitcher" => CameraSwitcher,
            b"FKEffector" | b"IKEffector" => Marker,
            b"LodGroup" => LodGroup,
            _ => Unknown,
        },
        b"Geometry" => match sub {
            b"Mesh" => Mesh,
            b"Shape" => BlendShape,
            b"NurbsCurve" => NurbsCurve,
            b"NurbsSurface" => NurbsSurface,
            b"Line" => LineCurve,
            b"TrimNurbsSurface" => NurbsTrimSurface,
            b"Boundary" => NurbsTrimBoundary,
            _ => Unknown,
        },
        b"Deformer" => match sub {
            b"Skin" => SkinDeformer,
            b"Cluster" => SkinCluster,
            b"BlendShape" => BlendDeformer,
            b"BlendShapeChannel" => BlendChannel,
            b"VertexCacheDeformer" => CacheDeformer,
            _ => Unknown,
        },
        b"Material" => Material,
        b"Texture" | b"LayeredTexture" => Texture,
        b"Video" => Video,
        b"AnimationStack" => AnimStack,
        b"AnimationLayer" => AnimLayer,
        b"AnimationCurveNode" => AnimValue,
        b"AnimationCurve" => AnimCurve,
        b"Pose" => Pose,
        b"Implementation" => Shader,
        b"BindingTable" => ShaderBinding,
        b"Collection" if sub == b"SelectionSet" => SelectionSet,
        b"Collection" => return None,
        b"CollectionExclusive" if sub == b"DisplayLayer" => DisplayLayer,
        b"CollectionExclusive" => return None,
        b"SelectionNode" => SelectionNode,
        b"Constraint" if sub == b"Character" => Character,
        b"Constraint" => Constraint,
        b"SceneInfo" | b"GlobalSettings" => return None,
        b"Cache" => CacheFile,
        b"ObjectMetaData" => MetadataObject,
        b"AudioLayer" => AudioLayer,
        b"Audio" => AudioClip,
        _ => Unknown,
    })
}

/// A canonical element holds its identity, typed projection and source binding.
/// [`CanonScene`] stores connections in a shared table.
#[derive(Debug, Clone)]
pub struct Element {
    /// Stored key text; `None` derives the key (see [`Element::key`]).
    pub(crate) key_text: Option<String>,
    pub ordinal: usize,
    pub source_id: Option<i64>,
    pub ty: ElementType,
    /// DOM node of the source object (None for synthetic elements).
    pub node: Option<usize>,
    /// Object name (`ufbxi_split_type_and_name`); empty for the root.
    pub name: Vec<u8>,
    /// `ufbx_element.instances`: nodes using this attribute.
    pub(crate) instances: Vec<usize>,
    /// Canonical record (empty in a lean projection).
    pub obj: Obj,
}
/// Room for the longest derived key, `id:{i64}:ordinal:{usize}`.
type KeyBuf = [u8; 64];
impl Element {
    /// Element with a derived key: `id:{source_id}:ordinal:{ordinal}` with a
    /// source ID, else `root`.
    pub(crate) fn new(
        ordinal: usize,
        source_id: Option<i64>,
        ty: ElementType,
        node: Option<usize>,
        name: Vec<u8>,
    ) -> Self {
        Self {
            key_text: None,
            ordinal,
            source_id,
            ty,
            node,
            name,
            instances: Vec::new(),
            obj: Obj::new(),
        }
    }
    /// The same element with a stored key.
    pub(crate) fn with_key(mut self, key: String) -> Self {
        self.key_text = Some(key);
        self
    }
    /// The key text when it needs no formatting.
    fn stored_key(&self) -> Option<&str> {
        match (&self.key_text, self.source_id) {
            (Some(k), _) => Some(k),
            (None, None) => Some("root"),
            (None, Some(_)) => None,
        }
    }
    /// Canonical element key (`reference/canon.c` identity). Allocates for a
    /// derived key; load paths use [`Element::key_display`] instead.
    pub fn key(&self) -> std::borrow::Cow<'_, str> {
        match self.stored_key() {
            Some(k) => std::borrow::Cow::Borrowed(k),
            None => std::borrow::Cow::Owned(self.key_display().to_string()),
        }
    }
    /// The canonical key for formatting, without allocating.
    pub(crate) fn key_display(&self) -> KeyDisplay<'_> {
        KeyDisplay(self)
    }
    /// The canonical key, formatted into `buf` when it is derived.
    fn key_in<'b>(&'b self, buf: &'b mut KeyBuf) -> &'b str {
        if let Some(k) = self.stored_key() {
            return k;
        }
        struct Cursor<'c> {
            buf: &'c mut KeyBuf,
            len: usize,
        }
        impl std::fmt::Write for Cursor<'_> {
            fn write_str(&mut self, s: &str) -> std::fmt::Result {
                let end = self.len.checked_add(s.len()).ok_or(std::fmt::Error)?;
                self.buf
                    .get_mut(self.len..end)
                    .ok_or(std::fmt::Error)?
                    .copy_from_slice(s.as_bytes());
                self.len = end;
                Ok(())
            }
        }
        let mut cursor = Cursor { buf, len: 0 };
        // Cannot fail: the longest derived key is 52 bytes.
        let _ = std::fmt::write(&mut cursor, format_args!("{}", KeyDisplay(self)));
        let len = cursor.len;
        std::str::from_utf8(&buf[..len]).unwrap_or("")
    }
    /// The root element's key.
    pub(crate) fn is_root(&self) -> bool {
        self.stored_key() == Some("root")
    }
    /// Canonical key order, without allocating.
    fn key_cmp(&self, other: &Self) -> std::cmp::Ordering {
        let (mut a, mut b) = ([0; 64], [0; 64]);
        self.key_in(&mut a).cmp(other.key_in(&mut b))
    }
}
/// [`Element::key_display`].
pub(crate) struct KeyDisplay<'a>(&'a Element);
impl std::fmt::Display for KeyDisplay<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let e = self.0;
        match (e.stored_key(), e.source_id) {
            (Some(k), _) => f.write_str(k),
            (None, id) => write!(f, "id:{}:ordinal:{}", id.unwrap_or(0), e.ordinal),
        }
    }
}

/// Typed results of a lean projection (public `load`), by element index.
#[derive(Default)]
pub(crate) struct Lean {
    /// Effective parent (top-level nodes hang from the root 0).
    pub(crate) parent: Vec<Option<usize>>,
    pub(crate) children: Vec<Vec<usize>>,
    /// Material elements connected to each node, in connection order.
    pub(crate) node_materials: Vec<Vec<usize>>,
    /// Attribute elements of each node, in connection order.
    pub(crate) attribs: Vec<Vec<usize>>,
    pub(crate) visible: Vec<bool>,
    /// Converted meshes with their material elements.
    pub(crate) meshes: Vec<(usize, crate::scene_geometry::Mesh, Vec<usize>)>,
    pub(crate) materials: Vec<(usize, crate::scene_material::LeanMaterial)>,
    pub(crate) textures: Vec<(usize, crate::scene_material::LeanTexture)>,
    pub(crate) cameras: Vec<(usize, crate::scene_attribute::Camera)>,
    pub(crate) lights: Vec<(usize, crate::scene_attribute::Light)>,
}

/// Summary of one dump for corpus accounting.
#[derive(Debug, Default)]
pub struct DumpSummary {
    pub elements: usize,
    /// Compatibility list of deferred animation types (now empty).
    pub later_phase: Vec<(ElementType, usize)>,
    /// [`CanonScene::unsupported`] of the dumped scene.
    pub unsupported: Vec<(scene::UnsupportedKind, i64)>,
    /// [`CanonScene::warnings`] of the dumped scene.
    pub warnings: Vec<String>,
}

fn props_of<'a>(doc: &'a Document<'a>, i: usize) -> &'a [Property<'a>] {
    doc.properties
        .get(doc.nodes[i].properties.clone())
        .unwrap_or(&[])
}
fn string_of<'a>(p: Option<&'a Property<'a>>) -> &'a [u8] {
    match p {
        Some(Property::String(v)) => v.as_ref(),
        Some(Property::AsciiBare(v)) => v,
        _ => b"",
    }
}
/// `ufbxi_split_type_and_name`: binary `Name\0\x01Class`, ASCII `Class::Name`.
fn object_name(raw: &[u8]) -> &[u8] {
    if let Some(p) = raw.windows(2).position(|w| w == b"\x00\x01") {
        return &raw[..p];
    }
    if let Some(p) = raw.windows(2).position(|w| w == b"::") {
        return &raw[p + 2..];
    }
    raw
}

pub(crate) fn prop_obj(p: &AuthoredProperty<'_>) -> V {
    V::Obj(
        Obj::new()
            .with("name", s(p.name))
            .with("type", V::I(p.kind as i64))
            .with("flags", V::I(i64::from(p.flags)))
            .with("value_str", s(p.value_str))
            .with("value_blob", s(p.value_blob))
            .with("value_int", V::I(p.value_int))
            .with("value_real_arr", V::Vec(p.value_real.to_vec())),
    )
}
fn props_value(layers: &scene_property::PropertyLayers<'_>) -> V {
    let mut props = Obj::new().with(
        "props",
        V::Obj(Obj::new().with(
            "data",
            V::List(layers.authored.iter().map(prop_obj).collect()),
        )),
    );
    if let Some(defaults) = &layers.defaults {
        props.set(
            "defaults",
            V::Obj(Obj::new().with(
                "props",
                V::Obj(Obj::new().with("data", V::List(defaults.iter().map(prop_obj).collect()))),
            )),
        );
    }
    V::Obj(props)
}

// Synthesized DeformPercent replaces the authored list but preserves templates.
fn percent_props(layers: &scene_property::PropertyLayers<'_>, percent: f64, connected: bool) -> V {
    let prop = Obj::new()
        .with("name", s(b"DeformPercent"))
        .with("type", V::I(3))
        .with("flags", V::I(if connected { 0x8000 } else { 0 }))
        .with("value_real_arr", V::Vec(vec![percent, 0.0, 0.0, 0.0]));
    let mut value = props_value(layers);
    if let V::Obj(o) = &mut value {
        o.set(
            "props",
            V::Obj(Obj::new().with("data", V::List(vec![V::Obj(prop)]))),
        );
    }
    value
}

/// Node transforms stored only for node elements. The compact index avoids a
/// full transform-sized slot for every curve, material and opaque element.
#[derive(Default)]
pub struct NodeStates {
    slots: Vec<u32>,
    values: Vec<Option<crate::scene_node::NodeState>>,
}
impl NodeStates {
    fn new(elements: &[Element], a: &crate::api_alloc::Budget) -> Result<Self, crate::Error> {
        let mut slots = a.filled(elements.len(), u32::MAX)?;
        let count = elements
            .iter()
            .filter(|e| e.ty == ElementType::Node)
            .count();
        let values = a.filled(count, None)?;
        let mut slot = 0usize;
        for (i, e) in elements.iter().enumerate() {
            if e.ty == ElementType::Node {
                let index = u32::try_from(slot)
                    .ok()
                    .filter(|&s| s != u32::MAX)
                    .ok_or(crate::Error::LimitExceeded(crate::Limit::Allocation))?;
                slots[i] = index;
                slot = slot
                    .checked_add(1)
                    .ok_or(crate::Error::LimitExceeded(crate::Limit::Allocation))?;
            }
        }
        Ok(Self { slots, values })
    }
    pub fn get(&self, element: usize) -> Option<&crate::scene_node::NodeState> {
        let slot = *self.slots.get(element)?;
        if slot == u32::MAX {
            return None;
        }
        self.values.get(slot as usize)?.as_ref()
    }
    fn set(
        &mut self,
        element: usize,
        value: crate::scene_node::NodeState,
    ) -> Result<(), crate::Error> {
        let slot = *self
            .slots
            .get(element)
            .ok_or(crate::Error::InvalidData("node state element"))?;
        let target = self
            .values
            .get_mut(slot as usize)
            .ok_or(crate::Error::InvalidData("node state slot"))?;
        *target = Some(value);
        Ok(())
    }
}

/// The projected scene: elements in canonical order plus scene-level records.
pub struct CanonScene<'a> {
    pub doc: Document<'a>,
    pub(crate) deferred: syntax::DeferredData<'a>,
    /// Lookup tables of `doc` for reading object properties.
    pub(crate) props: scene_property::PropertyIndex,
    pub elements: Vec<Element>,
    /// Element connections in both directions, by element index.
    pub(crate) conns: crate::conn_table::Connections,
    pub connections: Vec<V>,
    pub settings: Obj,
    pub metadata: Obj,
    pub ascii: bool,
    /// Loaded node transforms, with a compact element-to-node index.
    pub node_states: NodeStates,
    /// `geometry_to_node` that `ufbxi_modify_geometry` bakes into attributes,
    /// by element index (`Some` only for nodes with a geometry transform).
    pub geometry_modify: Vec<(usize, crate::scene_node::Mat)>,
    /// Evaluated takes: (key, time_begin, time_end). One `default` take with
    /// zero bounds when the file has no animation stacks.
    pub takes: Vec<(String, f64, f64)>,
    /// `metadata.original_file_path` (`DocumentUrl`): UTF-8 view, raw bytes.
    pub original_file_path: (Vec<u8>, Vec<u8>),
    /// `scene.texture_files` records (see `scene_material`).
    pub texture_files: Vec<V>,
    /// `uc->exporter` (`ufbx_exporter` value) after `ufbxi_match_exporter`:
    /// selects exporter quirks such as `metadata.ortho_size_unit`.
    pub exporter: i64,
    /// Content this converter does not convert (geometric curves and
    /// surfaces, caches, constraints, audio),
    /// with the source object ID (the owning `Geometry` for
    /// [`scene::UnsupportedKind::LegacyShape`]): objects in DOM order, then
    /// legacy in-geometry shapes in DOM order.
    pub unsupported: Vec<(scene::UnsupportedKind, i64)>,
    /// `scene.anim`: the first animation stack's `ufbx_anim` (empty without
    /// stacks).
    pub anim: Obj,
    pub(crate) animation: crate::animation::Animation,
    pub(crate) scale_helpers: Vec<(usize, usize)>,
    /// Axes declared by `GlobalSettings` (coord, up, front) in ufbx axis
    /// codes, 6 when missing; kept for the import report.
    pub(crate) source_axes: [i64; 3],
    /// Creation index (ufbx `element_id`) of each element, by canonical
    /// element index: root first, then objects in file order, then synthetic
    /// elements. Canonical order is by source ID; ufbx's lists follow this.
    pub(crate) creation: Vec<usize>,
    /// Node element indices in `ufbx_scene.nodes` order, set by the graph stage.
    pub(crate) node_order: Vec<usize>,
    /// Lean projection (public `load`): no per-element canonical records are
    /// built; the converted values are kept typed in [`CanonScene::typed`].
    pub(crate) lean: bool,
    /// Typed results (lean projection only).
    pub(crate) typed: Lean,
    pub(crate) deformers: crate::scene_deform::Deformers,
    /// Conversion warnings: content that is read but not ported, meshes
    /// that failed to convert.
    pub warnings: Vec<String>,
}

/// `ufbxi_update_anim_stack`: take bounds from LocalStart/LocalStop, else
/// ReferenceStart/ReferenceStop, in KTime units of 46186158000 per second
/// (the FBX 7 unit; `metadata.ktime_second` uses the same constant).
fn project_takes(scene: &mut CanonScene<'_>, limits: &DumpLimits) -> Result<(), crate::Error> {
    const KTIME: f64 = 46_186_158_000.0;
    let mut takes = Vec::new();
    for e in scene.elements.iter_mut() {
        let (ElementType::AnimStack, Some(d)) = (e.ty, e.node) else {
            continue;
        };
        let props = scene_property::layers_indexed(
            &scene.doc,
            &scene.props,
            d,
            limits.max_properties,
            limits.max_allocation,
        )
        .map_err(crate::api::property_error)?;
        let (mut begin, mut end) = (props.find(b"LocalStart"), props.find(b"LocalStop"));
        if begin.is_none() || end.is_none() {
            begin = props.find(b"ReferenceStart");
            end = props.find(b"ReferenceStop");
        }
        let (mut t0, mut t1) = (0.0, 0.0);
        if let (Some(b), Some(x)) = (begin, end) {
            t0 = b.value_int as f64 / KTIME;
            t1 = x.value_int as f64 / KTIME;
        }
        e.obj.set("time_begin", V::F(t0));
        e.obj.set("time_end", V::F(t1));
        takes.push((e.key().into_owned(), t0, t1));
    }
    if takes.is_empty() {
        takes.push(("default".to_string(), 0.0, 0.0));
    }
    scene.takes = takes;
    project_anim_structure(scene, limits)
}

/// Animation stack and layer structure from `ufbxi_finalize_scene`: stack
/// `layers` (`ufbxi_fetch_dst_elements(..., UFBX_ELEMENT_ANIM_LAYER)`), the
/// `ufbx_anim` of every stack and layer (`ufbxi_push_anim`, bounds from
/// `ufbxi_update_anim_stack`), layer blend mode, weight and accumulation
/// modes, layer `anim_values`, and `scene.anim` (`ufbxi_update_anim`: the
/// first stack in element order). The animation projection stage subsequently
/// adds property lists (`anim_props`), curves and evaluation data.
fn project_anim_structure(
    scene: &mut CanonScene<'_>,
    limits: &DumpLimits,
) -> Result<(), crate::Error> {
    use ElementType::*;
    let anim = |t0: f64, t1: f64, layers: &[usize]| {
        V::Obj(
            Obj::new()
                .with("time_begin", V::F(t0))
                .with("time_end", V::F(t1))
                .with(
                    "layers",
                    V::List(layers.iter().map(|&k| V::Ref(Some(k))).collect()),
                ),
        )
    };
    // `ufbxi_fetch_dst_elements(..., ignore_duplicates = true, ...)`.
    let sources_of =
        |scene: &CanonScene<'_>, i: usize, ty: ElementType| -> Result<Vec<usize>, crate::Error> {
            let mut out: Vec<usize> = Vec::new();
            for (src, prop) in dst_connections(
                scene.conns.dst(i),
                &crate::api_alloc::Budget::new(limits.max_allocation),
            )? {
                if prop.is_empty() && scene.elements[src].ty == ty && !out.contains(&src) {
                    out.push(src);
                }
            }
            Ok(out)
        };
    let mut first_stack: Option<(usize, usize)> = None;
    for i in 0..scene.elements.len() {
        let (ty, node) = (scene.elements[i].ty, scene.elements[i].node);
        match (ty, node) {
            (AnimStack, Some(node)) => {
                let layers = sources_of(scene, i, AnimLayer)?;
                let f = |name| match scene.elements[i].obj.get(name) {
                    Some(V::F(x)) => *x,
                    _ => 0.0,
                };
                let a = anim(f("time_begin"), f("time_end"), &layers);
                let obj = &mut scene.elements[i].obj;
                obj.set(
                    "layers",
                    V::List(layers.iter().map(|&k| V::Ref(Some(k))).collect()),
                );
                obj.set("anim", a);
                if first_stack.is_none_or(|(n, _)| node < n) {
                    first_stack = Some((node, i));
                }
            }
            (AnimLayer, Some(node)) => {
                let values = sources_of(scene, i, AnimValue)?;
                let props = scene_property::layers_indexed(
                    &scene.doc,
                    &scene.props,
                    node,
                    limits.max_properties,
                    limits.max_allocation,
                )
                .map_err(crate::api::property_error)?;
                let int = |name: &[u8]| props.find(name).map_or(0, |p| p.value_int);
                let (blended, additive) = match int(b"BlendMode") {
                    0 => (true, true),
                    2 => (true, false),
                    _ => (false, false),
                };
                // The ANIMATED flag marks a property an anim value drives.
                let weight_animated = dst_connections(
                    scene.conns.dst(i),
                    &crate::api_alloc::Budget::new(limits.max_allocation),
                )?
                .iter()
                .any(|(src, prop)| prop == b"Weight" && scene.elements[*src].ty == AnimValue);
                let (weight, weight_is_animated) = match props.find(b"Weight") {
                    Some(p) => {
                        let mut w = p.value_real[0] / 100.0;
                        if w < 0.0 {
                            w = 0.0;
                        }
                        if w > f64::from(0.99999f32) {
                            w = 1.0;
                        }
                        (w, weight_animated)
                    }
                    None => (1.0, false),
                };
                let compose_rotation = int(b"RotationAccumulationMode") == 0;
                let compose_scale = int(b"ScaleAccumulationMode") == 0;
                let a = anim(0.0, 0.0, &[i]);
                let obj = &mut scene.elements[i].obj;
                obj.set("weight", V::F(weight));
                obj.set("weight_is_animated", V::Bool(weight_is_animated));
                obj.set("blended", V::Bool(blended));
                obj.set("additive", V::Bool(additive));
                obj.set("compose_rotation", V::Bool(compose_rotation));
                obj.set("compose_scale", V::Bool(compose_scale));
                obj.set(
                    "anim_values",
                    V::List(values.iter().map(|&k| V::Ref(Some(k))).collect()),
                );
                obj.set("anim", a);
            }
            _ => {}
        }
    }
    if let Some((_, i)) = first_stack {
        if let Some(V::Obj(a)) = scene.elements[i].obj.get("anim") {
            scene.anim = a.clone();
        }
    }
    Ok(())
}

fn parse_message(allocation: &crate::api_alloc::Budget, e: &syntax::Error) -> crate::Error {
    match allocation.format(format_args!("syntax: {e:?}")) {
        Ok(s) => crate::Error::Parse(s),
        Err(e) => e,
    }
}

/// Build the canonical projection of `input`.
pub fn project<'a>(input: &'a [u8], limits: &DumpLimits) -> Result<CanonScene<'a>, String> {
    project_with(input, limits, false).map_err(|e| e.to_string())
}

pub(crate) fn syntax_error(e: syntax::Error) -> crate::Error {
    let allocation = crate::api_alloc::Budget::new(4096);
    match e {
        syntax::Error::AllocationFailed => crate::Error::Allocation,
        syntax::Error::TooDeep => crate::Error::LimitExceeded(crate::Limit::Depth),
        syntax::Error::LimitExceeded { what } => match crate::Limit::from_stage(what) {
            Some(limit) => crate::Error::LimitExceeded(limit),
            None => parse_message(&allocation, &e),
        },
        _ => parse_message(&allocation, &e),
    }
}

/// [`project`], or the lean variant used by the public `load` (see
/// [`CanonScene::lean`]).
pub(crate) fn project_with<'a>(
    input: &'a [u8],
    limits: &DumpLimits,
    lean: bool,
) -> Result<CanonScene<'a>, crate::Error> {
    project_with_versions(input, limits, lean, VersionErrors::Legacy)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum VersionErrors {
    Legacy,
    Typed,
}

pub(crate) fn project_with_versions<'a>(
    input: &'a [u8],
    limits: &DumpLimits,
    lean: bool,
    versions: VersionErrors,
) -> Result<CanonScene<'a>, crate::Error> {
    let allocation = crate::api_alloc::Budget::new(limits.max_allocation);
    let (doc, mut deferred) = if lean {
        syntax::parse_lean(input, &limits.syntax)
    } else {
        syntax::parse(input, &limits.syntax).map(|doc| (doc, syntax::DeferredData::default()))
    }
    .map_err(|error| match error {
        syntax::Error::UnsupportedVersion { v } if versions == VersionErrors::Typed => {
            crate::Error::UnsupportedVersion { version: v }
        }
        other => syntax_error(other),
    })?;
    // A legacy binary container can declare a different document version.
    if !syntax::supported_version(doc.version) {
        if versions == VersionErrors::Typed {
            return Err(crate::Error::UnsupportedVersion {
                version: doc.version,
            });
        }
        return Err(crate::Error::Parse(allocation.format(format_args!(
            "syntax: UnsupportedVersion {}",
            doc.version
        ))?));
    }
    let props = scene_property::PropertyIndex::build(&doc, limits.max_allocation)
        .map_err(crate::api::property_error)?;
    let ascii = !input.starts_with(b"Kaydara FBX Binary  \x00\x1a");
    let (mut elements, mut connections, unsupported) = {
        let index = scene::index_with(&doc, &limits.index, Some(&deferred))
            .map_err(crate::api::scene_error)?;
        let count = index
            .objects
            .iter()
            .filter(|o| {
                let p = props_of(&doc, o.node);
                element_type(
                    doc.nodes[o.node].name,
                    string_of(p.get(if doc.version < 7000 { 1 } else { 2 })),
                )
                .is_some()
            })
            .count()
            .checked_add(1)
            .ok_or(crate::Error::LimitExceeded(crate::Limit::Allocation))?;
        let mut elements = Vec::new();
        allocation.reserve(&mut elements, count)?;
        elements.push(Element::new(
            usize::MAX,
            None,
            ElementType::Node,
            None,
            Vec::new(),
        ));
        // Object index -> element index.
        let mut by_object =
            crate::allocation::Temporary::new(allocation.filled(index.objects.len(), None)?)?;
        for (oi, o) in index.objects.iter().enumerate() {
            let p = props_of(&doc, o.node);
            let ty = match element_type(
                doc.nodes[o.node].name,
                string_of(p.get(if doc.version < 7000 { 1 } else { 2 })),
            ) {
                Some(t) => t,
                None => continue,
            };
            let ordinal = deferred.ordinal(o.node).map_err(syntax_error)?;
            by_object[oi] = Some(elements.len());
            let name = allocation.bytes(object_name(string_of(
                p.get(usize::from(doc.version >= 7000)),
            )))?;
            let element =
                if doc.version < 7000 {
                    Element::new(ordinal, None, ty, Some(o.node), name)
                        .with_key(crate::legacy::key(&doc, o.node, &allocation)?)
                } else {
                    Element::new(ordinal, Some(o.id), ty, Some(o.node), name)
                };
            allocation.push(&mut elements, element)?;
        }
        let mut connections = Vec::new();
        for c in &index.connections {
            let (Some(src), dst) = (by_object[c.source], c.destination.map(|d| by_object[d]))
            else {
                continue;
            };
            let dst = match dst {
                None => 0,
                Some(Some(d)) => d,
                Some(None) => continue,
            };
            let dst_prop: &[u8] = match c.kind {
                ConnectionKind::Object => b"",
                ConnectionKind::Property(p) => p,
            };
            allocation.push(&mut connections, (src, dst, allocation.bytes(dst_prop)?))?;
        }
        let unsupported = allocation.collect(index.unsupported.iter().map(|u| {
            (
                u.kind,
                if doc.version < 7000 {
                    0
                } else {
                    index.objects[u.object].id
                },
            )
        }))?;
        let unsupported = allocation.collect(unsupported.into_iter().filter(|(kind, _)| {
            !matches!(
                kind,
                scene::UnsupportedKind::Skin
                    | scene::UnsupportedKind::SkinCluster
                    | scene::UnsupportedKind::BlendShape
                    | scene::UnsupportedKind::BlendShapeChannel
                    | scene::UnsupportedKind::ShapeGeometry
                    | scene::UnsupportedKind::LegacyShape
                    | scene::UnsupportedKind::Pose
            )
        }))?;
        index.release().map_err(crate::api::scene_error)?;
        (elements, connections, unsupported)
    };
    if doc.version < 7000 {
        crate::legacy::elements(&doc, &props, &mut elements, &mut connections, limits)?;
    }
    // FBX 7.1 stores shapes inside the base Geometry. ufbx creates one
    // deformer and one channel/target pair per nested Shape.
    // Index nested shapes once; static meshes need no per-mesh DOM scan.
    let mut legacy_shapes = allocation.collect(
        doc.nodes
            .iter()
            .enumerate()
            .take(if doc.version <= 7100 {
                doc.nodes.len()
            } else {
                0
            })
            .filter_map(|(i, n)| n.parent.filter(|_| n.name == b"Shape").map(|p| (p, i))),
    )?;
    legacy_shapes.sort_unstable();
    let bases = allocation.collect(
        elements
            .iter()
            .enumerate()
            .take(if legacy_shapes.is_empty() {
                0
            } else {
                elements.len()
            })
            .filter_map(|(i, e)| {
                (e.ty == ElementType::Mesh)
                    .then_some(e.node.map(|n| (i, n)))
                    .flatten()
            }),
    )?;
    let mut synthetic_counts = [0usize; 3];
    let mut property_links = Vec::new();
    for (base, node) in bases {
        let start = legacy_shapes.partition_point(|s| s.0 < node);
        let end = legacy_shapes.partition_point(|s| s.0 <= node);
        let shapes = &legacy_shapes[start..end];
        let mut deformer = None;
        for &(_, shape) in shapes {
            let name = allocation.bytes(string_of(props_of(&doc, shape).first()))?;
            if deformer.is_none() {
                let k = elements.len();
                deformer = Some(k);
                let ordinal = deferred.ordinal(shape).map_err(syntax_error)?;
                let mut element = Element::new(
                    ordinal,
                    Some(0),
                    ElementType::BlendDeformer,
                    Some(shape),
                    allocation.bytes(&name)?,
                );
                if doc.version < 7000 {
                    element = element.with_key(crate::legacy::key(&doc, shape, &allocation)?);
                }
                allocation.push(&mut elements, element)?;
                allocation.push(&mut connections, (k, base, Vec::new()))?;
            }
            let channel = elements.len();
            for (offset, ty) in [ElementType::BlendChannel, ElementType::BlendShape]
                .into_iter()
                .enumerate()
            {
                let shared = deformer.is_some_and(|k| elements[k].node == Some(shape));
                // `None`: the derived `id:0:ordinal:{ordinal}` key.
                let key = if offset == 0 && !shared {
                    if doc.version < 7000 {
                        Some(crate::legacy::key(&doc, shape, &allocation)?)
                    } else {
                        None
                    }
                } else {
                    let count = &mut synthetic_counts[offset + 1];
                    let key = allocation.format(format_args!(
                        "synthetic:root:role:scene-generated:type:{}:ordinal:{}",
                        ty as i64, *count
                    ))?;
                    *count += 1;
                    Some(key)
                };
                let mut element = Element::new(
                    deferred.ordinal(shape).map_err(syntax_error)?,
                    Some(0),
                    ty,
                    Some(shape),
                    allocation.bytes(&name)?,
                );
                if let Some(key) = key {
                    element = element.with_key(key);
                }
                allocation.push(&mut elements, element)?;
            }
            let owner_props = scene_property::layers_indexed(
                &doc,
                &props,
                node,
                limits.max_properties,
                limits.max_allocation,
            )
            .map_err(crate::api::property_error)?;
            if owner_props.find(&name).is_some_and(|p| {
                matches!(
                    p.kind,
                    scene_property::Type::Number | scene_property::Type::Integer
                )
            }) {
                allocation.push(
                    &mut property_links,
                    (base, channel, allocation.bytes(&name)?),
                )?;
            }
            allocation.push(&mut connections, (channel, deformer.unwrap(), Vec::new()))?;
            allocation.push(&mut connections, (channel + 1, channel, Vec::new()))?;
        }
    }
    deferred.index_records();
    let scale_helpers = crate::scene_animation::scale_helpers(
        &doc,
        &deferred,
        &props,
        &mut elements,
        &mut connections,
        ascii,
        limits,
    )?;
    if doc.version < 7000 {
        // Canonical attachment identities use the final instance owner,
        // including the scale helper that received the embedded attribute.
        for &(src, dst, ref prop) in &connections {
            if prop.is_empty()
                && (ElementType::Mesh..=ElementType::LodGroup).contains(&elements[src].ty)
                && elements[src]
                    .key_text
                    .as_deref()
                    .is_some_and(|k| k.contains(":role:attachment:"))
            {
                let key = allocation.format(format_args!(
                    "synthetic:{}:role:attachment:type:{}:ordinal:0",
                    elements[dst].key_display(),
                    elements[src].ty as u8
                ))?;
                elements[src].key_text = Some(key);
            }
        }
    }
    let mut scene = CanonScene {
        doc,
        deferred,
        props,
        elements,
        conns: Default::default(),
        connections: Vec::new(),
        settings: Obj::new(),
        metadata: Obj::new(),
        ascii,
        node_states: NodeStates::default(),
        geometry_modify: Vec::new(),
        takes: Vec::new(),
        original_file_path: (Vec::new(), Vec::new()),
        texture_files: Vec::new(),
        exporter: EXPORTER_UNKNOWN,
        unsupported,
        anim: Obj::new(),
        animation: Default::default(),
        scale_helpers,
        source_axes: [6; 3],
        creation: Vec::new(),
        node_order: Vec::new(),
        lean,
        typed: Lean::default(),
        deformers: Default::default(),
        warnings: Vec::new(),
    };
    // Canonical element order: signed source ID then DOM ordinal; root first.
    let mut order = allocation.collect(0..scene.elements.len())?;
    order.sort_unstable_by(|&a, &b| {
        let a = &scene.elements[a];
        let b = &scene.elements[b];
        if scene.doc.version < 7000 {
            return (!a.is_root()).cmp(&!b.is_root()).then_with(|| {
                let (mut x, mut y) = ([0; 64], [0; 64]);
                crate::legacy::order(a.key_in(&mut x), b.key_in(&mut y))
            });
        }
        a.source_id
            .unwrap_or(i64::MIN)
            .cmp(&b.source_id.unwrap_or(i64::MIN))
            .then(a.ordinal.cmp(&b.ordinal))
            .then_with(|| a.key_cmp(b))
    });
    let mut remap = crate::allocation::Temporary::new(allocation.filled(order.len(), 0usize)?)?;
    for (new, &old) in order.iter().enumerate() {
        remap[old] = new;
    }
    // Apply old-to-new destinations in place. No second element table or
    // drained Option<Element> table remains live during conversion.
    let mut destinations =
        crate::allocation::Temporary::new(allocation.collect(remap.iter().copied())?)?;
    for i in 0..destinations.len() {
        while destinations[i] != i {
            let j = destinations[i];
            scene.elements.swap(i, j);
            destinations.swap(i, j);
        }
    }
    drop(destinations);
    scene.scale_helpers = allocation.collect(
        scene
            .scale_helpers
            .iter()
            .map(|&(o, h)| (remap[o], remap[h])),
    )?;
    scene.creation = if scene.doc.version < 7000 {
        let mut helpers = allocation.filled(scene.elements.len(), false)?;
        for &(_, helper) in &scene.scale_helpers {
            helpers[helper] = true;
        }
        let mut ids = allocation.collect(0..scene.elements.len())?;
        ids.sort_unstable_by_key(|&i| {
            let e = &scene.elements[i];
            (
                if e.is_root() {
                    0
                } else if helpers[i] {
                    usize::MAX
                } else {
                    e.node.and_then(|n| n.checked_add(1)).unwrap_or(usize::MAX)
                },
                if e.ty == ElementType::Node {
                    u8::from(scene.doc.version >= 6000)
                } else {
                    u8::from(scene.doc.version < 6000)
                },
                order[i],
            )
        });
        let mut ranks = allocation.filled(ids.len(), 0)?;
        for (rank, i) in ids.into_iter().enumerate() {
            ranks[i] = rank;
        }
        ranks
    } else {
        order
    };
    // Both directions of every connection, generated property links last.
    scene.conns = crate::conn_table::Connections::build(
        scene.elements.len(),
        || {
            connections
                .iter()
                .map(|(src, dst, prop)| (remap[*src], remap[*dst], prop.as_slice()))
                .chain(
                    property_links
                        .iter()
                        .map(|&(src, dst, _)| (remap[src], remap[dst], &b"DeformPercent"[..])),
                )
        },
        &allocation,
    )?;
    let conn = |src: usize, dst: usize, prop: &[u8]| {
        V::Obj(
            Obj::new()
                .with("src", V::Ref(Some(src)))
                .with("dst", V::Ref(Some(dst)))
                .with("src_prop", s(b""))
                .with("dst_prop", s(prop)),
        )
    };
    let mut src_lists =
        allocation.filled(if lean { 0 } else { scene.elements.len() }, Vec::new())?;
    let mut dst_lists =
        allocation.filled(if lean { 0 } else { scene.elements.len() }, Vec::new())?;
    let mut oo = Vec::new();
    for (src, dst, prop) in crate::allocation::Temporary::new(connections)? {
        let (src, dst) = (remap[src], remap[dst]);
        if prop.is_empty() {
            allocation.push(&mut oo, (src, dst))?;
        }
        if !lean {
            let c = conn(src, dst, &prop);
            src_lists[src].push(c.clone());
            dst_lists[dst].push(c.clone());
            scene.connections.push(c);
        }
    }
    for (src, dst, name) in crate::allocation::Temporary::new(property_links)? {
        if !lean {
            let (src, dst) = (remap[src], remap[dst]);
            let mut c = conn(src, dst, b"DeformPercent");
            if let V::Obj(o) = &mut c {
                o.set("src_prop", s(&name));
            }
            src_lists[src].push(c.clone());
            dst_lists[dst].push(c.clone());
            scene.connections.push(c);
        }
    }
    if lean {
        drop(remap);
        return project_rest(scene, input, limits, oo);
    }
    let (helper_for, owner_for) = crate::scene_animation::helper_index(
        scene.elements.len(),
        &scene.scale_helpers,
        &allocation,
    )?;
    for (i, e) in scene.elements.iter_mut().enumerate() {
        let mut header = Obj::new()
            .with("type", V::I(e.ty as i64))
            .with(
                "connections_src",
                V::List(std::mem::take(&mut src_lists[i])),
            )
            .with(
                "connections_dst",
                V::List(std::mem::take(&mut dst_lists[i])),
            );
        if let Some(n) = e.node {
            header.set("name", s(&e.name));
            header.set("dom_node", V::Dom(Some(n + 1)));
            let layers = if scene.doc.nodes[n].name == b"Shape" {
                scene_property::PropertyLayers {
                    authored: Vec::new(),
                    defaults: None,
                }
            } else {
                crate::scene_animation::node_layers(
                    &scene.doc,
                    &scene.props,
                    n,
                    e.ty,
                    owner_for[i].is_some(),
                    helper_for[i].is_some(),
                    limits,
                )?
            };
            if scene.doc.nodes[n].name == b"Shape" && e.ty == ElementType::BlendChannel {
                let owner = scene.doc.nodes[n].parent.ok_or("shape: missing geometry")?;
                let parent_props = scene_property::layers_indexed(
                    &scene.doc,
                    &scene.props,
                    owner,
                    limits.max_properties,
                    limits.max_allocation,
                )
                .map_err(crate::api::property_error)?;
                let source = parent_props.find(&e.name).filter(|p| {
                    matches!(
                        p.kind,
                        scene_property::Type::Number | scene_property::Type::Integer
                    )
                });
                let percent = source.map_or(0.0, |p| p.value_real[0]);
                header.set("props", percent_props(&layers, percent, source.is_some()));
            } else if e.ty == ElementType::BlendChannel && layers.authored.is_empty() {
                let direct = scene
                    .doc
                    .nodes
                    .iter()
                    .enumerate()
                    .find(|(_, d)| d.parent == Some(n) && d.name == b"DeformPercent");
                if let Some((d, _)) = direct {
                    let percent =
                        match crate::canon_dom::node_data(&scene.doc, d, scene.ascii, &allocation)?
                        {
                            crate::canon_dom::NodeData::Values(v) => match v.first() {
                                Some(crate::canon_dom::Scalar::Num(_, x)) => *x,
                                _ => 100.0,
                            },
                            _ => 100.0,
                        };
                    header.set("props", percent_props(&layers, percent, false));
                } else {
                    header.set("props", props_value(&layers));
                }
            } else {
                header.set("props", props_value(&layers));
            }
        }
        e.obj.set("element", V::Obj(header));
    }
    project_rest(scene, input, limits, oo)
}

/// `ufbx_scene.nodes` order (`ufbxi_cmp_node_less`): by depth, then the
/// parent's creation index, then scale helpers before ordinary siblings, then
/// creation index. Geometry-transform helpers do not exist under the import
/// profile's `ModifyGeometry` handling.
fn node_list_order(
    scene: &CanonScene<'_>,
    links: &Links,
    limits: &DumpLimits,
) -> Result<Vec<usize>, crate::Error> {
    let allocation = crate::api_alloc::Budget::new(limits.max_allocation);
    let n = scene.elements.len();
    let budget = crate::conversion_budget::Budget::new(
        limits.max_allocation,
        limits.max_animation_work,
        crate::conversion_budget::Path::Helpers,
    );
    let (_, owner_for) =
        crate::scene_animation::helper_index(n, &scene.scale_helpers, &allocation)?;
    let mut nodes =
        allocation.collect((0..n).filter(|&i| scene.elements[i].ty == ElementType::Node))?;
    budget.sort_work(nodes.len())?;
    let key = |i: usize| {
        (
            links.depth[i],
            links.parent[i].map_or(0, |p| scene.created(p)),
            owner_for[i].is_none(),
            scene.created(i),
        )
    };
    allocation.stable_sort(&mut nodes, |&a, &b| key(a).cmp(&key(b)))?;
    Ok(nodes)
}

impl CanonScene<'_> {
    /// Creation index of an element: its position before canonical sorting.
    /// Scenes assembled without projection (unit tests) have none, and then
    /// the element index itself is the creation order.
    pub(crate) fn created(&self, element: usize) -> usize {
        self.creation.get(element).copied().unwrap_or(element)
    }

    /// Element indices of each element type in the order ufbx exposes them
    /// (`ufbx_scene.elements_by_type`): nodes by hierarchy sort, every other
    /// type by creation index. Types without elements are omitted.
    pub fn typed_order(
        &self,
        limits: &DumpLimits,
    ) -> Result<Vec<(ElementType, Vec<usize>)>, crate::Error> {
        let allocation = crate::api_alloc::Budget::new(limits.max_allocation);
        let mut by_type: Vec<(Option<ElementType>, Vec<usize>)> =
            allocation.filled(ElementType::MAX_ID + 1, (None, Vec::new()))?;
        for (i, e) in self.elements.iter().enumerate() {
            let slot = &mut by_type[e.ty as usize];
            slot.0 = Some(e.ty);
            if e.ty != ElementType::Node {
                allocation.push(&mut slot.1, i)?;
            }
        }
        by_type[ElementType::Node as usize].1 =
            allocation.collect(self.node_order.iter().copied())?;
        for (ty, list) in by_type.iter_mut() {
            if *ty != Some(ElementType::Node) {
                allocation.stable_sort(list, |&a, &b| self.created(a).cmp(&self.created(b)))?;
            }
        }
        allocation.collect(
            by_type
                .into_iter()
                .filter_map(|(ty, list)| ty.map(|ty| (ty, list))),
        )
    }
}

/// The projection stages after the element headers.
fn project_rest<'a>(
    mut scene: CanonScene<'a>,
    input: &[u8],
    limits: &DumpLimits,
    oo: Vec<(usize, usize)>,
) -> Result<CanonScene<'a>, crate::Error> {
    let links = project_graph(&mut scene, &oo, limits)?;
    scene.node_order = node_list_order(&scene, &links, limits)?;
    project_globals(&mut scene, input, limits)?;
    project_transforms(&mut scene, &links, &oo, limits)?;
    let edge_bytes = oo
        .capacity()
        .checked_mul(std::mem::size_of::<(usize, usize)>())
        .ok_or(crate::Error::LimitExceeded(crate::Limit::Allocation))?;
    drop(oo);
    crate::allocation::release_live(edge_bytes);
    if !scene.lean {
        // Take bounds and the animation stack structure only feed the
        // canonical records.
        project_takes(&mut scene, limits)?;
    }
    project_meshes(&mut scene, limits)?;
    crate::scene_deform::project(&mut scene, limits)?;
    project_materials(&mut scene, limits)?;
    project_attributes(&mut scene, &links, limits)?;
    drop(links);
    crate::scene_animation::project(&mut scene, limits)?;
    // Animation annotates stored property lists from the source; finalize the
    // baked geometry values after that annotation has rebuilt animated lists.
    reset_baked_properties(&mut scene);
    Ok(scene)
}

/// Lights, cameras and bones (`ufbxi_update_scene` after
/// `ufbxi_postprocess_scene`, so the final metadata units apply; see
/// `scene_attribute`).
fn project_attributes(
    scene: &mut CanonScene<'_>,
    links: &Links,
    limits: &DumpLimits,
) -> Result<(), crate::Error> {
    let a = crate::api_alloc::Budget::new(limits.max_allocation);
    use crate::scene_attribute as sa;
    use crate::scene_node as sn;
    use ElementType::*;
    let f = |name: &str, def: f64| match scene.metadata.get(name) {
        Some(V::F(x)) => *x,
        _ => def,
    };
    let units = sa::SceneUnits {
        geometry_scale: f("geometry_scale", 1.0),
        ortho_size_unit: f("ortho_size_unit", 30.0),
        bone_prop_size_unit: f("bone_prop_size_unit", 1.0),
        bone_prop_limb_length_relative: !matches!(
            scene.metadata.get("bone_prop_limb_length_relative"),
            Some(V::Bool(false))
        ),
    };
    // `ufbxi_update_adjust_transforms`: single-attribute nodes take the
    // target light/camera axes (import profile: both right-handed Y-up).
    const TARGET: [i64; 3] = [0, 2, 4];
    let light_dir = sa::light_direction(TARGET);
    let camera_axes = sn::axis_matrix(TARGET, [4, 2, 1]).map(|_| TARGET);
    let mut direction = crate::allocation::Temporary::new(
        a.filled(scene.elements.len(), sa::DEFAULT_LIGHT_DIRECTION)?,
    )?;
    let mut axes = crate::allocation::Temporary::new(
        a.filled(scene.elements.len(), sa::DEFAULT_CAMERA_AXES)?,
    )?;
    for attribs in &links.attribs {
        if let [a] = attribs[..] {
            match scene.elements[a].ty {
                Light => direction[a] = light_dir.unwrap_or(direction[a]),
                Camera => axes[a] = camera_axes.unwrap_or(axes[a]),
                _ => {}
            }
        }
    }
    for i in 0..scene.elements.len() {
        let (ty @ (Light | Camera | Bone), Some(node)) =
            (scene.elements[i].ty, scene.elements[i].node)
        else {
            continue;
        };
        let props = scene_property::layers_indexed(
            &scene.doc,
            &scene.props,
            node,
            limits.max_properties,
            limits.max_allocation,
        )
        .map_err(crate::api::property_error)?;
        let record = match ty {
            Light if scene.lean => {
                a.push(
                    &mut scene.typed.lights,
                    (i, sa::light(&props, direction[i])),
                )?;
                continue;
            }
            Camera if scene.lean => {
                let camera = sa::camera(&props, &units, axes[i]);
                a.push(&mut scene.typed.cameras, (i, camera))?;
                continue;
            }
            Light => sa::light(&props, direction[i]).to_obj(),
            Camera => sa::camera(&props, &units, axes[i]).to_obj(),
            _ => {
                let sub = string_of(props_of(&scene.doc, node).get(if scene.doc.version < 7000 {
                    1
                } else {
                    2
                }));
                sa::bone(&props, &units, sub == b"Root", &a)?
            }
        };
        for (name, v) in record.0 {
            scene.elements[i].obj.try_set(name, v, &a)?;
        }
    }
    Ok(())
}

/// Destination elements of `e`'s object-object source connections, in ufbx
/// `connections_src` order (`ufbxi_find_src_connections(element, NULL)`).
fn src_object_connections(
    conns: crate::conn_table::List<'_>,
    a: &crate::api_alloc::Budget,
) -> Result<Vec<usize>, crate::Error> {
    a.collect(
        conns
            .iter()
            .filter(|(_, prop)| prop.is_empty())
            .map(|(dst, _)| dst),
    )
}

/// `ufbx_material`, `ufbx_texture`, `ufbx_video` records and
/// `scene.texture_files` (see `scene_material`).
fn project_materials(scene: &mut CanonScene<'_>, limits: &DumpLimits) -> Result<(), crate::Error> {
    let a = crate::api_alloc::Budget::new(limits.max_allocation);
    use crate::scene_material::{self as sm, Env, Item};
    use ElementType::*;
    let types = crate::allocation::Temporary::new(a.collect(scene.elements.iter().map(|e| e.ty))?)?;
    let mut items = Vec::new();
    for (i, e) in scene.elements.iter().enumerate() {
        let (Material | Texture | Video | Shader | ShaderBinding | DisplayLayer, Some(node)) =
            (e.ty, e.node)
        else {
            continue;
        };
        let props = scene_property::layers_indexed(
            &scene.doc,
            &scene.props,
            node,
            limits.max_properties,
            limits.max_allocation,
        )
        .map_err(crate::api::property_error)?;
        a.push(
            &mut items,
            Item {
                element: i,
                ty: e.ty,
                node,
                props,
                dst: dst_connections(scene.conns.dst(i), &a)?,
                src: src_object_connections(scene.conns.src(i), &a)?,
            },
        )?;
    }
    if items.is_empty() {
        return Ok(());
    }
    if scene.doc.version < 7000 {
        crate::legacy::material_textures(scene, &mut items, limits.max_allocation)?;
    }
    let env = Env {
        doc: &scene.doc,
        allocation: &a,
        children: &scene.props,
        ascii: scene.ascii,
        original_file_path: (
            a.bytes(&scene.original_file_path.0)?,
            a.bytes(&scene.original_file_path.1)?,
        ),
        types: &types,
        lean: scene.lean,
    };
    let out = sm::project(&env, &items, limits.max_allocation)?;
    drop(items);
    a.reserve(&mut scene.warnings, out.warnings.len())?;
    scene.warnings.extend(out.warnings);
    scene
        .metadata
        .try_set("num_shader_textures", V::U(out.num_shader_textures), &a)?;
    scene.typed.materials = out.materials;
    scene.typed.textures = out.textures;
    for (i, record) in out.records {
        let obj = &mut scene.elements[i].obj;
        for (name, v) in record.0 {
            obj.set(name, v);
        }
    }
    scene.texture_files = out.texture_files;
    Ok(())
}

/// Node hierarchy and attribute links from object-object connections
/// (ufbx `ufbxi_finalize_scene` node linking; order follows connections).
fn project_graph(
    scene: &mut CanonScene<'_>,
    oo: &[(usize, usize)],
    limits: &DumpLimits,
) -> Result<Links, crate::Error> {
    use ElementType::*;
    let allocation = crate::api_alloc::Budget::new(limits.max_allocation);
    let n = scene.elements.len();
    let budget = crate::conversion_budget::Budget::new(
        limits.max_allocation,
        limits.max_animation_work,
        crate::conversion_budget::Path::Helpers,
    );
    budget.charge(n, 256)?;
    budget.charge(oo.len(), 64)?;
    budget.work(n + oo.len())?;
    let mut parent = crate::allocation::Temporary::new(allocation.filled(n, None)?)?;
    let mut children = allocation.filled(n, Vec::new())?;
    let mut attribs = allocation.filled(n, Vec::new())?;
    let mut instances = crate::allocation::Temporary::new(allocation.filled(n, Vec::new())?)?;
    let mut materials = allocation.filled(n, Vec::new())?;
    for &(src, dst) in oo {
        let (st, dt) = (scene.elements[src].ty, scene.elements[dst].ty);
        if dt != Node {
            continue;
        }
        if st == Material {
            allocation.push(&mut materials[dst], src)?;
        } else if st == Node {
            if parent[src].is_none() && src != 0 {
                parent[src] = Some(dst);
                allocation.push(&mut children[dst], src)?;
            }
        } else if (Mesh..=LodGroup).contains(&st) {
            allocation.push(&mut attribs[dst], src)?;
            allocation.push(&mut instances[src], dst)?;
        }
    }
    if scene.doc.version < 7000 {
        // `ufbxi_finalize_scene`: unparented models belong to the root even
        // though no authored connection exists (notably the 5.8 root layout).
        let mut orphans = allocation
            .collect((1..n).filter(|&i| scene.elements[i].ty == Node && parent[i].is_none()))?;
        budget.sort_work(orphans.len())?;
        orphans.sort_unstable_by_key(|&i| scene.created(i));
        for i in orphans {
            parent[i] = Some(0);
            allocation.push(&mut children[0], i)?;
        }
    }
    let (_, owner_for) =
        crate::scene_animation::helper_index(n, &scene.scale_helpers, &allocation)?;
    // A node with no parent connection hangs from the root: ufbx sets
    // `node->parent = root_node` for it (`ufbxi_finalize_scene`, ufbx.c lines
    // 18938-18943, `allow_nodes_out_of_root` is off), so its children are one
    // level deeper than the node and it is listed among the root's children.
    // ufbx lists the children of a node in creation order (they are slices of the
    // sorted `scene.nodes`, ufbx.c line 21724).
    let mut adopted = false;
    for i in 1..n {
        let e = &scene.elements[i];
        if e.ty == Node && e.node.is_some() && owner_for[i].is_none() && parent[i].is_none() {
            parent[i] = Some(0);
            allocation.push(&mut children[0], i)?;
            adopted = true;
        }
    }
    if adopted {
        budget.sort_work(children[0].len())?;
        allocation.stable_sort(&mut children[0], |&a, &b| {
            scene.created(a).cmp(&scene.created(b))
        })?;
    }
    // ufbxi_cmp_node_less puts scale helpers before ordinary siblings.
    for list in &mut children {
        budget.sort_work(list.len())?;
        allocation.stable_sort(list, |a, b| {
            owner_for[*a]
                .is_none()
                .cmp(&owner_for[*b].is_none())
                .then_with(|| {
                    if scene.doc.version < 7000 {
                        // ufbxi_cmp_node_less: siblings use creation order,
                        // including explicit root connections in legacy files.
                        scene.created(*a).cmp(&scene.created(*b))
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
        })?;
    }
    let mut depth = crate::allocation::Temporary::new(allocation.filled(n, 0u64)?)?;
    let mut done = crate::allocation::Temporary::new(allocation.filled(n, false)?)?;
    let mut path = Vec::new();
    for i in 0..n {
        let mut at = Some(i);
        while let Some(k) = at {
            budget.work(1)?;
            if done[k] {
                break;
            }
            done[k] = true;
            allocation.push(&mut path, k)?;
            at = parent[k];
        }
        let base = at.map_or(0, |k| depth[k] + 1);
        for (d, k) in (base..).zip(path.drain(..).rev()) {
            depth[k] = d;
        }
    }
    let effective_parent =
        allocation.collect((0..n).map(|i| parent[i].or(if i == 0 { None } else { Some(0) })))?;
    for (e, inst) in scene.elements.iter_mut().zip(&mut instances) {
        if (Mesh..=LodGroup).contains(&e.ty) {
            e.instances = std::mem::take(inst);
        }
    }
    if scene.lean {
        let t = &mut scene.typed;
        t.parent = allocation.collect(effective_parent.iter().copied())?;
        t.children = children;
        t.node_materials = materials;
        t.attribs = allocation.try_collect(
            attribs
                .iter()
                .map(|l| allocation.collect(l.iter().copied())),
        )?;
        return Links::new(
            effective_parent,
            allocation
                .collect((0..n).map(|i| depth[i] + u64::from(i != 0 && parent[i].is_none())))?,
            attribs,
        );
    }
    for i in 0..n {
        let ty = scene.elements[i].ty;
        if (Mesh..=LodGroup).contains(&ty) {
            let instances = &scene.elements[i].instances;
            let list = V::List(instances.iter().map(|&k| V::Ref(Some(k))).collect());
            if let Some(V::Obj(h)) = scene.elements[i].obj.get_mut("element") {
                h.set("instances", list);
            }
        }
        if ty != Node {
            continue;
        }
        let first = attribs[i].first().copied();
        let first_ty = first.map(|a| scene.elements[a].ty);
        let obj = &mut scene.elements[i].obj;
        obj.set(
            "parent",
            V::Ref(parent[i].or(if i == 0 { None } else { Some(0) })),
        );
        obj.set(
            "children",
            V::List(children[i].iter().map(|&k| V::Ref(Some(k))).collect()),
        );
        obj.set(
            "node_depth",
            V::U(depth[i] + u64::from(i != 0 && parent[i].is_none())),
        );
        obj.set("is_root", V::Bool(i == 0));
        obj.set(
            "materials",
            V::List(materials[i].iter().map(|&k| V::Ref(Some(k))).collect()),
        );
        if i == 0 {
            // The synthetic root carries identity transforms (ufbx root node).
            const ID: [f64; 12] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
            let quat = || V::Vec(vec![0.0, 0.0, 0.0, 1.0]);
            let tr = || {
                V::Obj(
                    Obj::new()
                        .with("rotation", V::Vec(vec![0.0, 0.0, 0.0, 1.0]))
                        .with("scale", V::Vec(vec![1.0; 3])),
                )
            };
            obj.set("local_transform", tr());
            obj.set("geometry_transform", tr());
            for m in [
                "node_to_parent",
                "node_to_world",
                "geometry_to_node",
                "geometry_to_world",
                "unscaled_node_to_world",
            ] {
                obj.set(m, V::Vec(ID.to_vec()));
            }
            obj.set("adjust_pre_rotation", quat());
            obj.set("adjust_post_rotation", quat());
            for f in [
                "adjust_pre_scale",
                "adjust_post_scale",
                "adjust_translation_scale",
            ] {
                obj.set(f, V::F(1.0));
            }
            obj.set("inherit_scale", V::Vec(vec![1.0; 3]));
            obj.set("visible", V::Bool(true));
        }
        obj.set("attrib", V::Ref(first));
        obj.set(
            "all_attribs",
            V::List(attribs[i].iter().map(|&k| V::Ref(Some(k))).collect()),
        );
        if let (Some(a), Some(t)) = (first, first_ty) {
            obj.set("attrib_type", V::I(t as i64));
            let field = match t {
                Mesh => Some("mesh"),
                Light => Some("light"),
                Camera => Some("camera"),
                Bone => Some("bone"),
                _ => None,
            };
            if let Some(f) = field {
                obj.set(f, V::Ref(Some(a)));
            }
        }
    }
    Links::new(
        effective_parent,
        allocation.collect((0..n).map(|i| depth[i] + u64::from(i != 0 && parent[i].is_none())))?,
        attribs,
    )
}

/// Node hierarchy facts shared by the graph and transform projections.
struct Links {
    /// Effective parent (top-level nodes hang from the synthetic root 0).
    parent: Vec<Option<usize>>,
    /// `ufbx_node.node_depth`.
    depth: Vec<u64>,
    /// Attribute elements in connection order.
    attribs: Vec<Vec<usize>>,
    // Fields drop in declaration order: refund only after their buffers free.
    _release: crate::allocation::Release,
}

impl Links {
    fn new(
        parent: Vec<Option<usize>>,
        depth: Vec<u64>,
        attribs: Vec<Vec<usize>>,
    ) -> Result<Self, crate::Error> {
        let bytes = parent
            .capacity()
            .checked_mul(std::mem::size_of::<Option<usize>>())
            .and_then(|n| {
                depth
                    .capacity()
                    .checked_mul(std::mem::size_of::<u64>())
                    .and_then(|d| n.checked_add(d))
            })
            .and_then(|n| {
                attribs
                    .capacity()
                    .checked_mul(std::mem::size_of::<Vec<usize>>())
                    .and_then(|a| n.checked_add(a))
            })
            .ok_or(crate::Error::LimitExceeded(crate::Limit::Allocation))?;
        let bytes = attribs.iter().try_fold(bytes, |n, a| {
            a.capacity()
                .checked_mul(std::mem::size_of::<usize>())
                .and_then(|b| n.checked_add(b))
                .ok_or(crate::Error::LimitExceeded(crate::Limit::Allocation))
        })?;
        Ok(Self {
            parent,
            depth,
            attribs,
            _release: crate::allocation::Release::new(bytes),
        })
    }
}

/// Node transforms under the import profile options (see `scene_node` for the ported
/// arithmetic): `geometry_transform_handling = MODIFY_GEOMETRY`,
/// `inherit_mode_handling = COMPENSATE`, `space_conversion = MODIFY_GEOMETRY`,
/// target axes right-handed Y-up, `target_unit_meters = 1`, mirror axis Z,
/// target camera and light axes right-handed Y-up.
fn project_transforms(
    scene: &mut CanonScene<'_>,
    links: &Links,
    oo: &[(usize, usize)],
    limits: &DumpLimits,
) -> Result<(), crate::Error> {
    let a = crate::api_alloc::Budget::new(limits.max_allocation);
    use crate::scene_node::{self as sn, Adjust, NodeProps};
    use ElementType::*;
    let n = scene.elements.len();
    let is_node =
        crate::allocation::Temporary::new(a.collect(scene.elements.iter().map(|e| e.ty == Node))?)?;
    let (helper_for, owner_for) =
        crate::scene_animation::helper_index(n, &scene.scale_helpers, &a)?;
    // Properties through the template chain (`ufbxi_find_*`).
    let mut layers = crate::fallible_map::Map::new();
    for (slot, e) in scene.elements.iter().enumerate() {
        if let (Node, Some(d)) = (e.ty, e.node) {
            let value = crate::scene_animation::node_layers(
                &scene.doc,
                &scene.props,
                d,
                e.ty,
                owner_for[slot].is_some(),
                helper_for[slot].is_some(),
                limits,
            )?;
            layers.try_insert(slot, value, &a)?;
        }
    }
    if scene.doc.version < 6000 {
        // `ufbxi_add_connections_to_elements`: pre-6000 defaults live only in the
        // take channels. Install missing transform props before node updates.
        for (i, e) in scene
            .elements
            .iter()
            .enumerate()
            .filter(|(_, e)| e.ty == ElementType::AnimValue)
        {
            let Some(source) = e.node else {
                continue;
            };
            let defaults =
                crate::legacy::defaults(&scene.doc, &scene.props, source, scene.ascii, &a)?;
            for (dst, name) in scene.conns.src(i) {
                let (nm, kind): (&[u8], scene_property::Type) = match name {
                    b"Lcl Translation" => (b"Lcl Translation", scene_property::Type::Translation),
                    b"Lcl Rotation" => (b"Lcl Rotation", scene_property::Type::Rotation),
                    b"Lcl Scaling" => (b"Lcl Scaling", scene_property::Type::Scaling),
                    _ => continue,
                };
                if let Some(l) = layers.get_mut(&dst) {
                    if l.find(nm).is_none() {
                        a.push(
                            &mut l.authored,
                            AuthoredProperty {
                                source_node: source,
                                name: nm,
                                kind,
                                flags: 0x3001,
                                value_int: 0,
                                value_real: [defaults[0], defaults[1], defaults[2], 0.0],
                                value_str: b"",
                                value_blob: b"",
                            },
                        )?;
                        l.authored.sort_unstable_by(|a, b| a.name.cmp(b.name));
                    }
                }
            }
        }
    }
    let find = |i: usize, name: &[u8]| layers.get(&i).and_then(|l| l.find(name));
    let vec3 = |i: usize, name: &[u8], d: [f64; 3]| {
        find(i, name).map_or(d, |p| [p.value_real[0], p.value_real[1], p.value_real[2]])
    };
    let int = |i: usize, name: &[u8], d: i64| find(i, name).map_or(d, |p| p.value_int);

    // Source axes and units (`ufbxi_update_scene_settings`).
    let doc = &scene.doc;
    let mut global = Vec::new();
    if let Some(g) = doc.nodes.iter().position(|x| {
        x.name == b"GlobalSettings"
            && (x.parent.is_none()
                || (doc.version < 7000
                    && x.parent.is_some_and(|p| doc.nodes[p].name == b"Objects")))
    }) {
        global = scene_property::authored_indexed(
            doc,
            &scene.props,
            g,
            limits.max_properties,
            limits.max_allocation,
        )
        .map_err(crate::api::property_error)?;
    }
    let gfind = |name: &[u8]| global.iter().find(|p| p.name == name);
    let gint = |name: &[u8], d: i64| gfind(name).map_or(d, |p| p.value_int);
    let axis = |a: &[u8], s: &[u8]| {
        let (a, s) = (gint(a, 3), gint(s, 2));
        match a {
            0..=2 => a * 2 + i64::from(s <= 0),
            _ => 6,
        }
    };
    let src_axes = [
        axis(b"CoordAxis", b"CoordAxisSign"),
        axis(b"UpAxis", b"UpAxisSign"),
        axis(b"FrontAxis", b"FrontAxisSign"),
    ];
    let unit_factor = gfind(b"UnitScaleFactor").map_or(1.0, |p| p.value_real[0]);
    let unit_meters = sn::round_if_near(unit_factor * 0.01);

    // `ufbxi_transform_to_axes`.
    const TARGET: [i64; 3] = [0, 2, 4];
    let mut axis_matrix = [0.0; 12];
    let mut mirror_axis = 0;
    if sn::axes_valid(src_axes) {
        if let Some(m) = sn::axis_matrix(src_axes, TARGET) {
            axis_matrix = m;
            if sn::matrix_determinant(&axis_matrix) < 0.0 {
                mirror_axis = 3;
                sn::mirror_matrix_dst(&mut axis_matrix, mirror_axis);
            }
        }
    }
    // `ufbxi_scale_units`.
    let mut unit_scale = 1.0;
    if unit_meters > 0.0 {
        let ratio = sn::round_if_near(unit_meters / sn::round_if_near(1.0));
        if ratio != 1.0 {
            unit_scale = ratio;
        }
    }

    // Inherit modes (`ufbxi_read_model`, COMPENSATE leaves `inherit_mode` NORMAL).
    let original = crate::allocation::Temporary::new(a.collect((0..n).map(|i| {
        match int(i, b"InheritType", -1) {
            0 if is_node[i] => 2,
            2 if is_node[i] => 1,
            _ => 0,
        }
    }))?)?;
    // `ufbxi_pre_finalize_scene`: scale compensation for unscaled children.
    let mut unscaled_children = crate::allocation::Temporary::new(a.filled(n, false)?)?;
    for &(src, dst) in oo {
        if is_node[src] && is_node[dst] && dst != 0 && original[src] != 0 {
            unscaled_children[dst] = true;
        }
    }
    let mut compensate_parent = crate::allocation::Temporary::new(a.filled(n, false)?)?;
    for i in 0..n {
        if !unscaled_children[i] {
            continue;
        }
        let scale = vec3(i, b"Lcl Scaling", [1.0; 3]);
        let r = scale[0];
        let (dx, dy, dz) = (
            (scale[0] - r).abs(),
            (scale[1] - r).abs(),
            (scale[2] - r).abs(),
        );
        if dx + dy + dz >= 0.001_f32 as f64 || scale[0].abs() <= 0.01_f32 as f64 {
            // ufbx inserts a scale helper node here (`ufbxi_setup_scale_helper`).
            continue;
        }
        if (scale[0] - 1.0).abs() >= 0.001_f32 as f64 {
            compensate_parent[i] = true;
        }
    }

    // `ufbxi_update_adjust_transforms`.
    let mut root = sn::IDENTITY_TRANSFORM;
    if axis_matrix.iter().any(|&x| x != 0.0) {
        root = sn::matrix_to_transform(&axis_matrix);
    }
    for s in root.scale.iter_mut() {
        *s *= unit_scale;
    }
    let root_scale = {
        let m = |a: f64, b: f64| if a < b { a } else { b };
        m(m(root.scale[0], root.scale[1]), root.scale[2])
    };
    let post_rotation =
        |src: [i64; 3]| sn::axis_matrix(TARGET, src).map(|m| sn::matrix_to_transform(&m).rotation);
    let light_post = post_rotation([0, 5, 2]);
    let camera_post = post_rotation([4, 2, 1]);
    let order: Vec<usize> = {
        let mut v: Vec<usize> = a.collect((0..n).filter(|&i| is_node[i]))?;
        a.stable_sort(&mut v, |&i, &j| {
            (links.depth[i], owner_for[i].is_none()).cmp(&(links.depth[j], owner_for[j].is_none()))
        })?;
        v
    };
    let mut adjust = crate::fallible_map::Map::new();
    let mut inherit_node = crate::allocation::Temporary::new(a.filled(n, None)?)?;
    for &i in &order {
        let mut adj = Adjust::default();
        if i != 0 {
            adj.mirror_axis = mirror_axis;
            if links.depth[i] <= 1 {
                adj.pre_rotation = root.rotation;
            }
            adj.translation_scale = root_scale;
            adj.has_adjust_transform = true;
        }
        if let Some(p) = links.parent[i] {
            // `has_root_adjust_transform` is only set under ADJUST_TRANSFORMS.
            if compensate_parent[p] && original[i] == 1 {
                let scale = vec3(p, b"Lcl Scaling", [1.0; 3]);
                let mut size = scale[0];
                if (scale[1] - 1.0).abs() < (size - 1.0).abs() {
                    size = scale[1];
                }
                if (scale[2] - 1.0).abs() < (size - 1.0).abs() {
                    size = scale[2];
                }
                adj.post_scale *= 1.0 / size;
                adj.has_adjust_transform = true;
            }
            inherit_node[i] = match original[i] {
                2 => Some(p),
                1 => inherit_node[p],
                _ => None,
            };
        }
        if links.attribs[i].len() == 1 {
            let ty = scene.elements[links.attribs[i][0]].ty;
            if let (Light, Some(q)) | (Camera, Some(q)) =
                (ty, if ty == Light { light_post } else { camera_post })
            {
                adj.post_rotation = q;
                adj.has_adjust_transform = true;
            }
        }
        adjust.try_insert(i, adj, &a)?;
    }

    // A single mesh instance bakes its geometric transform into vertices.
    // Shared vertices cannot take different offsets. Keep each such
    // transform on the attachment, separate from the local node transform
    // so children do not inherit it. Static and sampled poses use the same
    // NodeProps.
    let mut states = NodeStates::new(&scene.elements, &a)?;
    let mut eval_nodes = Vec::new();
    let mut eval_slot = crate::allocation::Temporary::new(a.filled(n, None)?)?;
    // Public node order (`ufbx_scene.nodes`), not canonical element order.
    for &i in &scene.node_order {
        if is_node[i] {
            eval_slot[i] = Some(eval_nodes.len());
            a.push(
                &mut eval_nodes,
                crate::animation::NodeEval {
                    element: i,
                    parent: None,
                    props: NodeProps::default(),
                    adjust: *adjust
                        .get(&i)
                        .ok_or(crate::Error::InvalidData("missing node adjustment"))?,
                    rotation_order: 0,
                    use_rotation_space: false,
                    translation_scale: None,
                    inherited_scale: None,
                    is_scale_helper: false,
                    own_helper: None,
                    inherit_helper: None,
                },
            )?;
        }
    }
    scene.animation.node_order = a.collect(order.iter().filter_map(|&i| eval_slot[i]))?;
    if scene.lean {
        scene.typed.visible = a.filled(n, true)?;
    }
    for &i in &order {
        let rotation_order = {
            let v = int(i, b"RotationOrder", 0);
            if (0..=6).contains(&v) {
                v
            } else {
                0
            }
        };
        let euler = vec3(i, b"Lcl Rotation", [0.0; 3]);
        let a = adjust
            .get(&i)
            .ok_or(crate::Error::InvalidData("missing node adjustment"))?;
        let (state, use_rotation_space) = if i == 0 {
            (sn::root_state(), false)
        } else {
            let use_rs =
                int(i, b"RotationActive", 1) != 0 && int(i, b"RotationSpaceForLimitOnly", 0) == 0;
            let mut p = NodeProps {
                translation: vec3(i, b"Lcl Translation", [0.0; 3]),
                rotation: euler,
                scaling: vec3(i, b"Lcl Scaling", [1.0; 3]),
                pre_rotation: vec3(i, b"PreRotation", [0.0; 3]),
                post_rotation: vec3(i, b"PostRotation", [0.0; 3]),
                rotation_offset: vec3(i, b"RotationOffset", [0.0; 3]),
                rotation_pivot: vec3(i, b"RotationPivot", [0.0; 3]),
                scaling_offset: vec3(i, b"ScalingOffset", [0.0; 3]),
                scaling_pivot: vec3(i, b"ScalingPivot", [0.0; 3]),
                ..NodeProps::default()
            };
            if links.attribs[i].first().is_some_and(|&attr| {
                let element = &scene.elements[attr];
                element.ty == ElementType::Mesh && element.instances.len() > 1
            }) {
                p.geometric_translation = vec3(i, b"GeometricTranslation", [0.0; 3]);
                p.geometric_rotation = vec3(i, b"GeometricRotation", [0.0; 3]);
                p.geometric_scaling = vec3(i, b"GeometricScaling", [1.0; 3]);
            }
            if let Some(slot) = eval_slot[i] {
                eval_nodes[slot] = crate::animation::NodeEval {
                    element: i,
                    parent: links.parent[i].and_then(|p| eval_slot[p]),
                    props: p,
                    adjust: *a,
                    rotation_order,
                    use_rotation_space: use_rs,
                    translation_scale: links.parent[i]
                        .and_then(|p| helper_for[p].filter(|&h| h != i).and_then(|h| eval_slot[h])),
                    inherited_scale: owner_for[i]
                        .and_then(|_| links.parent[i])
                        .and_then(|p| inherit_node[p])
                        .and_then(|p| helper_for[p])
                        .and_then(|h| eval_slot[h]),
                    is_scale_helper: owner_for[i].is_some(),
                    own_helper: helper_for[i].and_then(|h| eval_slot[h]),
                    inherit_helper: inherit_node[i]
                        .and_then(|p| helper_for[p])
                        .and_then(|h| eval_slot[h]),
                };
            }
            let config = &eval_nodes[eval_slot[i].unwrap()];
            let translation_scale = config
                .translation_scale
                .and_then(|slot| states.get(eval_nodes[slot].element).map(|s| s.local.scale));
            let mut local = sn::get_transform(&p, rotation_order, use_rs, a, translation_scale);
            if let Some(slot) = config.inherited_scale {
                if let Some(st) = states.get(eval_nodes[slot].element) {
                    for c in 0..3 {
                        local.scale[c] *= st.local.scale[c];
                    }
                }
            }
            let geometry = sn::get_geometry_transform(&p, a);
            let parent = links.parent[i].and_then(|q| states.get(q));
            (sn::update_node(local, geometry, parent), use_rs)
        };
        let visible = int(i, b"Visibility", 1) != 0;
        if scene.lean {
            scene.typed.visible[i] = visible;
            states.set(i, state)?;
            continue;
        }
        let obj = &mut scene.elements[i].obj;
        let tr = |t: &sn::Transform| {
            V::Obj(
                Obj::new()
                    .with("translation", V::Vec(t.translation.to_vec()))
                    .with("rotation", V::Vec(t.rotation.to_vec()))
                    .with("scale", V::Vec(t.scale.to_vec())),
            )
        };
        obj.set("inherit_mode", V::I(0));
        if let Some(h) = helper_for[i] {
            obj.set("scale_helper", V::Ref(Some(h)));
        }
        obj.set("is_scale_helper", V::Bool(owner_for[i].is_some()));
        obj.set("original_inherit_mode", V::I(original[i]));
        obj.set("local_transform", tr(&state.local));
        obj.set("geometry_transform", tr(&state.geometry));
        obj.set("inherit_scale", V::Vec(state.inherit_scale.to_vec()));
        obj.set("inherit_scale_node", V::Ref(inherit_node[i]));
        obj.set("rotation_order", V::I(rotation_order));
        obj.set("euler_rotation", V::Vec(euler.to_vec()));
        obj.set("node_to_parent", V::Vec(state.node_to_parent.to_vec()));
        obj.set("node_to_world", V::Vec(state.node_to_world.to_vec()));
        obj.set("geometry_to_node", V::Vec(state.geometry_to_node.to_vec()));
        obj.set(
            "geometry_to_world",
            V::Vec(state.geometry_to_world.to_vec()),
        );
        obj.set(
            "unscaled_node_to_world",
            V::Vec(state.unscaled_node_to_world.to_vec()),
        );
        obj.set("adjust_pre_translation", V::Vec(a.pre_translation.to_vec()));
        obj.set("adjust_pre_rotation", V::Vec(a.pre_rotation.to_vec()));
        obj.set("adjust_pre_scale", V::F(a.pre_scale));
        obj.set("adjust_post_rotation", V::Vec(a.post_rotation.to_vec()));
        obj.set("adjust_post_scale", V::F(a.post_scale));
        obj.set("adjust_translation_scale", V::F(a.translation_scale));
        obj.set("adjust_mirror_axis", V::I(a.mirror_axis));
        obj.set("visible", V::Bool(visible));
        obj.set(
            "has_geometry_transform",
            V::Bool(state.has_geometry_transform),
        );
        obj.set("use_rotation_space", V::Bool(use_rotation_space));
        obj.set("has_adjust_transform", V::Bool(a.has_adjust_transform));
        obj.set(
            "has_root_adjust_transform",
            V::Bool(a.has_root_adjust_transform),
        );
        obj.set("is_scale_compensate_parent", V::Bool(compensate_parent[i]));
        states.set(i, state)?;
    }
    scene
        .metadata
        .try_set("root_rotation", V::Vec(a.collect(root.rotation)?), &a)?;
    scene.metadata.try_set("root_scale", V::F(1.0), &a)?;
    scene
        .metadata
        .try_set("geometry_scale", V::F(root_scale), &a)?;
    scene
        .metadata
        .try_set("mirror_axis", V::I(mirror_axis), &a)?;
    // End of `ufbxi_modify_geometry`: the Blender binary exporter's
    // orthographic size follows the geometry scale.
    let ortho_size_unit = if scene.exporter == EXPORTER_BLENDER_BINARY {
        1.0 / root_scale
    } else {
        30.0
    };
    scene
        .metadata
        .try_set("ortho_size_unit", V::F(ortho_size_unit), &a)?;
    scene.node_states = states;
    scene.animation.nodes = eval_nodes;
    // `ufbxi_modify_geometry` prefetch: geometric transforms of every node.
    let mut geometry_modify = Vec::new();
    for &i in &order {
        if i == 0 {
            continue;
        }
        let p = NodeProps {
            geometric_translation: vec3(i, b"GeometricTranslation", [0.0; 3]),
            geometric_rotation: vec3(i, b"GeometricRotation", [0.0; 3]),
            geometric_scaling: vec3(i, b"GeometricScaling", [1.0; 3]),
            ..NodeProps::default()
        };
        let t = sn::get_geometry_transform(
            &p,
            adjust
                .get(&i)
                .ok_or(crate::Error::InvalidData("missing node adjustment"))?,
        );
        if !sn::is_transform_identity(&t) {
            a.push(&mut geometry_modify, (i, sn::transform_to_matrix(&t)))?;
        }
    }
    geometry_modify.sort_unstable_by_key(|(i, _)| *i);
    scene.geometry_modify = geometry_modify;
    Ok(())
}

fn reset_baked_properties(scene: &mut CanonScene<'_>) {
    // ufbxi_modify_geometry, ufbx.c:21313-21329: reset stored own
    // geometric properties after preserving the matrix used to bake geometry.
    if !scene.lean {
        for node in scene
            .elements
            .iter_mut()
            .filter(|e| e.ty == ElementType::Node)
        {
            let Some(V::Obj(element)) = node.obj.get_mut("element") else {
                continue;
            };
            let Some(V::Obj(props)) = element.get_mut("props") else {
                continue;
            };
            let Some(V::Obj(props)) = props.get_mut("props") else {
                continue;
            };
            let Some(V::List(props)) = props.get_mut("data") else {
                continue;
            };
            for prop in props {
                let V::Obj(prop) = prop else { continue };
                let value = match prop.get("name") {
                    Some(V::Bytes(name))
                        if name == b"GeometricTranslation" || name == b"GeometricRotation" =>
                    {
                        0.0
                    }
                    Some(V::Bytes(name)) if name == b"GeometricScaling" => 1.0,
                    _ => continue,
                };
                prop.set("value_int", V::I(if value == 0.0 { 0 } else { 1 }));
                prop.set("value_real_arr", V::Vec(vec![value, value, value, 0.0]));
            }
        }
    }
}

/// `connections_dst` of an element in ufbx order (stable by `dst_prop`).
fn dst_connections(
    conns: crate::conn_table::List<'_>,
    a: &crate::api_alloc::Budget,
) -> Result<Vec<(usize, Vec<u8>)>, crate::Error> {
    let mut out = a.try_collect(conns.iter().map(|(i, p)| Ok((i, a.bytes(p)?))))?;
    a.stable_sort(&mut out, |a, b| a.1.cmp(&b.1))?;
    Ok(out)
}

/// `ufbx_mesh` records (see `scene_geometry`) and the scene's
/// `metadata.max_face_triangles`.
fn project_meshes(scene: &mut CanonScene<'_>, limits: &DumpLimits) -> Result<(), crate::Error> {
    let a = crate::api_alloc::Budget::new(limits.max_allocation);
    use crate::scene_geometry::{convert_mesh, project_mesh, MeshEnv, MeshLinks};
    use ElementType::*;
    let mut children = a.filled(scene.doc.nodes.len(), Vec::new())?;
    for (i, node) in scene.doc.nodes.iter().enumerate() {
        if let Some(p) = node.parent {
            a.push(&mut children[p], i)?;
        }
    }
    let geometry_scale = match scene.metadata.get("geometry_scale") {
        Some(V::F(x)) => *x,
        _ => 1.0,
    };
    let mirror_axis = match scene.metadata.get("mirror_axis") {
        Some(V::I(x)) => *x,
        _ => 0,
    };
    let mut jobs = Vec::new();
    for (i, e) in scene.elements.iter().enumerate() {
        let (Mesh, Some(node)) = (e.ty, e.node) else {
            continue;
        };
        let instances = &e.instances;
        let ty = |k: usize| scene.elements[k].ty;
        let mut searched = a.collect([dst_connections(scene.conns.dst(i), &a)?])?;
        if let Some(&f) = instances.first() {
            a.push(&mut searched, dst_connections(scene.conns.dst(f), &a)?)?;
        }
        let mut links = MeshLinks::default();
        for conns in &searched {
            links.materials = a.collect(
                conns
                    .iter()
                    .filter(|(s, p)| p.is_empty() && ty(*s) == Material)
                    .map(|(s, _)| *s),
            )?;
            if !links.materials.is_empty() {
                break;
            }
        }
        let fetch = |want: ElementType| -> Result<Vec<usize>, crate::Error> {
            let mut out: Vec<usize> = Vec::new();
            let mut seen = crate::fallible_map::Set::new();
            for conns in &searched {
                for (s, p) in conns {
                    if p.is_empty() && ty(*s) == want && seen.try_insert(*s, &a)? {
                        a.push(&mut out, *s)?;
                    }
                }
            }
            Ok(out)
        };
        links.skin_deformers = fetch(SkinDeformer)?;
        links.blend_deformers = fetch(BlendDeformer)?;
        links.cache_deformers = fetch(CacheDeformer)?;
        for conns in &searched {
            for (s, _) in conns {
                if matches!(ty(*s), SkinDeformer | BlendDeformer | CacheDeformer) {
                    a.push(&mut links.all_deformers, *s)?;
                }
            }
        }
        if scene.doc.version < 7000 {
            for list in [
                &mut links.skin_deformers,
                &mut links.blend_deformers,
                &mut links.cache_deformers,
                &mut links.all_deformers,
            ] {
                list.sort_unstable_by_key(|&i| scene.created(i));
            }
        }
        if instances.len() == 1 {
            links.geometry_to_node = scene
                .geometry_modify
                .binary_search_by_key(&instances[0], |(i, _)| *i)
                .ok()
                .map(|slot| scene.geometry_modify[slot].1);
        }
        a.push(&mut jobs, (i, node, links))?;
    }
    let env = MeshEnv {
        doc: &scene.doc,
        allocation: &a,
        children: &children,
        ascii: scene.ascii,
        geometry_scale,
        mirror_axis,
    };
    let mut max_face_triangles = 0;
    for (i, node, links) in jobs {
        if scene.lean {
            match convert_mesh(&env, node, &links) {
                Ok(m) => a.push(&mut scene.typed.meshes, (i, m, links.materials))?,
                Err(
                    e @ (crate::Error::Allocation
                    | crate::Error::ResourceLimit(_)
                    | crate::Error::LimitExceeded(_)),
                ) => return Err(e),
                Err(e) => a.push(
                    &mut scene.warnings,
                    a.format(format_args!("{}: {e}", scene.elements[i].key_display()))?,
                )?,
            }
            continue;
        }
        let obj = &mut scene.elements[i].obj;
        match project_mesh(&env, node, &links, obj) {
            Ok(t) => max_face_triangles = max_face_triangles.max(t),
            Err(
                e @ (crate::Error::Allocation
                | crate::Error::ResourceLimit(_)
                | crate::Error::LimitExceeded(_)),
            ) => return Err(e),
            Err(e) => a.push(
                &mut scene.warnings,
                a.format(format_args!("{}: {e}", scene.elements[i].key_display()))?,
            )?,
        }
    }
    if scene.lean {
        return Ok(());
    }
    scene
        .metadata
        .set("max_face_triangles", V::U(max_face_triangles));
    Ok(())
}

/// `ufbx_exporter` values (ufbx.h 0.23.1).
const EXPORTER_UNKNOWN: i64 = 0;
const EXPORTER_FBX_SDK: i64 = 1;
const EXPORTER_BLENDER_BINARY: i64 = 2;
const EXPORTER_BLENDER_ASCII: i64 = 3;
const EXPORTER_MOTION_BUILDER: i64 = 4;
const EXPORTER_UFBX_WRITE: i64 = 5;

/// `ufbxi_match_version_string`: lowercase letters match either case, `' '`
/// skips blanks, `'-'` skips past the next `-`, punctuation matches itself and
/// `'?'` reads a decimal number (wrapping `uint32_t` arithmetic). Prefix match.
fn match_version_string(fmt: &[u8], s: &[u8], version: &mut [u32; 3]) -> bool {
    let (mut pos, mut ix) = (0usize, 0usize);
    for &c in fmt {
        match c {
            b'a'..=b'z' => {
                match s.get(pos) {
                    Some(&b)
                        if b == c || i32::from(i8::from_ne_bytes([b])) + 32 == i32::from(c) => {}
                    _ => return false,
                }
                pos += 1;
            }
            b' ' => {
                while matches!(s.get(pos), Some(b' ' | b'\t')) {
                    pos += 1;
                }
            }
            b'-' => {
                while s.get(pos).is_some_and(|&b| b != b'-') {
                    pos += 1;
                }
                if pos >= s.len() {
                    return false;
                }
                pos += 1;
            }
            b'?' => {
                let start = pos;
                let mut num = 0u32;
                while let Some(&b) = s.get(pos).filter(|b| b.is_ascii_digit()) {
                    num = num.wrapping_mul(10).wrapping_add(u32::from(b - b'0'));
                    pos += 1;
                }
                if pos == start {
                    return false;
                }
                version[ix] = num;
                ix += 1;
            }
            _ => {
                if s.get(pos) != Some(&c) {
                    return false;
                }
                pos += 1;
            }
        }
    }
    true
}

/// `ufbx_pack_version` (unsigned 32-bit arithmetic).
fn pack_version(major: u32, minor: u32, patch: u32) -> u32 {
    major
        .wrapping_mul(1_000_000)
        .wrapping_add(minor.wrapping_mul(1000))
        .wrapping_add(patch)
}

/// `ufbxi_match_exporter`: (exporter, exporter_version) from the creator
/// string, keeping `detected` (the ASCII magic-comment Blender detection)
/// when no pattern matches.
fn match_exporter(creator: &[u8], detected: i64) -> (i64, u32) {
    let mut v = [0u32; 3];
    if match_version_string(b"blender-- ?.?.?", creator, &mut v) {
        (EXPORTER_BLENDER_BINARY, pack_version(v[0], v[1], v[2]))
    } else if match_version_string(b"blender- ?.?", creator, &mut v) {
        (EXPORTER_BLENDER_BINARY, pack_version(v[0], v[1], 0))
    } else if match_version_string(b"blender version ?.?", creator, &mut v) {
        (EXPORTER_BLENDER_ASCII, pack_version(v[0], v[1], 0))
    } else if match_version_string(b"fbx sdk/fbx plugins version ?.?", creator, &mut v) {
        (EXPORTER_FBX_SDK, pack_version(v[0], v[1], 0))
    } else if match_version_string(b"fbx sdk/fbx plugins build ?", creator, &mut v) {
        (
            EXPORTER_FBX_SDK,
            pack_version(v[0] / 10000, v[0] / 100 % 100, v[0] % 100),
        )
    } else if match_version_string(b"motionbuilder version ?.?", creator, &mut v)
        || match_version_string(b"motionbuilder/mocap/online version ?.?", creator, &mut v)
    {
        (EXPORTER_MOTION_BUILDER, pack_version(v[0], v[1], 0))
    } else if match_version_string(b"ufbx_write", creator, &mut v) {
        (EXPORTER_UFBX_WRITE, pack_version(0, 0, 1))
    } else {
        (detected, 0)
    }
}

/// `ufbxi_ascii_skip_whitespace` first-comment handling: when the leading
/// comment is the `; FBX d.d.d` magic, a second line starting
/// `; Created by Blender` marks the Blender 6100 ASCII exporter.
fn ascii_blender_comment(input: &[u8]) -> bool {
    let mut pos = usize::from(input.starts_with(b"\xef\xbb\xbf")) * 3;
    let byte = |i: usize| input.get(i).copied().unwrap_or(0);
    while matches!(byte(pos), b' ' | b'\t' | b'\r' | b'\n') {
        pos += 1;
    }
    if byte(pos) != b';' {
        return false;
    }
    // `ufbxi_ascii_parse_version`: " FBX ?.?.?" after the `;`.
    pos += 1;
    while matches!(byte(pos), b' ' | b'\t') {
        pos += 1;
    }
    if !input.get(pos..).is_some_and(|r| r.starts_with(b"FBX")) {
        return false;
    }
    pos += 3;
    while matches!(byte(pos), b' ' | b'\t') {
        pos += 1;
    }
    for (i, want_digit) in [true, false, true, false, true].into_iter().enumerate() {
        let b = byte(pos + i);
        if want_digit != b.is_ascii_digit() || (!want_digit && b != b'.') {
            return false;
        }
    }
    // Match the syntax parser's record boundaries. Skipping a bare CR
    // here silently drops the top-level creator and exporter defaults.
    pos += 5;
    while !matches!(byte(pos), b'\n' | b'\r' | 0) {
        pos += 1;
    }
    match (byte(pos), byte(pos + 1)) {
        (b'\r', b'\n') => pos += 2,
        (b'\r' | b'\n', _) => pos += 1,
        _ => return false,
    }
    input[pos..].starts_with(b"; Created by Blender")
}

fn project_globals(
    scene: &mut CanonScene<'_>,
    input: &[u8],
    limits: &DumpLimits,
) -> Result<(), crate::Error> {
    let a = crate::api_alloc::Budget::new(limits.max_allocation);
    let doc = &scene.doc;
    let find_top = |name: &[u8]| {
        doc.nodes
            .iter()
            .position(|n| n.parent.is_none() && n.name == name)
    };
    let mut global_props = Vec::new();
    if let Some(g) = find_top(b"GlobalSettings").or_else(|| {
        if doc.version < 7000 {
            doc.nodes.iter().position(|n| n.name == b"GlobalSettings")
        } else {
            None
        }
    }) {
        global_props = scene_property::authored_indexed(
            doc,
            &scene.props,
            g,
            limits.max_properties,
            limits.max_allocation,
        )
        .map_err(crate::api::property_error)?;
        if !scene.lean {
            scene.settings.try_set(
                "props",
                V::Obj(Obj::new().try_with(
                    "props",
                    V::Obj(Obj::new().try_with(
                        "data",
                        V::List(global_props.iter().map(prop_obj).collect()),
                        &a,
                    )?),
                    &a,
                )?),
                &a,
            )?;
        }
    }
    if doc.version < 7000 {
        crate::legacy::settings(doc, &scene.props, &mut global_props, &a)?;
        if !scene.lean {
            scene.settings.try_set(
                "props",
                V::Obj(Obj::new().try_with(
                    "props",
                    V::Obj(Obj::new().try_with(
                        "data",
                        V::List(a.collect(global_props.iter().map(prop_obj))?),
                        &a,
                    )?),
                    &a,
                )?),
                &a,
            )?;
        }
    }
    // ufbxi_update_scene_settings (ufbx.c 0.23.1).
    let find = |name: &[u8]| global_props.iter().find(|p| p.name == name);
    let find_int = |name: &[u8], d: i64| find(name).map_or(d, |p| p.value_int);
    let find_real = |name: &[u8], d: f64| find(name).map_or(d, |p| p.value_real[0]);
    let find_axis = |axis: &[u8], sign: &[u8]| {
        let (a, s) = (find_int(axis, 3), find_int(sign, 2));
        match a {
            0..=2 => a * 2 + i64::from(s <= 0),
            _ => 6,
        }
    };
    let find_enum = |name: &[u8], d: i64, max: i64| {
        let v = find_int(name, d);
        if (0..=max).contains(&v) {
            v
        } else {
            d
        }
    };
    let round_if_near = |value: f64| {
        let targets = [
            0.0, 1e-8, 1e-7, 1e-6, 1e-5, 1e-4, 1e-3, 1e-2, 1e-1, 1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6,
            1e7, 1e8, 1e9,
        ];
        for target in targets {
            let error = (target * 9.536_743_164_062_5e-7f64)
                .abs()
                .max(7.523_163_845_262_64e-37);
            if value >= target - error && value <= target + error {
                return target;
            }
        }
        value
    };
    const FPS: [f32; 18] = [
        30.0, 120.0, 100.0, 60.0, 50.0, 48.0, 30.0, 30.0, 29.97, 29.97, 25.0, 24.0, 1000.0, 23.976,
        24.0, 96.0, 72.0, 59.94,
    ];
    let unit = find_real(b"UnitScaleFactor", 1.0);
    let original_unit = find_real(b"OriginalUnitScaleFactor", unit);
    let time_mode = find_enum(b"TimeMode", 11, 17);
    let fps = if time_mode != 14 {
        f64::from(FPS[usize::try_from(time_mode).unwrap()])
    } else {
        find_real(b"CustomFrameRate", 24.0)
    };
    scene.settings.try_set("frames_per_second", V::F(fps), &a)?;
    scene.settings.try_set("time_mode", V::I(time_mode), &a)?;
    scene
        .settings
        .try_set("time_protocol", V::I(find_enum(b"TimeProtocol", 2, 2)), &a)?;
    scene
        .settings
        .try_set("snap_mode", V::I(find_enum(b"SnapOnFrameMode", 0, 3)), &a)?;
    scene.settings.try_set(
        "ambient_color",
        V::Vec(a.collect(
            find(b"AmbientColor").map_or([0.0; 3], |p| p.value_real[..3].try_into().unwrap()),
        )?),
        &a,
    )?;
    scene.settings.try_set(
        "default_camera",
        V::Bytes(a.bytes(find(b"DefaultCamera").map_or(&b""[..], |p| p.value_str))?),
        &a,
    )?;
    scene.settings.try_set(
        "original_axis_up",
        V::I(find_axis(b"OriginalUpAxis", b"OriginalUpAxisSign")),
        &a,
    )?;
    scene.settings.try_set(
        "original_unit_meters",
        V::F(round_if_near(original_unit * 0.01)),
        &a,
    )?;
    // ufbxi_transform_to_axes leaves unknown source axes unchanged.
    let source_axes = [
        find_axis(b"CoordAxis", b"CoordAxisSign"),
        find_axis(b"UpAxis", b"UpAxisSign"),
        find_axis(b"FrontAxis", b"FrontAxisSign"),
    ];
    scene.source_axes = source_axes;
    let axes = if crate::scene_node::axes_valid(source_axes) {
        [0, 2, 4]
    } else {
        source_axes
    };
    // Target axes/units after import profile conversion (right-handed Y-up,
    // metres) when the source coordinate system is known. ufbx itself leaves the
    // file's axes in `settings.axes` after converting (`ufbxi_transform_to_axes`
    // never writes the target back, ufbx.c line 24954); `SceneSettings::axes` is
    // documented as the axes of the loaded scene, so the two differ on any file
    // that is converted, and `compare_large.py` names that difference.
    scene.settings.try_set(
        "axes",
        V::Obj(
            Obj::new()
                .try_with("right", V::I(axes[0]), &a)?
                .try_with("up", V::I(axes[1]), &a)?
                .try_with("front", V::I(axes[2]), &a)?,
        ),
        &a,
    )?;
    // ufbx keeps the source unit in `settings.unit_meters`; the profile's target
    // unit is applied to the geometry (`ufbxi_scale_units`), not recorded here.
    scene
        .settings
        .try_set("unit_meters", V::F(round_if_near(unit * 0.01)), &a)?;
    let mut creator: &[u8] = b"";
    if let Some(h) = find_top(b"FBXHeaderExtension") {
        if let Some(c) = (h + 1..doc.nodes.len())
            .take_while(|&i| doc.nodes[i].parent.is_some())
            .find(|&i| doc.nodes[i].parent == Some(h) && doc.nodes[i].name == b"Creator")
        {
            creator = string_of(props_of(doc, c).first());
        }
    }
    // `ufbxi_read_root`: the Blender ASCII exporter stores its version in a
    // top-level `Creator`; then `ufbxi_match_exporter`. Legacy (< 6000) roots
    // never match, so their metadata exporter stays unknown.
    let detected = if scene.ascii && ascii_blender_comment(input) {
        EXPORTER_BLENDER_ASCII
    } else {
        EXPORTER_UNKNOWN
    };
    let (exporter, exporter_version) = if doc.version >= 6000 {
        if detected == EXPORTER_BLENDER_ASCII {
            if let Some(c) = find_top(b"Creator") {
                if let Some(Property::String(_) | Property::AsciiBare(_)) = props_of(doc, c).first()
                {
                    creator = string_of(props_of(doc, c).first());
                }
            }
        }
        match_exporter(creator, detected)
    } else {
        (EXPORTER_UNKNOWN, 0)
    };
    scene.exporter = if doc.version >= 6000 {
        exporter
    } else {
        detected
    };
    // Maya uses 100/3, Blender binary exactly 33, ASCII (and < 6000) 1.0.
    let bone_prop_size_unit = if doc.version < 6000 {
        1.0
    } else {
        match scene.exporter {
            EXPORTER_BLENDER_BINARY => 33.0,
            EXPORTER_BLENDER_ASCII => 1.0,
            _ => 100.0 / 3.0,
        }
    };
    let mut scene_props = Vec::new();
    if let Some(h) = find_top(b"FBXHeaderExtension") {
        if let Some(si) = (h + 1..doc.nodes.len())
            .find(|&i| doc.nodes[i].parent == Some(h) && doc.nodes[i].name == b"SceneInfo")
        {
            scene_props = scene_property::authored_indexed(
                doc,
                &scene.props,
                si,
                limits.max_properties,
                limits.max_allocation,
            )
            .map_err(crate::api::property_error)?;
        }
    }
    if doc.version < 7000 {
        for (i, node) in doc.nodes.iter().enumerate() {
            if node.name == b"SceneInfo"
                && node.parent.is_some_and(|p| doc.nodes[p].name == b"Objects")
            {
                scene_props = scene_property::authored_indexed(
                    doc,
                    &scene.props,
                    i,
                    limits.max_properties,
                    limits.max_allocation,
                )
                .map_err(crate::api::property_error)?;
            }
        }
    }
    // `ufbxi_finalize_scene`: `ufbx_find_string`/`ufbx_find_blob` on
    // `DocumentUrl` (used to derive relative texture and video paths).
    if let Some(p) = scene_props.iter().find(|p| p.name == b"DocumentUrl") {
        scene.original_file_path = (a.bytes(p.value_str)?, a.bytes(p.value_blob)?);
    }
    // `ufbxi_update_scene_metadata`.
    let app = |prefix: &str| -> Result<V, crate::Error> {
        let get = |field: &str| -> Result<V, crate::Error> {
            let name = a.format(format_args!("{prefix}|Application{field}"))?;
            let p = scene_props.iter().find(|p| p.name == name.as_bytes());
            Ok(V::Bytes(a.bytes(p.map_or(&b""[..], |p| p.value_str))?))
        };
        Ok(V::Obj(
            Obj::new()
                .try_with("vendor", get("Vendor")?, &a)?
                .try_with("name", get("Name")?, &a)?
                .try_with("version", get("Version")?, &a)?,
        ))
    };
    scene.metadata = Obj::new()
        .try_with(
            "scene_props",
            if scene.lean {
                V::Null
            } else {
                V::Obj(Obj::new().try_with(
                    "props",
                    V::Obj(Obj::new().try_with(
                        "data",
                        V::List(scene_props.iter().map(prop_obj).collect()),
                        &a,
                    )?),
                    &a,
                )?)
            },
            &a,
        )?
        .try_with("ascii", V::Bool(scene.ascii), &a)?
        .try_with("version", V::U(u64::from(doc.version)), &a)?
        .try_with("file_format", V::I(1), &a)?
        .try_with("creator", V::Bytes(a.bytes(creator)?), &a)?
        .try_with(
            "big_endian",
            V::Bool(!scene.ascii && input.get(22) == Some(&1)),
            &a,
        )?
        .try_with("exporter", V::I(exporter), &a)?
        .try_with("exporter_version", V::U(u64::from(exporter_version)), &a)?
        .try_with("original_application", app("Original")?, &a)?
        .try_with("latest_application", app("LastSaved")?, &a)?
        .try_with("ktime_second", V::I(46_186_158_000), &a)?
        .try_with("space_conversion", V::I(2), &a)?
        .try_with("geometry_transform_handling", V::I(2), &a)?
        .try_with("inherit_mode_handling", V::I(2), &a)?
        .try_with("handedness_conversion_axis", V::I(3), &a)?
        .try_with("has_warning", V::Bools(a.filled(15, false)?), &a)?
        .try_with("bone_prop_size_unit", V::F(bone_prop_size_unit), &a)?
        .try_with(
            "bone_prop_limb_length_relative",
            V::Bool(scene.exporter != EXPORTER_BLENDER_ASCII),
            &a,
        )?
        // Set from the geometry scale in `project_transforms`.
        .try_with("ortho_size_unit", V::F(30.0), &a)?
        .try_with(
            "root_rotation",
            V::Vec(a.collect([0.0, 0.0, 0.0, 1.0])?),
            &a,
        )?
        .try_with("root_scale", V::F(1.0), &a)?
        .try_with("geometry_scale", V::F(1.0), &a)?;
    Ok(())
}

#[cfg(feature = "parity")]
const DOM_POLICY: &[u8] = br#"{"scalar_width":"NUMBER folds original scalar width","sanitization":"exposed oracle bits exact; discarded source bits bound by input SHA-256","string_arrays":"pointer-backed entries decoded as byte strings"}"#;

/// Write the complete canonical stream for `input` to `out`. `dumper_sha256`
/// is the producer source binding recorded in the receipt (computed by the
/// parity crate, which owns the source list).
#[cfg(feature = "parity")]
pub fn dump<W: Write>(
    input: &[u8],
    out: W,
    limits: &DumpLimits,
    dumper_sha256: &str,
) -> Result<DumpSummary, String> {
    let scene = project(input, limits)?;
    let pins: serde_json::Value =
        serde_json::from_str(include_str!("../reference/pins.json")).map_err(|e| e.to_string())?;
    let pin = &pins["engine-converted"];
    let receipt = json!({
        "kind": "receipt",
        "schema": "fbx-scene-canon/1",
        "profile": "engine-converted",
        "producer": "rust-scene-v1",
        "source_sha256": pin["ufbx.c"],
        "header_sha256": pin["ufbx.h"],
        "coverage_sha256": format!("{:x}", Sha256::digest(include_bytes!("../reference/coverage-engine-converted.json"))),
        "dumper_sha256": dumper_sha256,
        "input_sha256": format!("{:x}", Sha256::digest(input)),
        "input_length": input.len().to_string(),
        "exit_status": "0",
        "real": "f64",
        "external_open": "denied",
    });
    let w = CanonicalWriter::new(out, &receipt, limits.max_line, limits.max_output)
        .map_err(|e| e.to_string())?;
    let keys: Vec<String> = scene
        .elements
        .iter()
        .map(|e| e.key().into_owned())
        .collect();
    let mut em = Emitter::new(w, &keys);
    write_all(&mut em, &scene, limits).map_err(|e| e.to_string())?;
    em.w.finish().map_err(|e| e.to_string())?;
    let mut summary = DumpSummary {
        elements: scene.elements.len(),
        unsupported: scene.unsupported.clone(),
        warnings: scene.warnings.clone(),
        ..Default::default()
    };
    for e in &scene.elements {
        if e.ty.needs_later_phase() {
            match summary.later_phase.iter_mut().find(|(t, _)| *t == e.ty) {
                Some(slot) => slot.1 += 1,
                None => summary.later_phase.push((e.ty, 1)),
            }
        }
    }
    Ok(summary)
}

#[cfg(feature = "parity")]
fn write_all<W: Write>(
    em: &mut Emitter<'_, W>,
    scene: &CanonScene<'_>,
    limits: &DumpLimits,
) -> io::Result<()> {
    em.w.import_profile_options()?;
    em.begin("globals")?;
    em.leaf_raw("oracle_dom_policy", |b| b.extend_from_slice(DOM_POLICY))?;
    let m = em.push("settings");
    em.emit_struct("ufbx_scene_settings", Some(&scene.settings))?;
    em.restore(m);
    let m = em.push("metadata");
    em.emit_struct("ufbx_metadata", Some(&scene.metadata))?;
    em.restore(m);
    let m = em.push("animation");
    em.emit_struct("ufbx_anim", Some(&scene.anim))?;
    em.restore(m);
    em.end()?;
    crate::canon_dom::write_dom(em, &scene.doc, scene.ascii)?;
    // Internal graph indices retain root=0. The legacy oracle's identity
    // order places source-backed elements before the root.
    let a = crate::api_alloc::Budget::new(limits.max_allocation);
    let mut emitted = a
        .collect(0..scene.elements.len())
        .map_err(|e| io::Error::other(e.to_string()))?;
    if scene.doc.version < 7000 {
        emitted.sort_unstable_by(|&a, &b| {
            crate::legacy::order(&scene.elements[a].key(), &scene.elements[b].key())
        });
    }
    em.begin("elements")?;
    em.count("length", scene.elements.len())?;
    for (i, &element) in emitted.iter().enumerate() {
        let e = &scene.elements[element];
        let m = em.push_index(i);
        em.leaf_here(crate::canon::K::Ref, Some(&V::Ref(Some(element))))?;
        // The root has no source: canon.c writes SIZE_MAX of the 64-bit oracle,
        // independent of this target's pointer width.
        let ordinal = if e.ordinal == usize::MAX {
            u64::MAX
        } else {
            e.ordinal as u64
        };
        em.leaf_raw("source_ordinal", |b| {
            b.extend_from_slice(format!("{{\"u64\":\"{ordinal}\"}}").as_bytes())
        })?;
        if let Some(id) = e.source_id.filter(|_| scene.doc.version >= 7000) {
            em.leaf_raw("source_id", |b| {
                b.extend_from_slice(format!("{{\"i64\":\"{id}\"}}").as_bytes())
            })?;
        }
        em.restore(m);
    }
    em.count("duplicate_source_ids", duplicate_source_ids(scene))?;
    em.end()?;
    em.begin("connections")?;
    em.emit_struct(
        "ufbx_connection_list",
        Some(&Obj::new().with("data", V::List(scene.connections.clone()))),
    )?;
    em.end()?;
    for domain in [
        "graph",
        "meshes",
        "skins",
        "blend_shapes",
        "materials",
        "cameras_lights",
        "curves",
        "advanced",
    ] {
        em.begin(domain)?;
        let n = scene
            .elements
            .iter()
            .filter(|e| e.ty.domain() == domain)
            .count();
        em.count("length", n)?;
        for e in emitted
            .iter()
            .map(|&i| &scene.elements[i])
            .filter(|e| e.ty.domain() == domain)
        {
            let m = em.push(&e.key());
            em.emit_struct(e.ty.schema(), Some(&e.obj))?;
            em.restore(m);
        }
        if domain == "materials" {
            let m = em.push("texture_files");
            em.emit_struct(
                "ufbx_texture_file_list",
                Some(&Obj::new().with("data", V::List(scene.texture_files.clone()))),
            )?;
            em.restore(m);
        }
        em.end()?;
    }
    let dl = limits.draft.clone();
    // Triangle emission needs borrowed topology only. Rebuilding a whole
    // scene draft would charge the already bounded DOM again against a second,
    // smaller scene budget and needlessly rebuild authored transforms.
    let mut retained = 0usize;
    let mut charge = |count: usize, width: usize| -> io::Result<()> {
        retained = count
            .checked_mul(width)
            .and_then(|n| retained.checked_add(n))
            .filter(|&n| n <= dl.max_allocation)
            .ok_or_else(|| io::Error::other("triangle allocation limit"))?;
        Ok(())
    };
    let mut il = dl.index.clone();
    il.max_allocation = il.max_allocation.min(dl.max_allocation);
    let index = crate::scene::index_with(&scene.doc, &il, Some(&scene.deferred))
        .map_err(|e| io::Error::other(format!("triangle index: {e:?}")))?;
    charge(
        index.objects.capacity(),
        std::mem::size_of::<crate::scene::Object>(),
    )?;
    charge(
        index.connections.capacity(),
        std::mem::size_of::<crate::scene::Connection<'_>>(),
    )?;
    charge(
        index.unsupported.capacity(),
        std::mem::size_of::<crate::scene::Unsupported>(),
    )?;
    let meshes = crate::scene_mesh::extract(&scene.doc, &index, &dl.mesh)
        .map_err(|e| io::Error::other(format!("triangle meshes: {e:?}")))?;
    charge(
        meshes.meshes.capacity(),
        std::mem::size_of::<crate::scene_mesh::Mesh<'_>>(),
    )?;
    charge(
        meshes.layers.capacity(),
        std::mem::size_of::<crate::scene_mesh::Layer<'_>>(),
    )?;
    // Legacy meshes need generated element keys; all versions triangulate
    // the final converted positions/winding as ufbx_triangulate_face does.
    let a = crate::api_alloc::Budget::new(dl.max_allocation);
    let mut triangle_meshes = a
        .collect(
            scene
                .elements
                .iter()
                .filter(|e| e.ty == ElementType::Mesh)
                .filter_map(|e| e.node.map(|node| (node, &e.obj))),
        )
        .map_err(|e| io::Error::other(e.to_string()))?;
    triangle_meshes.sort_unstable_by_key(|(node, _)| *node);
    let mut keys = a
        .collect(
            scene
                .elements
                .iter()
                .filter(|e| e.ty == ElementType::Mesh)
                // Read only for pre-7000 files, whose elements all store
                // their key text.
                .filter_map(|e| e.node.zip(e.key_text.as_deref())),
        )
        .map_err(|e| io::Error::other(e.to_string()))?;
    keys.sort_unstable_by_key(|p| p.0);
    charge(
        triangle_meshes.capacity(),
        std::mem::size_of::<(usize, &Obj)>(),
    )?;
    charge(keys.capacity(), std::mem::size_of::<(usize, &str)>())?;
    let tl = crate::canonical_writer::TriangleDumpLimits {
        max_allocation: dl
            .max_allocation
            .checked_sub(retained)
            .ok_or_else(|| io::Error::other("triangle allocation limit"))?,
        ..Default::default()
    };
    crate::canonical_writer::write_triangles_positions(
        &mut em.w,
        &index,
        &meshes,
        &tl,
        (scene.doc.version < 7000).then_some(keys.as_slice()),
        |node, corner| {
            let i = triangle_meshes
                .binary_search_by_key(&node, |(n, _)| *n)
                .ok()?;
            let obj = triangle_meshes[i].1;
            let V::U32s(indices) = obj.get("vertex_indices")? else {
                return None;
            };
            let V::Vec3s(values) = obj.get("vertices")? else {
                return None;
            };
            values
                .get(usize::try_from(*indices.get(corner)?).ok()?)
                .copied()
        },
    )?;
    crate::animation_canon::write(em, scene)?;
    // Every section above is keyed by identity; this one records the sequence
    // of each typed list, as `reference/canon.c` does.
    let order = scene
        .typed_order(limits)
        .map_err(|e| io::Error::other(format!("order: {e:?}")))?;
    em.begin("order")?;
    for (ty, list) in &order {
        let m = em.push_index(*ty as usize);
        em.count("length", list.len())?;
        for (j, &i) in list.iter().enumerate() {
            let m = em.push_index(j);
            em.leaf_here(crate::canon::K::Ref, Some(&V::Ref(Some(i))))?;
            em.restore(m);
        }
        em.restore(m);
    }
    em.end()
}

/// canon.c `duplicate_source_ids`: duplicated signed IDs under Objects.
#[cfg(feature = "parity")]
fn duplicate_source_ids(scene: &CanonScene<'_>) -> usize {
    let doc = &scene.doc;
    let Some(objects) = doc
        .nodes
        .iter()
        .position(|n| n.parent.is_none() && n.name == b"Objects")
    else {
        return 0;
    };
    let mut ids: Vec<i64> = doc
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.parent == Some(objects))
        .filter_map(|(i, _)| match props_of(doc, i).first() {
            Some(Property::I64(v)) => Some(*v),
            Some(Property::I32(v)) => Some(i64::from(*v)),
            _ => None,
        })
        .collect();
    ids.sort_unstable();
    ids.windows(2).filter(|w| w[0] == w[1]).count()
}

/// Animation stacks used by the canonical evaluator (unstable parity bridge).
#[cfg(feature = "parity")]
pub fn animation_stacks<'a>(scene: &'a CanonScene<'_>) -> &'a [crate::AnimationStack] {
    &scene.animation.stacks
}
/// Animation layers used by the canonical evaluator (unstable parity bridge).
#[cfg(feature = "parity")]
pub fn animation_layers<'a>(scene: &'a CanonScene<'_>) -> &'a [crate::AnimationLayer] {
    &scene.animation.layers
}
/// Animation values used by the canonical evaluator (unstable parity bridge).
#[cfg(feature = "parity")]
pub fn animation_values<'a>(scene: &'a CanonScene<'_>) -> &'a [crate::AnimationValue] {
    &scene.animation.values
}
/// Animation curves used by the canonical evaluator (unstable parity bridge).
#[cfg(feature = "parity")]
pub fn animation_curves<'a>(scene: &'a CanonScene<'_>) -> &'a [crate::AnimationCurve] {
    &scene.animation.curves
}
/// Evaluate the full projection for comparison with the lean public API.
#[cfg(feature = "parity")]
pub fn evaluate_pose(
    scene: &CanonScene<'_>,
    stack: Option<usize>,
    time: f64,
) -> Result<crate::EvaluatedScene, crate::Error> {
    scene.animation.evaluate(stack, time)
}
/// Evaluate one canonical binding for comparison with the public API.
#[cfg(feature = "parity")]
pub fn evaluate_binding(
    scene: &CanonScene<'_>,
    stack: Option<usize>,
    binding: &crate::AnimationBinding,
    time: f64,
) -> Result<crate::EvaluatedProperty, crate::Error> {
    scene.animation.property(
        scene.animation.stack_layers(stack)?,
        binding.element,
        &binding.property,
        time,
    )
}
