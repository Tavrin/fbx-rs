//! Bounded projection of authored FBX property lists, for future canonical
//! output. Defaults, connection/animation flags and synthetic properties are
//! deliberately not synthesized here.
//!
//! Based on ufbx 0.23.1 `ufbxi_read_property`, `ufbxi_read_properties` and
//! `ufbxi_deduplicate_properties` (MIT):
//! <https://github.com/ufbx/ufbx/blob/v0.23.1/ufbx.c>
use crate::syntax::{Document, Property};
use std::mem::size_of;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    InvalidDom,
    UnsupportedString,
    UnsupportedBlob,
    UnsupportedValue,
    LimitExceeded,
    AllocationFailed,
}

/// Public `ufbx_prop_type` discriminants in the pinned header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Type {
    Unknown,
    Boolean,
    Integer,
    Number,
    Vector,
    Color,
    ColorWithAlpha,
    String,
    DateTime,
    Translation,
    Rotation,
    Scaling,
    Distance,
    Compound,
    Blob,
    Reference,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AuthoredProperty<'a> {
    pub source_node: usize,
    pub name: &'a [u8],
    pub kind: Type,
    pub flags: u32,
    pub value_int: i64,
    pub value_real: [f64; 4],
    pub value_str: &'a [u8],
    pub value_blob: &'a [u8],
}

/// Separate authored and source-template property lists. This does not include
/// synthesized defaults, connection flags, or animation modifications.
#[derive(Debug)]
pub struct PropertyLayers<'a> {
    pub authored: Vec<AuthoredProperty<'a>>,
    pub defaults: Option<Vec<AuthoredProperty<'a>>>,
}

/// Consume temporary decoded lists after their last use. The property values
/// borrow the DOM; only these two vector buffers are owned here.
pub(crate) fn release_layers(layers: PropertyLayers<'_>) -> Result<(), crate::Error> {
    let bytes = layers
        .authored
        .capacity()
        .checked_add(layers.defaults.as_ref().map_or(0, Vec::capacity))
        .and_then(|n| n.checked_mul(size_of::<AuthoredProperty<'_>>()))
        .ok_or(crate::Error::LimitExceeded(crate::Limit::Allocation))?;
    drop(layers);
    crate::allocation::release_live(bytes);
    Ok(())
}

impl<'a> PropertyLayers<'a> {
    pub fn find(&self, name: &[u8]) -> Option<&AuthoredProperty<'a>> {
        fn lookup<'a, 'b>(
            list: &'b [AuthoredProperty<'a>],
            name: &[u8],
        ) -> Option<&'b AuthoredProperty<'a>> {
            list.binary_search_by(|p| p.name.cmp(name))
                .ok()
                .map(|i| &list[i])
        }
        lookup(&self.authored, name)
            .or_else(|| self.defaults.as_deref().and_then(|v| lookup(v, name)))
    }
}

/// Build both retained lists within a shared vector-capacity budget.
#[cfg(feature = "parity")]
pub fn layers<'a>(
    doc: &'a Document<'a>,
    owner: usize,
    max_properties: usize,
    max_allocation: usize,
) -> Result<PropertyLayers<'a>, Error> {
    let index = PropertyIndex::build(doc, max_allocation)?;
    layers_indexed(doc, &index, owner, max_properties, max_allocation)
}

/// [`layers`] with a prebuilt [`PropertyIndex`] of `doc`.
pub fn layers_indexed<'a>(
    doc: &'a Document<'a>,
    index: &PropertyIndex,
    owner: usize,
    max_properties: usize,
    max_allocation: usize,
) -> Result<PropertyLayers<'a>, Error> {
    if doc.version < 7000
        && doc
            .nodes
            .get(owner)
            .is_some_and(|n| matches!(n.name, b"Take" | b"Channel"))
    {
        return crate::legacy::layers(doc, index, owner, max_properties, max_allocation);
    }
    let node = doc.nodes.get(owner).ok_or(Error::InvalidDom)?;
    let p = doc
        .properties
        .get(node.properties.clone())
        .ok_or(Error::InvalidDom)?;
    let subtype = if doc.version < 7000 {
        p.get(1).and_then(string).unwrap_or(b"")
    } else {
        p.get(2).and_then(string).ok_or(Error::InvalidDom)?
    };
    let template = template_owner_indexed(doc, index, node.name, subtype)?;
    let direct = authored_indexed(doc, index, owner, max_properties, max_allocation)?;
    let used = direct
        .capacity()
        .checked_mul(size_of::<AuthoredProperty<'_>>())
        .ok_or(Error::LimitExceeded)?;
    let remaining = max_allocation
        .checked_sub(used)
        .ok_or(Error::LimitExceeded)?;
    let count_left = max_properties
        .checked_sub(direct.capacity())
        .ok_or(Error::LimitExceeded)?;
    let defaults = match template {
        Some(t) => {
            let value = authored_indexed(doc, index, t, count_left, remaining)?;
            if value.is_empty() {
                None
            } else {
                Some(value)
            }
        }
        None => None,
    };
    Ok(PropertyLayers {
        authored: direct,
        defaults,
    })
}

/// Lookup tables of one document, so that reading the properties of an object
/// costs time proportional to that object's own nodes rather than to the whole
/// document. Built once per document by [`PropertyIndex::build`].
#[derive(Debug, Default)]
pub struct PropertyIndex {
    /// `children[child_start[p]..child_start[p + 1]]` are the children of node
    /// `p` in document order.
    child_start: Vec<u32>,
    children: Vec<u32>,
    /// Top-level `Definitions` > `ObjectType` nodes in document order.
    object_types: Vec<u32>,
    _release: crate::allocation::Release,
    /// Decoded property lists by owner node. Template lists are read once per
    /// object that uses them and element lists by several conversion stages;
    /// the cache makes every read after the first a copy.
    cache: std::cell::RefCell<PropertyCache>,
}

