//! Inspect FBX constraints and animation bindings in source coordinates.
//!
//! Use [`read`] with a [`Document`] from [`crate::syntax::parse`]. This
//! preserves the authored dependencies for converters. The normal scene
//! evaluator and baker do not apply constraints. The returned object names
//! and property names borrow the document and need not be UTF-8.
use crate::scene::{self, ConnectionKind};
use crate::scene_property::{self as prop, AuthoredProperty, PropertyIndex};
use crate::syntax::{Document, Property};
use crate::{allocation, Limits};

mod solve;
pub use solve::{SolveError, Solver};

/// Supported constraint metadata. Unrecognized subtypes keep their source label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Kind {
    /// Position from one or more positions.
    Position,
    /// Orientation from one or more rotations.
    Rotation,
    /// Scaling from one or more scales.
    Scale,
    /// Parent-child links with per-target offsets.
    Parent,
    /// Aim at targets, optionally using an up object.
    Aim,
    /// Single-chain inverse kinematics.
    SingleChainIk,
    /// Other constraint, including character definitions.
    Other,
}

/// Reference into the original syntax tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Object<'a> {
    /// DOM node index. This differs from a loaded scene's node index.
    pub node: usize,
    /// Numeric object ID in 7.x, absent for name-based 6.x links.
    pub source_id: Option<i64>,
    /// Name without its FBX class prefix or binary class suffix.
    pub name: &'a [u8],
}

/// Transform offset in the source coordinate system.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Offset {
    /// Translation in file units.
    pub translation: [f64; 3],
    /// Euler angles in degrees.
    pub rotation: [f64; 3],
    /// Scale factors, with a default of one per axis.
    pub scale: [f64; 3],
}

/// One source model in connection order.
#[derive(Debug)]
pub struct Target<'a> {
    /// The connected Model.
    pub model: Object<'a>,
    /// Raw binding name, for example `Source (Parent)` or `Pole Vector Object`.
    pub binding: &'a [u8],
    /// Multiplier. 100 percent is 1.0, and a 200 percent source stays 2.0.
    /// FBX pole weights are stored as multipliers already.
    pub weight: f64,
    /// Target-specific offsets.
    pub offset: Offset,
}

/// Animation curve node connected to a property of the constraint.
#[derive(Debug)]
pub struct Binding<'a> {
    /// AnimationCurveNode reference.
    pub curve_node: Object<'a>,
    /// Raw property, for example `Weight`.
    pub property: &'a [u8],
}

/// Authored constraint before animation or evaluation.
#[derive(Debug)]
#[non_exhaustive]
pub struct Constraint<'a> {
    /// Constraint object.
    pub object: Object<'a>,
    /// Interpreted type.
    pub kind: Kind,
    /// Raw object header subtype, or empty when omitted. A nonempty child
    /// `Type` takes precedence for classification without changing this field.
    pub subtype: &'a [u8],
    /// Driven model, or first joint for single-chain IK.
    pub driven: Option<Object<'a>>,
    /// Raw binding on the driven node, such as `First Joint` for IK.
    pub driven_binding: Option<&'a [u8]>,
    /// Source models in file connection order, including IK pole targets.
    pub targets: Vec<Target<'a>>,
    /// Whether this constraint is active.
    pub active: bool,
    /// Overall multiplier, independent of individual target weights.
    pub weight: f64,
    /// Common transform offset.
    pub offset: Offset,
    /// Affected translation axes in XYZ order.
    pub translation_axes: [bool; 3],
    /// Affected rotation axes in XYZ order.
    pub rotation_axes: [bool; 3],
    /// Affected scale axes in XYZ order.
    pub scale_axes: [bool; 3],
    /// World up object for an aim constraint.
    pub world_up: Option<Object<'a>>,
    /// Source WorldUpType enumeration, when specified.
    pub world_up_type: Option<i64>,
    /// Aim direction in model space.
    pub aim_vector: [f64; 3],
    /// Local up direction.
    pub up_vector: [f64; 3],
    /// World up direction.
    pub world_up_vector: [f64; 3],
    /// IK effector model.
    pub effector: Option<Object<'a>>,
    /// Last joint of an IK chain.
    pub end_joint: Option<Object<'a>>,
    /// Source PoleVectorType enumeration, when specified.
    pub pole_vector_type: Option<i64>,
    /// Authored IK pole direction.
    pub pole_vector: [f64; 3],
    /// Curve node links in file order. No keys are evaluated during extraction.
    pub animation: Vec<Binding<'a>>,
}