/// One decoded property of a cached list. The name and string value are
/// re-borrowed from the document on use.
#[derive(Debug, Clone, Copy)]
struct CachedProperty {
    source_node: usize,
    kind: Type,
    flags: u32,
    value_int: i64,
    value_real: [f64; 4],
    /// Index in `Document::properties` of the string value, if any.
    value_at: Option<usize>,
    /// Reuse the first decode's UTF-8 decision on every later read.
    raw_only: bool,
}

/// Decoded lists (or the decoding error) by owner node, sorted by owner. All
/// capacities are charged to the live allocation envelope.
type CachedList = Result<Vec<CachedProperty>, Error>;

#[derive(Debug, Default)]
struct PropertyCache {
    owners: Vec<(usize, Option<CachedList>)>,
    initialized: bool,
    bytes: usize,
    release: crate::allocation::Release,
}

impl PropertyCache {
    fn find(&self, owner: usize) -> Result<usize, usize> {
        self.owners.binary_search_by_key(&owner, |(o, _)| *o)
    }
    /// Index all lists once, so reads in arbitrary object order never shift
    /// a growing table once per object. Refusing this optional index disables
    /// caching for this document without repeating the document scan.
    fn initialize(&mut self, doc: &Document<'_>, max_allocation: usize) {
        self.initialized = true;
        let owners = || {
            doc.nodes.iter().filter_map(|n| {
                matches!(n.name, b"Properties70" | b"Properties60")
                    .then_some(n.parent)
                    .flatten()
            })
        };
        if crate::allocation::reserve(
            &mut self.owners,
            owners().count(),
            &mut self.bytes,
            max_allocation,
        )
        .is_err()
        {
            return;
        }
        self.owners.extend(owners().map(|owner| (owner, None)));
        self.owners.sort_unstable_by_key(|(owner, _)| *owner);
        self.owners.dedup_by_key(|(owner, _)| *owner);
        self.release.update(self.bytes);
    }
    /// Store the outcome of decoding `owner`. Caching is best effort: a list
    /// that does not fit the allocation envelope is simply not cached.
    fn store(
        &mut self,
        doc: &Document<'_>,
        owner: usize,
        value_offset: usize,
        result: &Result<Vec<AuthoredProperty<'_>>, Error>,
        max_allocation: usize,
    ) {
        if !self.initialized {
            self.initialize(doc, max_allocation);
        }
        let Ok(slot) = self.find(owner) else {
            return;
        };
        if self.owners[slot].1.is_some() {
            return;
        }
        let mut used = self.bytes;
        let entry = match result {
            // Envelope refusals depend on the caller's limits; decode again.
            Err(Error::LimitExceeded | Error::AllocationFailed) => return,
            Err(e) => Err(*e),
            Ok(list) => {
                let mut cached = Vec::new();
                if crate::allocation::reserve(&mut cached, list.len(), &mut used, max_allocation)
                    .is_err()
                {
                    return;
                }
                for p in list {
                    let value_at = (p.flags & 0x2000000 != 0)
                        .then(|| {
                            let range = doc.nodes.get(p.source_node)?.properties.clone();
                            let values = doc.properties.get(range.clone())?;
                            let offset = value_offset
                                + usize::from(values.get(value_offset).and_then(string).is_none());
                            Some(range.start + offset)
                        })
                        .flatten();
                    cached.push(CachedProperty {
                        source_node: p.source_node,
                        kind: p.kind,
                        flags: p.flags,
                        value_int: p.value_int,
                        value_real: p.value_real,
                        value_at,
                        raw_only: p.value_str.is_empty() && !p.value_blob.is_empty(),
                    });
                }
                Ok(cached)
            }
        };
        self.owners[slot].1 = Some(entry);
        self.bytes = used;
        self.release.update(used);
    }
}

impl PropertyIndex {
    /// Frees the tables once no stage reads the document any more. The
    /// allocation ledger keeps their charge until the index is dropped, so
    /// limit decisions do not depend on when this runs.
    pub(crate) fn free_tables(&mut self) {
        self.child_start = Vec::new();
        self.children = Vec::new();
        self.object_types = Vec::new();
    }
    /// Index `doc`; the tables are charged against `max_allocation`.
    pub fn build(doc: &Document<'_>, max_allocation: usize) -> Result<Self, Error> {
        let n = doc.nodes.len();
        u32::try_from(n).map_err(|_| Error::LimitExceeded)?;
        let mut used = 0;
        let allocation_error = |e| match e {
            crate::allocation::Error::Limit => Error::LimitExceeded,
            crate::allocation::Error::Failed => Error::AllocationFailed,
        };
        let mut child_start = Vec::new();
        let slots = n.checked_add(1).ok_or(Error::LimitExceeded)?;
        crate::allocation::reserve(&mut child_start, slots, &mut used, max_allocation)
            .map_err(allocation_error)?;
        child_start.resize(slots, 0u32);
        let mut total = 0usize;
        for node in &doc.nodes {
            if let Some(p) = node.parent.filter(|&p| p < n) {
                child_start[p] += 1;
                total += 1;
            }
        }
        // Prefix sums turn the counts into start offsets (`n` fits u32).
        let mut sum = 0u32;
        for slot in &mut child_start {
            let count = *slot;
            *slot = sum;
            sum += count;
        }
        let mut cursor = Vec::new();
        crate::allocation::reserve(&mut cursor, n, &mut used, max_allocation)
            .map_err(allocation_error)?;
        cursor.extend_from_slice(&child_start[..n]);
        let mut children = Vec::new();
        crate::allocation::reserve(&mut children, total, &mut used, max_allocation)
            .map_err(allocation_error)?;
        children.resize(total, 0u32);
        let mut object_types = Vec::new();
        for (i, node) in doc.nodes.iter().enumerate() {
            let i32_index = u32::try_from(i).map_err(|_| Error::LimitExceeded)?;
            if let Some(p) = node.parent.filter(|&p| p < n) {
                children[cursor[p] as usize] = i32_index;
                cursor[p] += 1;
                if node.name == b"ObjectType" {
                    let parent = &doc.nodes[p];
                    if parent.name == b"Definitions" && parent.parent.is_none() {
                        crate::allocation::reserve(&mut object_types, 1, &mut used, max_allocation)
                            .map_err(allocation_error)?;
                        object_types.push(i32_index);
                    }
                }
            }
        }
        let retained = child_start
            .capacity()
            .checked_add(children.capacity())
            .and_then(|n| n.checked_add(object_types.capacity()))
            .and_then(|n| n.checked_mul(size_of::<u32>()))
            .ok_or(Error::LimitExceeded)?;
        crate::allocation::release_live(
            cursor
                .capacity()
                .checked_mul(size_of::<u32>())
                .ok_or(Error::LimitExceeded)?,
        );
        Ok(Self {
            child_start,
            children,
            object_types,
            _release: crate::allocation::Release::new(retained),
            cache: std::cell::RefCell::default(),
        })
    }
    /// The children of node `p` in document order.
    pub(crate) fn children(&self, p: usize) -> impl Iterator<Item = usize> + '_ {
        let range = match (self.child_start.get(p), p.checked_add(1)) {
            (Some(&a), Some(next)) => self.child_start.get(next).map(|&b| a as usize..b as usize),
            _ => None,
        };
        range
            .and_then(|r| self.children.get(r))
            .unwrap_or_default()
            .iter()
            .map(|&c| c as usize)
    }
}

/// Locate the source template owner selected for an object. This only selects
/// the source list; callers must retain it as a separate defaults chain rather
/// than merging it into the authored list. As in ufbx, the first ObjectType
/// with the given name decides the result even if its subtype does not match.
#[cfg(feature = "parity")]
pub fn template_owner(
    doc: &Document<'_>,
    object_type: &[u8],
    subtype: &[u8],
) -> Result<Option<usize>, Error> {
    let index = PropertyIndex::build(doc, usize::MAX)?;
    template_owner_indexed(doc, &index, object_type, subtype)
}

/// [`template_owner`] with a prebuilt [`PropertyIndex`] of `doc`.
pub fn template_owner_indexed(
    doc: &Document<'_>,
    index: &PropertyIndex,
    object_type: &[u8],
    subtype: &[u8],
) -> Result<Option<usize>, Error> {
    for &i in &index.object_types {
        let i = i as usize;
        let n = doc.nodes.get(i).ok_or(Error::InvalidDom)?;
        let p = doc
            .properties
            .get(n.properties.clone())
            .ok_or(Error::InvalidDom)?;
        let name = simple_string(p.first().and_then(string).ok_or(Error::InvalidDom)?)?;
        if name != object_type {
            continue;
        }
        let template = index.children(i).find(|&t| {
            doc.nodes
                .get(t)
                .is_some_and(|t| t.name == b"PropertyTemplate")
        });
        let Some(ti) = template else {
            return Ok(None);
        };
        let t = doc.nodes.get(ti).ok_or(Error::InvalidDom)?;
        let p = doc
            .properties
            .get(t.properties.clone())
            .ok_or(Error::InvalidDom)?;
        let template_subtype = simple_string(p.first().and_then(string).ok_or(Error::InvalidDom)?)?;
        let template_subtype = crate::scene::fbx_subtype(template_subtype);
        let template_subtype = if template_subtype == b"LODGroup" {
            &b"LodGroup"[..]
        } else {
            template_subtype
        };
        if !matches!(
            object_type,
            b"Material" | b"Model" | b"AnimationStack" | b"AnimationLayer"
        ) && template_subtype != crate::scene::fbx_subtype(subtype)
        {
            return Ok(None);
        }
        let named = |name: &[u8]| {
            index
                .children(ti)
                .find(|&c| doc.nodes.get(c).is_some_and(|n| n.name == name))
        };
        let property_list = named(b"Properties70").or_else(|| named(b"Properties60"));
        if !property_list.is_some_and(|li| index.children(li).next().is_some()) {
            return Ok(None);
        }
        return Ok(Some(ti));
    }
    Ok(None)
}