/// Failure to obtain a consistent constraint list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The syntax tree or object connections are invalid.
    InvalidDocument,
    /// A required property is malformed or has a non-finite value.
    InvalidProperty {
        /// DOM index of the property or owner.
        node: usize,
    },
    /// A singleton model role has multiple distinct bindings.
    AmbiguousLink {
        /// Constraint DOM index.
        node: usize,
    },
    /// Extraction exceeded the configured limit.
    LimitExceeded(&'static str),
    /// Storage reservation failed.
    AllocationFailed,
}

impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidDocument => out.write_str("invalid FBX document or connection"),
            Self::InvalidProperty { node } => {
                write!(out, "invalid constraint property at DOM node {node}")
            }
            Self::AmbiguousLink { node } => {
                write!(out, "conflicting constraint links at DOM node {node}")
            }
            Self::LimitExceeded(name) => write!(out, "FBX constraint limit exceeded for {name}"),
            Self::AllocationFailed => out.write_str("constraint allocation failed"),
        }
    }
}
impl std::error::Error for Error {}

fn string<'a>(p: &'a Property<'_>) -> Option<&'a [u8]> {
    match p {
        Property::String(s) => Some(s),
        Property::AsciiBare(s) => Some(s),
        _ => None,
    }
}

fn identify<'a>(doc: &'a Document<'_>, obj: &scene::Object) -> Result<Object<'a>, Error> {
    let modern = doc.version >= 7000;
    let node = obj.node;
    let raw = doc.properties[doc.nodes[node].properties.clone()]
        .get(usize::from(modern))
        .and_then(string)
        .ok_or(Error::InvalidDocument)?;
    let name = if let Some(i) = raw.windows(2).position(|s| s == b"\0\x01") {
        &raw[..i]
    } else if let Some(i) = raw.windows(2).position(|s| s == b"::") {
        &raw[i + 2..]
    } else {
        raw
    };
    Ok(Object {
        node,
        source_id: modern.then_some(obj.id),
        name,
    })
}

fn property_error(error: prop::Error, node: usize) -> Error {
    match error {
        prop::Error::AllocationFailed => Error::AllocationFailed,
        prop::Error::LimitExceeded => Error::LimitExceeded("properties or allocation"),
        _ => Error::InvalidProperty { node },
    }
}

fn reserve<T>(v: &mut Vec<T>, n: usize, limits: &Limits) -> Result<(), Error> {
    // A growing target list has live capacity before this reservation.
    // The outer load scope charges all other buffers during the resize.
    let mut used = v
        .capacity()
        .checked_mul(size_of::<T>())
        .ok_or(Error::LimitExceeded("max_allocation"))?;
    allocation::reserve(v, n, &mut used, limits.max_allocation).map_err(|e| match e {
        allocation::Error::Limit => Error::LimitExceeded("max_allocation"),
        allocation::Error::Failed => Error::AllocationFailed,
    })
}