fn string<'a>(p: &'a Property<'_>) -> Option<&'a [u8]> {
    match p {
        Property::String(v) => Some(v),
        _ => None,
    }
}
fn simple_string(bytes: &[u8]) -> Result<&[u8], Error> {
    // String sanitization and raw-context selection need the ufbx parse
    // context; never claim this restricted view covers those cases.
    if bytes.iter().all(|&b| b > 0 && b < 128) {
        Ok(bytes)
    } else {
        Err(Error::UnsupportedString)
    }
}
// These are byte-exact property values. Names, type labels and string
// suffixes on numeric properties keep their existing identifier checks.
fn string_value<'a>(s: &'a [u8], ty: &[u8], work: &mut Work) -> Result<&'a [u8], Error> {
    if !matches!(ty, b"KString" | b"String") {
        return work.string(s);
    }
    work.add(s.len())?;
    let Ok(text) = std::str::from_utf8(s) else {
        // Older exporters can write paths in a local code page. Keep the
        // exact bytes in value_blob without guessing an encoding. A NUL
        // denotes a structured name, which still needs the checks below.
        return if s.contains(&0) {
            Err(Error::UnsupportedString)
        } else {
            Ok(b"")
        };
    };
    if let Some((name, suffix)) = text.split_once('\0') {
        // A qualified FBX object name is Name + NUL SOH + Class. Keep
        // both parts and the separator, without accepting arbitrary NULs.
        let class = suffix
            .strip_prefix('\x01')
            .ok_or(Error::UnsupportedString)?;
        if ty != b"KString"
            || name.is_empty()
            || class.is_empty()
            || name.contains('\x01')
            || class.contains(['\0', '\x01'])
        {
            return Err(Error::UnsupportedString);
        }
    }
    Ok(s)
}

// Only a single binary R field is representable as a borrowed contiguous
// payload. Reject ambiguous layouts rather than discarding chunks or
// guessing whether a string holds encoded data.
fn binary_data<'a>(
    doc: &'a Document<'_>,
    index: &PropertyIndex,
    property: usize,
    work: &mut Work,
) -> Result<Option<&'a [u8]>, Error> {
    let mut payload = None;
    for (ordinal, child) in index.children(property).enumerate() {
        work.add(1)?;
        if payload.is_some() {
            return Err(Error::UnsupportedBlob);
        }
        let node = doc.nodes.get(child).ok_or(Error::InvalidDom)?;
        if node.name != b"BinaryData" {
            continue;
        }
        if ordinal != 0 || index.children(child).next().is_some() {
            return Err(Error::UnsupportedBlob);
        }
        let values = doc
            .properties
            .get(node.properties.clone())
            .ok_or(Error::InvalidDom)?;
        work.range(values.len())?;
        let [Property::Raw(bytes)] = values else {
            return Err(Error::UnsupportedBlob);
        };
        work.add(bytes.len())?;
        payload = Some(*bytes);
    }
    Ok(payload)
}

fn property_type(s: &[u8]) -> Type {
    match s {
        b"Boolean" | b"bool" | b"Bool" => Type::Boolean,
        b"Integer"
        | b"int"
        | b"enum"
        | b"Enum"
        | b"Visibility"
        | b"Visibility Inheritance"
        | b"KTime" => Type::Integer,
        b"Number" | b"double" | b"Real" | b"Float" | b"Intensity" => Type::Number,
        b"Vector" | b"Vector3D" => Type::Vector,
        b"Color" | b"ColorRGB" => Type::Color,
        b"ColorAndAlpha" => Type::ColorWithAlpha,
        b"String" | b"KString" | b"object" => Type::String,
        b"DateTime" => Type::DateTime,
        b"Lcl Translation" => Type::Translation,
        b"Lcl Rotation" => Type::Rotation,
        b"Lcl Scaling" => Type::Scaling,
        b"Distance" => Type::Distance,
        b"Compound" => Type::Compound,
        b"Blob" => Type::Blob,
        b"Reference" => Type::Reference,
        _ => Type::Unknown,
    }
}
fn number(p: &Property<'_>) -> Option<(i64, f64)> {
    let (integer, real) = match p {
        Property::I16(v) => (i64::from(*v), f64::from(*v)),
        Property::I32(v) => (i64::from(*v), f64::from(*v)),
        Property::I64(v) => (*v, *v as f64),
        Property::Bool(v) | Property::BoolAlt(v) => (
            i64::from(i8::from_ne_bytes([*v])),
            f64::from(i8::from_ne_bytes([*v])),
        ),
        Property::AsciiBare(v) => crate::syntax::bare_number(v),
        Property::AsciiNegativeZero => (0, -0.0),
        Property::F32(bits) => {
            let v = f64::from(f32::from_bits(*bits));
            (float_int(v), v)
        }
        Property::F64(bits) => {
            let v = f64::from_bits(*bits);
            (float_int(v), v)
        }
        _ => return None,
    };
    Some((integer, real))
}
fn float_int(v: f64) -> i64 {
    // ufbx uses the x86 conversion result for NaN and the +2^63 boundary.
    if v.is_nan() || v == 9_223_372_036_854_775_808.0 {
        i64::MIN
    } else {
        crate::numeric::saturating_i64(v)
    }
}

/// Mirror the ordinary numeric decoder for the exact layout accepted by
/// syntax::xyz_bits. Node numbers are local to the restored Objects subtree.
pub(crate) fn xyz_properties(
    bits: [u64; 3],
    max_properties: usize,
    max_allocation: usize,
) -> Result<[AuthoredProperty<'static>; 3], Error> {
    if max_properties < 3 || max_allocation < size_of::<[AuthoredProperty<'_>; 3]>() {
        return Err(Error::LimitExceeded);
    }
    Ok(std::array::from_fn(|i| {
        let value = f64::from_bits(bits[i]);
        AuthoredProperty {
            source_node: 3 + i,
            name: crate::syntax::XYZ_NAMES[i],
            kind: Type::Number,
            flags: 1 | 0x1000000 | 0x100000,
            value_int: float_int(value),
            value_real: [value, 0.0, 0.0, 0.0],
            value_str: b"",
            value_blob: b"",
        }
    }))
}

const MAX_WORK: usize = 1 << 26;
#[derive(Default)]
struct Work {
    actual: usize,
    ranges: usize,
}
impl Work {
    fn add(&mut self, n: usize) -> Result<(), Error> {
        self.actual = self.actual.checked_add(n).ok_or(Error::LimitExceeded)?;
        if self.actual > MAX_WORK {
            return Err(Error::LimitExceeded);
        }
        #[cfg(test)]
        PROPERTY_WORK.with(|v| v.set(v.get() + n));
        Ok(())
    }
    fn range(&mut self, n: usize) -> Result<(), Error> {
        self.ranges = self.ranges.checked_add(n).ok_or(Error::LimitExceeded)?;
        if self.ranges > MAX_WORK {
            return Err(Error::LimitExceeded);
        }
        self.add(1)
    }
    fn string<'a>(&mut self, s: &'a [u8]) -> Result<&'a [u8], Error> {
        self.add(s.len())?;
        simple_string(s)
    }
}
#[cfg(test)]
thread_local! { static PROPERTY_WORK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

// Pre-6 material fields are direct children, not P records. Normalize the
// four legacy colours for the regular FBX and PBR map tables. Keep Alpha and
// Reflectivity as authored numbers without guessing a transmission model.
fn inline_material<'a>(
    doc: &'a Document<'a>,
    index: &PropertyIndex,
    owner: usize,
    max_properties: usize,
    max_allocation: usize,
) -> Result<Vec<AuthoredProperty<'a>>, Error> {
    let mut work = Work::default();
    let mut used = 0;
    let mut out = Vec::new();
    for child in index.children(owner) {
        work.add(1)?;
        let node = doc.nodes.get(child).ok_or(Error::InvalidDom)?;
        let (name, kind): (&[u8], Type) = match node.name {
            b"Ambient" => (b"AmbientColor", Type::Color),
            b"Diffuse" => (b"DiffuseColor", Type::Color),
            b"Emissive" => (b"EmissiveColor", Type::Color),
            b"Specular" => (b"SpecularColor", Type::Color),
            b"Shininess" | b"Alpha" | b"Reflectivity" => (node.name, Type::Number),
            b"ShadingModel" => (node.name, Type::String),
            _ => continue,
        };
        // FBX 5 looks up the first child of each kind. There are at most
        // eight known fields, independent of duplicate or unknown records.
        if out.iter().any(|p: &AuthoredProperty<'_>| p.name == name) {
            continue;
        }
        if out.len() >= max_properties {
            return Err(Error::LimitExceeded);
        }
        let fields = doc
            .properties
            .get(node.properties.clone())
            .ok_or(Error::InvalidDom)?;
        work.range(fields.len())?;
        let mut prop = AuthoredProperty {
            source_node: child,
            name,
            kind,
            flags: 0,
            value_int: 0,
            value_real: [0.; 4],
            value_str: b"",
            value_blob: b"",
        };
        if kind == Type::String {
            let [Property::String(value)] = fields else {
                return Err(Error::UnsupportedValue);
            };
            prop.value_str = work.string(value)?;
            prop.value_blob = value;
            prop.flags = 0x2000000;
        } else {
            let components = if kind == Type::Color { 3 } else { 1 };
            if fields.len() != components {
                return Err(Error::UnsupportedValue);
            }
            for (i, field) in fields.iter().enumerate() {
                let (integer, real) = number(field).ok_or(Error::UnsupportedValue)?;
                if i == 0 {
                    prop.value_int = integer;
                }
                prop.value_real[i] = real;
            }
            prop.flags = 0x1000000 | (0x100000 << (components - 1));
        }
        crate::allocation::reserve(&mut out, 1, &mut used, max_allocation).map_err(
            |e| match e {
                crate::allocation::Error::Limit => Error::LimitExceeded,
                crate::allocation::Error::Failed => Error::AllocationFailed,
            },
        )?;
        out.push(prop);
    }
    out.sort_unstable_by(|a, b| a.name.cmp(b.name));
    Ok(out)
}

/// Read the first Properties70 (or Properties60) child of `owner`. The list
/// sorts by name and retains the last occurrence of each duplicate. This
/// restricted function requires ASCII identifiers. Plain String and KString
/// values keep their bytes in value_blob, with an empty value_str for
/// non-UTF-8 input. Binary blobs require a single length-checked field.
#[cfg(any(test, feature = "parity"))]
pub fn authored<'a>(
    doc: &'a Document<'a>,
    owner: usize,
    max_properties: usize,
    max_allocation: usize,
) -> Result<Vec<AuthoredProperty<'a>>, Error> {
    let index = PropertyIndex::build(doc, max_allocation)?;
    authored_indexed(doc, &index, owner, max_properties, max_allocation)
}