struct Values<'a, 'doc> {
    local: &'a [AuthoredProperty<'doc>],
    defaults: &'a [AuthoredProperty<'doc>],
}
impl Values<'_, '_> {
    // Match target names plus their suffix without allocating a name per link.
    fn get(&self, prefix: &[u8], suffix: &[u8]) -> Option<&AuthoredProperty<'_>> {
        for properties in [self.local, self.defaults] {
            if let Ok(i) =
                properties.binary_search_by(|p| p.name.iter().cmp(prefix.iter().chain(suffix)))
            {
                return Some(&properties[i]);
            }
        }
        None
    }
    fn scalar(&self, prefix: &[u8], key: &[u8], default: f64) -> Result<f64, Error> {
        let Some(p) = self.get(prefix, key) else {
            return Ok(default);
        };
        if p.flags & 0x00f0_0000 == 0 || !p.value_real[0].is_finite() {
            return Err(Error::InvalidProperty {
                node: p.source_node,
            });
        }
        Ok(p.value_real[0])
    }
    fn code(&self, key: &[u8]) -> Result<Option<i64>, Error> {
        let Some(p) = self.get(b"", key) else {
            return Ok(None);
        };
        if p.flags & 0x0100_0000 == 0
            || !p.value_real[0].is_finite()
            || p.value_real[0].fract() != 0.
        {
            return Err(Error::InvalidProperty {
                node: p.source_node,
            });
        }
        Ok(Some(p.value_int))
    }
    fn vector(&self, prefix: &[u8], key: &[u8], default: [f64; 3]) -> Result<[f64; 3], Error> {
        let Some(p) = self.get(prefix, key) else {
            return Ok(default);
        };
        let [x, y, z, _] = p.value_real;
        if p.flags & 0x00c0_0000 == 0 || ![x, y, z].iter().all(|n| n.is_finite()) {
            return Err(Error::InvalidProperty {
                node: p.source_node,
            });
        }
        Ok([x, y, z])
    }
    fn axes(&self, key: &[u8], default: bool) -> Result<[bool; 3], Error> {
        let mut out = [default; 3];
        for (v, suffix) in out.iter_mut().zip([b"X", b"Y", b"Z"]) {
            let mut k = key;
            if key == b"AffectScaling" {
                // Both spellings occur. Local values override templates,
                // even if the exporter changes the spelling.
                let local = Values {
                    local: self.local,
                    defaults: &[],
                };
                if local.get(key, suffix).is_none()
                    && (local.get(b"AffectScale", suffix).is_some()
                        || self.get(key, suffix).is_none())
                {
                    k = b"AffectScale";
                }
            }
            *v = self.scalar(k, suffix, f64::from(u8::from(default)))? != 0.;
        }
        Ok(out)
    }
}

impl<'a> Constraint<'a> {
    fn from_object(
        object: Object<'a>,
        subtype: &'a [u8],
        kind: Kind,
        v: &Values<'_, '_>,
    ) -> Result<Self, Error> {
        let mut c = Self {
            object,
            kind,
            subtype,
            driven: None,
            driven_binding: None,
            targets: Vec::new(),
            active: v.scalar(b"", b"Active", 1.)? != 0.,
            weight: v.scalar(b"", b"Weight", 100.)? / 100.,
            offset: Offset {
                translation: v.vector(b"", b"Translation", [0.; 3])?,
                rotation: v.vector(
                    b"",
                    if kind == Kind::Aim {
                        b"RotationOffset"
                    } else {
                        b"Rotation"
                    },
                    [0.; 3],
                )?,
                scale: v.vector(b"", b"Scaling", [1.; 3])?,
            },
            translation_axes: [false; 3],
            rotation_axes: [false; 3],
            scale_axes: [false; 3],
            world_up: None,
            world_up_type: v.code(b"WorldUpType")?,
            aim_vector: v.vector(b"", b"AimVector", [1., 0., 0.])?,
            up_vector: v.vector(b"", b"UpVector", [0., 1., 0.])?,
            world_up_vector: v.vector(b"", b"WorldUpVector", [0., 1., 0.])?,
            effector: None,
            end_joint: None,
            pole_vector_type: v.code(b"PoleVectorType")?,
            pole_vector: v.vector(b"", b"PoleVector", [0.; 3])?,
            animation: Vec::new(),
        };
        match kind {
            Kind::Position => c.translation_axes = v.axes(b"Affect", true)?,
            Kind::Rotation | Kind::Aim | Kind::SingleChainIk => {
                c.rotation_axes = v.axes(b"Affect", true)?
            }
            Kind::Scale => c.scale_axes = v.axes(b"Affect", true)?,
            Kind::Parent => {
                c.translation_axes = v.axes(b"AffectTranslation", true)?;
                c.rotation_axes = v.axes(b"AffectRotation", true)?;
                c.scale_axes = v.axes(b"AffectScaling", false)?;
            }
            Kind::Other => {}
        }
        Ok(c)
    }