/// [`authored`] with a prebuilt [`PropertyIndex`] of `doc`.
pub fn authored_indexed<'a>(
    doc: &'a Document<'a>,
    index: &PropertyIndex,
    owner: usize,
    max_properties: usize,
    max_allocation: usize,
) -> Result<Vec<AuthoredProperty<'a>>, Error> {
    if owner >= doc.nodes.len() {
        return Err(Error::InvalidDom);
    }
    let find = |name: &[u8]| {
        index
            .children(owner)
            .find(|&c| doc.nodes.get(c).is_some_and(|n| n.name == name))
    };
    let (container, value_offset) = if let Some(i) = find(b"Properties70") {
        (i, 4)
    } else if let Some(i) = find(b"Properties60") {
        (i, 3)
    } else if doc.version < 6000
        && doc.nodes[owner].name == b"Material"
        && doc.nodes[owner]
            .parent
            .and_then(|i| doc.nodes.get(i))
            .is_some_and(|model| model.name == b"Model" && model.parent.is_none())
    {
        return inline_material(doc, index, owner, max_properties, max_allocation);
    } else {
        return Ok(Vec::new());
    };
    let count = index.children(container).count();
    if count == 0 {
        return Ok(Vec::new());
    }
    if count > max_properties
        || count
            .checked_mul(size_of::<AuthoredProperty<'_>>())
            .is_none_or(|v| v > max_allocation)
    {
        return Err(Error::LimitExceeded);
    }
    {
        let cache = index.cache.borrow();
        if let Some(result) = cache
            .find(owner)
            .ok()
            .and_then(|slot| cache.owners[slot].1.as_ref())
        {
            let list = result.as_ref().map_err(|e| *e)?;
            let mut out = Vec::new();
            let mut used = 0;
            crate::allocation::reserve(&mut out, count, &mut used, max_allocation).map_err(
                |e| match e {
                    crate::allocation::Error::Limit => Error::LimitExceeded,
                    crate::allocation::Error::Failed => Error::AllocationFailed,
                },
            )?;
            let mut work = Work::default();
            for c in list {
                let node = doc.nodes.get(c.source_node).ok_or(Error::InvalidDom)?;
                let name = doc
                    .properties
                    .get(node.properties.start)
                    .and_then(string)
                    .ok_or(Error::InvalidDom)?;
                let value = match c.value_at {
                    Some(at) => doc
                        .properties
                        .get(at)
                        .and_then(string)
                        .ok_or(Error::InvalidDom)?,
                    None => b"",
                };
                out.push(AuthoredProperty {
                    source_node: c.source_node,
                    name,
                    kind: c.kind,
                    flags: c.flags,
                    value_int: c.value_int,
                    value_real: c.value_real,
                    value_str: if c.raw_only { b"" } else { value },
                    // A raw blob belongs to a BinaryData child. Its
                    // declaration stores only the byte count.
                    value_blob: if c.flags & 0x4000000 != 0 {
                        binary_data(doc, index, c.source_node, &mut work)?
                            .ok_or(Error::UnsupportedBlob)?
                    } else {
                        value
                    },
                });
            }
            return Ok(out);
        }
    }
    let result = decode_authored(doc, index, container, value_offset, count, max_allocation);
    index
        .cache
        .borrow_mut()
        .store(doc, owner, value_offset, &result, max_allocation);
    result
}

/// Decode, sort and deduplicate the `count` property nodes of `container`.
fn decode_authored<'a>(
    doc: &'a Document<'a>,
    index: &PropertyIndex,
    container: usize,
    value_offset: usize,
    count: usize,
    max_allocation: usize,
) -> Result<Vec<AuthoredProperty<'a>>, Error> {
    let mut work = Work::default();
    let mut used = 0;
    let allocation_error = |e| match e {
        crate::allocation::Error::Limit => Error::LimitExceeded,
        crate::allocation::Error::Failed => Error::AllocationFailed,
    };
    let mut out = Vec::new();
    crate::allocation::reserve(&mut out, count, &mut used, max_allocation)
        .map_err(allocation_error)?;
    for i in index.children(container) {
        let node = doc.nodes.get(i).ok_or(Error::InvalidDom)?;
        let p = doc
            .properties
            .get(node.properties.clone())
            .ok_or(Error::InvalidDom)?;
        work.range(p.len())?;
        // Overlapping ranges are bounded by the aggregate range work above.
        if p.iter().any(|v| {
            matches!(
                v,
                Property::AsciiArray(_) | Property::Array { .. } | Property::Raw(_)
            )
        }) {
            return Err(Error::UnsupportedValue);
        }
        let name = work.string(p.first().and_then(string).ok_or(Error::InvalidDom)?)?;
        let type_name = work.string(p.get(1).and_then(string).ok_or(Error::InvalidDom)?)?;
        let mut kind = property_type(type_name);
        if kind == Type::Unknown && value_offset == 4 {
            if let Some(subtype) = p.get(2).and_then(string) {
                kind = property_type(work.string(subtype)?);
            }
        }
        let mut flags = 0u32;
        if let Some(s) = p.get(value_offset - 1).and_then(string) {
            work.add(s.len())?;
            for (pos, c) in s.iter().copied().enumerate() {
                let next = s.get(pos + 1).copied().unwrap_or(b'0');
                match c {
                    b'A' => flags |= 1,
                    b'U' => flags |= 2,
                    b'H' => flags |= 4,
                    b'L' => flags |= u32::from(next.wrapping_sub(b'0') & 15) << 4,
                    b'M' => flags |= u32::from(next.wrapping_sub(b'0') & 15) << 8,
                    _ => (),
                }
            }
        }
        let mut value_int = 0;
        if let Some((v, _)) = p.get(value_offset).and_then(number) {
            value_int = v;
            flags |= 0x1000000;
        }
        let mut value_real = [0.0; 4];
        for (j, value) in value_real.iter_mut().enumerate() {
            let Some((_, n)) = p.get(value_offset + j).and_then(number) else {
                break;
            };
            *value = n;
            flags |= 0x100000 << j;
        }
        // The real-value flags are a single component-count bit, not a mask.
        if flags & 0xf00000 != 0 {
            let bits = flags & 0xf00000;
            flags = (flags & !0xf00000) | (1 << (31 - bits.leading_zeros()));
        }
        let str_offset = value_offset + usize::from(p.get(value_offset).and_then(string).is_none());
        let mut value_str = &b""[..];
        let mut value_blob = &b""[..];
        if let Some(s) = p.get(str_offset).and_then(string) {
            value_str = if str_offset == value_offset {
                string_value(s, type_name, &mut work)?
            } else {
                work.string(s)?
            };
            value_blob = s;
            flags |= 0x2000000;
        }
        let binary = binary_data(doc, index, i, &mut work)?;
        if let Some(bytes) = binary {
            let [_, _, Property::String(_), Property::String(_), Property::I32(size)] = p else {
                return Err(Error::UnsupportedBlob);
            };
            if value_offset != 4
                || node.name != b"P"
                || type_name != b"Blob"
                || usize::try_from(*size) != Ok(bytes.len())
            {
                return Err(Error::UnsupportedBlob);
            }
            value_blob = bytes;
            flags |= 0x4000000;
        } else if value_offset == 4
            && node.name == b"P"
            && type_name == b"Blob"
            && matches!(p.get(value_offset), Some(Property::I32(n)) if *n != 0)
        {
            // A nonempty declaration cannot stand in for the payload.
            return Err(Error::UnsupportedBlob);
        }
        out.push(AuthoredProperty {
            source_node: i,
            name,
            kind,
            flags,
            value_int,
            value_real,
            value_str,
            value_blob,
        });
    }
    sort_properties(&mut out, &mut work)?;
    let mut retained = 0;
    for read in 0..out.len() {
        let duplicate = if retained == 0 {
            false
        } else {
            work.add(
                out[read]
                    .name
                    .len()
                    .min(out[retained - 1].name.len())
                    .saturating_add(1),
            )?;
            out[read].name == out[retained - 1].name
        };
        if duplicate {
            out[retained - 1] = out[read].clone();
        } else {
            out.swap(retained, read);
            retained += 1;
        }
    }
    out.truncate(retained);
    Ok(out)
}