    fn link(
        &mut self,
        model: Object<'a>,
        binding: &'a [u8],
        v: &Values<'_, '_>,
        limits: &Limits,
    ) -> Result<(), Error> {
        let slot = match binding {
            b"Constrained Object" | b"Constrained object (Child)" | b"First Joint" => {
                if self.driven_binding.is_some_and(|name| name != binding) {
                    return Err(Error::AmbiguousLink {
                        node: self.object.node,
                    });
                }
                self.driven_binding = Some(binding);
                &mut self.driven
            }
            b"End Joint" => &mut self.end_joint,
            b"World Up Object" => &mut self.world_up,
            b"Effector" => &mut self.effector,
            b"Source" | b"Source (Parent)" | b"Aim At Object" | b"Pole Vector Object" => {
                let scale = if binding == b"Pole Vector Object" {
                    1.
                } else {
                    100.
                };
                let n = model.name;
                let weight = v.scalar(n, b".Weight", scale)? / scale;
                let offset = Offset {
                    translation: v.vector(n, b".Offset T", [0.; 3])?,
                    rotation: v.vector(n, b".Offset R", [0.; 3])?,
                    scale: v.vector(n, b".Offset S", [1.; 3])?,
                };
                if self.targets.len() == self.targets.capacity() {
                    let extra = self.targets.len().max(1);
                    reserve(&mut self.targets, extra, limits)?;
                }
                self.targets.push(Target {
                    model,
                    binding,
                    weight,
                    offset,
                });
                return Ok(());
            }
            _ => return Ok(()),
        };
        if slot.is_some_and(|previous| previous.node != model.node) {
            return Err(Error::AmbiguousLink {
                node: self.object.node,
            });
        }
        *slot = Some(model);
        Ok(())
    }
}

fn classify(subtype: &[u8]) -> Kind {
    match scene::fbx_subtype(subtype) {
        b"Position From Positions" | b"ConstraintPosition" => Kind::Position,
        b"Rotation From Rotations" | b"ConstraintRotation" => Kind::Rotation,
        b"Scale From Scales" | b"ConstraintScale" => Kind::Scale,
        b"Parent-Child" | b"ConstraintParent" => Kind::Parent,
        b"Aim" | b"ConstraintAim" => Kind::Aim,
        b"Single Chain IK" | b"ConstraintSingleChainIK" => Kind::SingleChainIk,
        _ => Kind::Other,
    }
}

/// Read constraints in file order. Works on the raw FBX document, independent
/// of scene conversion and cache storage. FBX 6.x property-to-object links
/// and 7.x object-to-property links are normalized to the same model roles.
///
/// [`Limits`] bounds objects, connections, property values and temporary
/// and returned vectors. Parsing the syntax tree has a separate budget.
/// Missing links remain `None`. No targets or transforms are synthesized.
pub fn read<'a>(doc: &'a Document<'a>, limits: &Limits) -> Result<Vec<Constraint<'a>>, Error> {
    if doc.properties.len() > limits.max_properties {
        return Err(Error::LimitExceeded("max_properties"));
    }
    if doc.nodes.len() > limits.max_nodes {
        return Err(Error::LimitExceeded("max_nodes"));
    }
    let _scope = allocation::LoadScope::new(limits.max_allocation);
    let index = scene::constraint_index(
        doc,
        &scene::Limits {
            max_objects: limits.max_objects,
            max_connections: limits.max_connections,
            max_allocation: limits.max_allocation,
        },
    )
    .map_err(|e| match e {
        scene::Error::AllocationFailed => Error::AllocationFailed,
        scene::Error::LimitExceeded(k) => Error::LimitExceeded(k),
        _ => Error::InvalidDocument,
    })?;
    let objects = index
        .objects
        .iter()
        .enumerate()
        .filter(|(_, o)| doc.nodes[o.node].name == b"Constraint");
    let count = objects.clone().count();
    let mut result = Vec::new();
    if count == 0 {
        return Ok(result);
    }
    reserve(&mut result, count, limits)?;
    let properties =
        PropertyIndex::build(doc, limits.max_allocation).map_err(|e| property_error(e, 0))?;
    let authored = |node: usize| {
        prop::authored_indexed(
            doc,
            &properties,
            node,
            limits.max_properties,
            limits.max_allocation,
        )
        .map_err(|e| property_error(e, node))
    };
    // Decode each distinct constraint template once. Avoid applying e.g.
    // the position template to a rotation constraint in the same file.
    let mut defaults: [Option<Vec<AuthoredProperty<'_>>>; 6] = Default::default();
    for (node, t) in doc
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.name == b"PropertyTemplate")
    {
        let Some(owner) = t.parent.map(|i| &doc.nodes[i]) else {
            continue;
        };
        if owner.name != b"ObjectType"
            || owner
                .parent
                .is_none_or(|i| doc.nodes[i].name != b"Definitions")
            || doc.properties[owner.properties.clone()]
                .first()
                .and_then(string)
                != Some(b"Constraint")
        {
            continue;
        }
        let Some(name) = doc.properties[t.properties.clone()]
            .first()
            .and_then(string)
        else {
            continue;
        };
        let kind = classify(name);
        if kind != Kind::Other && defaults[kind as usize].is_none() {
            defaults[kind as usize] = Some(authored(node)?);
        }
    }
    // Sort by destination and source-file ordinal for linear scans over
    // all subsequent per-constraint lookups, retaining authored target order.
    let incoming = index.connections.iter().enumerate().filter_map(|(i, l)| {
        let d = l.destination?;
        (doc.nodes[index.objects[d].node].name == b"Constraint").then_some((d, i))
    });
    let mut refs = Vec::new();
    reserve(&mut refs, incoming.clone().count(), limits)?;
    refs.extend(incoming);
    refs.sort_unstable();
    let mut next = refs.into_iter().peekable();
    for (i, obj) in objects {
        let object = identify(doc, obj)?;
        let subtype = doc.properties[doc.nodes[obj.node].properties.clone()]
            .get(if doc.version >= 7000 { 2 } else { 1 })
            .and_then(string)
            .unwrap_or_default();
        let kind = classify(
            properties
                .children(obj.node)
                .map(|child| &doc.nodes[child])
                .find(|child| child.name == b"Type")
                .and_then(|child| doc.properties[child.properties.clone()].first())
                .and_then(string)
                .filter(|s| !s.is_empty())
                .unwrap_or(subtype),
        );
        let local = authored(obj.node)?;
        let fallback = defaults
            .get(kind as usize)
            .and_then(Option::as_deref)
            .unwrap_or_default();
        let values = Values {
            local: &local,
            defaults: fallback,
        };
        let mut item = Constraint::from_object(object, subtype, kind, &values)?;
        while let Some((_, k)) = next.next_if(|(d, _)| *d == i) {
            let link = &index.connections[k];
            let ConnectionKind::Property(property) = link.kind else {
                continue;
            };
            let src = &index.objects[link.source];
            match doc.nodes[src.node].name {
                b"Model" => item.link(identify(doc, src)?, property, &values, limits)?,
                b"AnimationCurveNode" => {
                    if item.animation.len() == item.animation.capacity() {
                        let extra = item.animation.len().max(1);
                        reserve(&mut item.animation, extra, limits)?;
                    }
                    item.animation.push(Binding {
                        curve_node: identify(doc, src)?,
                        property,
                    });
                }
                _ => {}
            }
        }
        result.push(item);
    }
    Ok(result)
}