fn sort_properties(out: &mut [AuthoredProperty<'_>], work: &mut Work) -> Result<(), Error> {
    fn less(
        a: &AuthoredProperty<'_>,
        b: &AuthoredProperty<'_>,
        work: &mut Work,
    ) -> Result<bool, Error> {
        work.add(a.name.len().min(b.name.len()).saturating_add(1))?;
        Ok(a.name
            .cmp(b.name)
            .then(a.source_node.cmp(&b.source_node))
            .is_lt())
    }
    fn sift(
        out: &mut [AuthoredProperty<'_>],
        mut root: usize,
        end: usize,
        work: &mut Work,
    ) -> Result<(), Error> {
        while root < end / 2 {
            let mut child = root * 2 + 1;
            if child + 1 < end && less(&out[child], &out[child + 1], work)? {
                child += 1;
            }
            if !less(&out[root], &out[child], work)? {
                break;
            }
            out.swap(root, child);
            root = child;
        }
        Ok(())
    }
    for root in (0..out.len() / 2).rev() {
        sift(out, root, out.len(), work)?;
    }
    for end in (1..out.len()).rev() {
        out.swap(0, end);
        sift(out, 0, end, work)?;
    }
    Ok(())
}

#[cfg(test)]
mod hardening_tests {
    use super::*;
    use crate::syntax::Node;
    use std::borrow::Cow;
    fn shared(n: usize, name: &[u8]) -> Document<'_> {
        let mut properties = vec![Property::I64(7); n.max(5)];
        properties[0] = Property::String(Cow::Borrowed(name));
        properties[1] = Property::String(Cow::Borrowed(b"Number"));
        properties[2] = Property::String(Cow::Borrowed(b""));
        properties[3] = Property::String(Cow::Borrowed(b"A"));
        let mut nodes = vec![
            Node {
                name: b"Model",
                parent: None,
                properties: 0..0,
            },
            Node {
                name: b"Properties70",
                parent: Some(0),
                properties: 0..0,
            },
        ];
        for _ in 0..n {
            nodes.push(Node {
                name: b"P",
                parent: Some(1),
                properties: 0..properties.len(),
            });
        }
        Document {
            version: 7400,
            nodes,
            properties,
        }
    }
    #[test]
    fn cached_text_keeps_raw_paths_and_utf8_views_distinct() {
        let mut data = b"; FBX 7.4.0 project file\nModel: 1, \"Model::A\", \"Null\" {\n\
            Properties70: {\nP: \"A\", \"String\", \"\", \"\", \"maps/\xc9toile\"\n\
            P: \"B\", \"KString\", \"\", \"\", \""
            .to_vec();
        data.extend("Étage/정원".as_bytes());
        data.extend(b"\"\n}\n}\n");
        let doc = crate::syntax::parse(&data, &crate::syntax::Limits::default()).unwrap();
        let index = PropertyIndex::build(&doc, 4096).unwrap();
        for _ in 0..2 {
            let properties = authored_indexed(&doc, &index, 0, 2, 4096).unwrap();
            assert!(matches!(index.cache.borrow().owners[0].1, Some(Ok(_))));
            assert!(properties[0].value_str.is_empty());
            assert_eq!(properties[0].value_blob, b"maps/\xc9toile");
            assert_eq!(properties[1].value_str, "Étage/정원".as_bytes());
            assert_eq!(properties[1].value_blob, properties[1].value_str);
        }
    }

    #[test]
    fn cached_binary_data_still_borrows_the_raw_child() {
        let payload = [0, 255, 17, 128];
        let mut doc = shared(1, b"Payload");
        doc.properties[1] = Property::String(Cow::Borrowed(b"Blob"));
        doc.properties[4] = Property::I32(4);
        doc.nodes.push(Node {
            name: b"BinaryData",
            parent: Some(2),
            properties: 5..6,
        });
        doc.properties.push(Property::Raw(&payload));
        let index = PropertyIndex::build(&doc, 4096).unwrap();
        let first = authored_indexed(&doc, &index, 0, 1, 4096).unwrap();
        assert!(matches!(index.cache.borrow().owners[0].1, Some(Ok(_))));
        let second = authored_indexed(&doc, &index, 0, 1, 4096).unwrap();
        assert_eq!(first, second);
        assert!(second[0].value_str.is_empty());
        assert!(std::ptr::eq(second[0].value_blob, payload.as_slice()));
    }

    #[test]
    fn cached_decoding_errors_do_not_allocate_an_output_list() {
        let input = b"; FBX 7.4.0 project file\nModel: 1, \"Model::A\", \"Null\" {\n\
            Properties70: {\nP: \"Blob\", \"Blob\", \"\", \"\" { BinaryData: \"data\" }\n}\n}\n";
        let doc = crate::syntax::parse(input, &crate::syntax::Limits::default()).unwrap();
        let index = PropertyIndex::build(&doc, 16 << 20).unwrap();
        assert_eq!(
            authored_indexed(&doc, &index, 0, 16, 16 << 20),
            Err(Error::UnsupportedBlob)
        );
        crate::api_alloc::FAIL_AFTER.with(|f| f.set(Some(0)));
        let result = authored_indexed(&doc, &index, 0, 16, 16 << 20);
        crate::api_alloc::FAIL_AFTER.with(|f| f.set(None));
        assert_eq!(result, Err(Error::UnsupportedBlob));
    }
    #[test]
    fn repeated_reads_copy_the_decoded_list_and_keep_per_call_limits() {
        let input = b"; FBX 7.4.0 project file\nModel: 1, \"Model::A\", \"Null\" {\n\
            Properties70: {\n\
            P: \"Zeta\", \"KString\", \"\", \"\", \"text\"\n\
            P: \"Alpha\", \"double\", \"Number\", \"A\", 2.5\n\
            P: \"Zeta\", \"KString\", \"\", \"\", \"later\"\n}\n}\n";
        let doc = crate::syntax::parse(input, &crate::syntax::Limits::default()).unwrap();
        let index = PropertyIndex::build(&doc, 16 << 20).unwrap();
        PROPERTY_WORK.with(|c| c.set(0));
        let first = authored_indexed(&doc, &index, 0, 16, 16 << 20).unwrap();
        let decoded = PROPERTY_WORK.with(|c| c.get());
        let second = authored_indexed(&doc, &index, 0, 16, 16 << 20).unwrap();
        assert!(decoded > 0);
        assert_eq!(
            PROPERTY_WORK.with(|c| c.get()),
            decoded,
            "second read decoded"
        );
        assert_eq!(first, second);
        assert_eq!(
            second.iter().map(|p| p.name).collect::<Vec<_>>(),
            [&b"Alpha"[..], b"Zeta"]
        );
        assert_eq!(
            (second[0].value_real[0], second[1].value_str),
            (2.5, &b"later"[..])
        );
        assert_eq!(second[1].value_blob, b"later");
        assert_eq!(
            authored_indexed(&doc, &index, 0, 2, 16 << 20),
            Err(Error::LimitExceeded)
        );
    }
    #[test]
    fn shared_property_scaling() {
        let measure = |n| {
            let doc = shared(n, b"shared");
            PROPERTY_WORK.with(|c| c.set(0));
            let p = authored(&doc, 0, n, 16 << 20).unwrap();
            assert_eq!(p.len(), 1);
            assert_eq!(p[0].source_node, n + 1);
            assert_eq!(p[0].value_real, [7.0; 4]);
            PROPERTY_WORK.with(|c| c.get())
        };
        let small = measure(1000);
        let large = measure(8000);
        eprintln!(
            "properties: N=1000 {small}, 8N=8000 {large}, ratio={:.4}",
            large as f64 / small as f64
        );
        assert!(small > 0 && large > small && large < small * 14);
    }
    #[test]
    fn aggregate_ranges_and_shared_strings_are_bounded() {
        assert_eq!(
            authored(&shared(8193, b"shared"), 0, 8193, 16 << 20),
            Err(Error::LimitExceeded)
        );
        let name = vec![b'a'; 1 << 20];
        assert_eq!(
            authored(&shared(100, &name), 0, 100, 16 << 20),
            Err(Error::LimitExceeded)
        );
    }
    #[test]
    fn overlapping_ranges_retain_errors_and_last_duplicate() {
        let mut doc = shared(10, b"shared");
        // The bad value is outside the first range, inside all later ones.
        doc.properties[9] = Property::Raw(b"bad");
        doc.nodes[2].properties.end = 9;
        assert_eq!(authored(&doc, 0, 10, 4096), Err(Error::UnsupportedValue));
        doc.nodes[2].properties = 20..21;
        assert_eq!(authored(&doc, 0, 10, 4096), Err(Error::InvalidDom));
    }
    #[test]
    fn output_is_charged_against_the_allocation_budget() {
        let doc = shared(5, b"shared");
        let output = 5 * size_of::<AuthoredProperty<'_>>();
        assert_eq!(authored(&doc, 0, 5, output - 1), Err(Error::LimitExceeded));
        assert!(authored(&doc, 0, 5, output).is_ok());
    }
}
