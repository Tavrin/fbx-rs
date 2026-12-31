use super::{
    allocation, reserve, Basis, Curve, Error, Form, Limits, Object, PatchType, Surface, MAX_ORDER,
};
use crate::scene::{self, ConnectionKind};
use crate::scene_mesh::{array, NumericArray};
use crate::syntax::{AsciiValue, Document, Property};

fn bytes<'a>(p: &'a Property<'_>) -> Option<&'a [u8]> {
    match p {
        Property::String(s) => Some(s),
        Property::AsciiBare(s) => Some(s),
        _ => None,
    }
}

fn integer(p: &Property<'_>) -> Option<i64> {
    match p {
        Property::I16(v) => Some(i64::from(*v)),
        Property::I32(v) => Some(i64::from(*v)),
        Property::I64(v) => Some(*v),
        Property::AsciiNegativeZero => Some(0),
        Property::Bool(v) | Property::BoolAlt(v) => Some(i64::from(*v)),
        _ => None,
    }
}

fn subtype<'a>(doc: &'a Document<'_>, node: usize) -> Option<&'a [u8]> {
    let n = &doc.nodes[node];
    if n.name != b"Geometry" {
        return None;
    }
    doc.properties[n.properties.clone()]
        .get(if doc.version < 7000 { 1 } else { 2 })
        .and_then(bytes)
        .map(scene::fbx_subtype)
}

fn object<'a>(doc: &'a Document<'_>, obj: &scene::Object) -> Result<Object<'a>, Error> {
    let modern = doc.version >= 7000;
    let name = doc.properties[doc.nodes[obj.node].properties.clone()]
        .get(usize::from(modern))
        .and_then(bytes)
        .ok_or(Error::InvalidDocument)?;
    Ok(Object {
        source_id: modern.then_some(obj.id),
        name,
    })
}

/// Read `Geometry/NurbsSurface` objects in file order. Keeps control nets
/// owned and names borrowed. Works with ASCII and binary arrays, including
/// the scalar lists in FBX 6.x. Patch and trimmed geometry remain listed by
/// [`crate::Scene::unsupported`]. A base surface linked to a trim is marked
/// by [`Surface::is_trimmed`].
///
/// A malformed surface returns an error with the corresponding DOM node.
/// The document's object and connection counts use the same indexing limits
/// as the standard loader. Parsing the document has its own [`crate::syntax::Limits`].
pub fn surfaces<'a>(doc: &'a Document<'a>, limits: &Limits) -> Result<Vec<Surface<'a>>, Error> {
    read_surfaces(doc, limits, false)
}

/// Read `Geometry/Patch` control nets independently of NURBS. Uncapped
/// linear and uniform cubic B-spline patches may be open or closed. Cubic
/// Bézier axes must be open with `3n+1` points. Unsupported variants return
/// [`Error::UnsupportedPatch`] and leave ordinary scene loading unchanged.
pub fn patches<'a>(doc: &'a Document<'a>, limits: &Limits) -> Result<Vec<Surface<'a>>, Error> {
    read_surfaces(doc, limits, true)
}

fn read_surfaces<'a>(
    doc: &'a Document<'a>,
    limits: &Limits,
    patch: bool,
) -> Result<Vec<Surface<'a>>, Error> {
    let _scope = allocation::LoadScope::new(limits.max_allocation);
    let list = geometries(doc, if patch { b"Patch" } else { b"NurbsSurface" }, limits)?;
    let mut result = Vec::new();
    reserve(&mut result, list.len(), limits)?;
    let mut remaining = limits.max_control_points;
    for info in list {
        result.push(read_surface(doc, info, patch, &mut remaining, limits)?);
    }
    Ok(result)
}

struct Geometry<'a> {
    node: usize,
    source: Object<'a>,
    models: Vec<Object<'a>>,
    trimmed: bool,
}

fn geometries<'a>(
    doc: &'a Document<'a>,
    kind: &[u8],
    limits: &Limits,
) -> Result<Vec<Geometry<'a>>, Error> {
    let index = scene::index(
        doc,
        &scene::Limits {
            max_allocation: limits.max_allocation,
            ..scene::Limits::default()
        },
    )
    .map_err(|e| match e {
        scene::Error::AllocationFailed => Error::AllocationFailed,
        scene::Error::LimitExceeded("allocation") => Error::LimitExceeded("max_allocation"),
        scene::Error::LimitExceeded(name) => Error::LimitExceeded(name),
        _ => Error::InvalidDocument,
    })?;
    let objects = index
        .objects
        .iter()
        .filter(|o| subtype(doc, o.node) == Some(kind));
    let mut result = Vec::new();
    reserve(&mut result, objects.clone().count(), limits)?;
    for obj in objects {
        result.push(Geometry {
            node: obj.node,
            source: object(doc, obj)?,
            models: Vec::new(),
            trimmed: false,
        });
    }
    // The object list is in file order. Lookup by DOM index avoids scanning
    // the complete connection list for every surface.
    for link in &index.connections {
        if link.kind != ConnectionKind::Object {
            continue;
        }
        let Some(dest) = link.destination else {
            continue;
        };
        let src = &index.objects[link.source];
        let dst = &index.objects[dest];
        let find = |node| result.binary_search_by_key(&node, |s| s.node);
        if let Ok(i) = find(src.node) {
            let surface = &mut result[i];
            if doc.nodes[dst.node].name == b"Model" {
                let models = &mut surface.models;
                if models.len() == models.capacity() {
                    let additional = models.len().max(1);
                    reserve(models, additional, limits)?;
                }
                models.push(object(doc, dst)?);
            } else if subtype(doc, dst.node) == Some(b"TrimNurbsSurface") {
                surface.trimmed = true;
            }
        } else if subtype(doc, src.node) == Some(b"TrimNurbsSurface") {
            if let Ok(i) = find(dst.node) {
                result[i].trimmed = true;
            }
        }
    }
    Ok(result)
}

fn fields<const N: usize>(
    doc: &Document<'_>,
    node: usize,
    names: [&[u8]; N],
) -> Result<[Option<usize>; N], Error> {
    let mut result = [None; N];
    for (i, child) in doc.nodes.iter().enumerate().skip(node + 1) {
        if child.parent < Some(node) {
            break;
        }
        if child.parent == Some(node) {
            if let Some(slot) = names.iter().position(|&s| s == child.name) {
                if result[slot].replace(i).is_some() {
                    return Err(Error::InvalidSurface {
                        node,
                        field: "duplicate field",
                    });
                }
            }
        }
    }
    Ok(result)
}

fn form(node: usize, p: &Property<'_>) -> Result<Form, Error> {
    match bytes(p) {
        Some(b"Open") => Ok(Form::Open),
        Some(b"Closed") => Ok(Form::Closed),
        Some(b"Periodic") => Ok(Form::Periodic),
        _ => Err(Error::InvalidSurface {
            node,
            field: "Form",
        }),
    }
}

fn control_net(
    node: usize,
    points: NumericArray<'_>,
    count: usize,
    width: usize,
    remaining: &mut usize,
    limits: &Limits,
) -> Result<Vec<[f64; 4]>, Error> {
    let invalid = || Error::InvalidSurface {
        node,
        field: "Points",
    };
    if Some(points.len()) != count.checked_mul(width) {
        return Err(invalid());
    }
    *remaining = remaining
        .checked_sub(count)
        .ok_or(Error::LimitExceeded("max_control_points"))?;
    let mut net = Vec::new();
    reserve(&mut net, count, limits)?;
    for i in 0..count {
        let component = |j| finite(points, width * i + j).ok_or_else(invalid);
        let point = [
            component(0)?,
            component(1)?,
            component(2)?,
            if width == 4 { component(3)? } else { 1. },
        ];
        if point[3] <= 0. {
            return Err(invalid());
        }
        net.push(point);
    }
    Ok(net)
}

/// Read `Geometry/NurbsCurve` objects in file order. The returned curves
/// include 2D trim curves, which may have no direct model instances.
pub fn curves<'a>(doc: &'a Document<'a>, limits: &Limits) -> Result<Vec<Curve<'a>>, Error> {
    let _scope = allocation::LoadScope::new(limits.max_allocation);
    let list = geometries(doc, b"NurbsCurve", limits)?;
    let mut result = Vec::new();
    reserve(&mut result, list.len(), limits)?;
    let mut remaining = limits.max_control_points;
    for Geometry {
        node,
        source,
        models,
        ..
    } in list
    {
        let [order, dimension, topology, points, knots] = fields(
            doc,
            node,
            [b"Order", b"Dimension", b"Form", b"Points", b"KnotVector"],
        )?;
        let invalid = |field| Error::InvalidSurface { node, field };
        let prop = |i: usize| match &doc.properties[doc.nodes[i].properties.clone()] {
            [p] => Some(p),
            _ => None,
        };
        let order = order
            .and_then(prop)
            .and_then(integer)
            .ok_or_else(|| invalid("Order"))?;
        let dimension = match dimension {
            None => 3,
            Some(i) => prop(i)
                .and_then(integer)
                .filter(|v| matches!(v, 2 | 3))
                .and_then(|v| u8::try_from(v).ok())
                .ok_or_else(|| invalid("Dimension"))?,
        };
        let form = form(
            node,
            topology.and_then(prop).ok_or_else(|| invalid("Form"))?,
        )?;
        let points = points
            .and_then(|i| array(doc, i))
            .ok_or_else(|| invalid("Points"))?;
        let knots = knots
            .and_then(|i| array(doc, i))
            .ok_or_else(|| invalid("KnotVector"))?;
        let count = points.len() / 4;
        let points = control_net(node, points, count, 4, &mut remaining, limits)?;
        let basis = basis(node, count, order, form, knots, "KnotVector", limits)?;
        result.push(Curve {
            source,
            models,
            dimension,
            basis,
            points,
        });
    }
    Ok(result)
}

fn read_surface<'a>(
    doc: &'a Document<'a>,
    info: Geometry<'a>,
    patch: bool,
    remaining: &mut usize,
    limits: &Limits,
) -> Result<Surface<'a>, Error> {
    let Geometry {
        node,
        source,
        models,
        trimmed,
    } = info;
    let invalid = |field| Error::InvalidSurface { node, field };
    let [dimensions, orders, forms, steps, flip, points, knots_u, knots_v, types, closed, cap_u, cap_v] =
        fields(
            doc,
            node,
            [
                b"Dimensions",
                b"NurbsSurfaceOrder",
                b"Form",
                b"Step",
                b"FlipNormals",
                b"Points",
                b"KnotVectorU",
                b"KnotVectorV",
                b"PatchType",
                b"Closed",
                b"UCapped",
                b"VCapped",
            ],
        )?;
    let properties = |i: usize| &doc.properties[doc.nodes[i].properties.clone()];
    let pair = |i: usize, name| {
        let [a, b] = properties(i) else {
            return Err(invalid(name));
        };
        Ok([
            integer(a).ok_or_else(|| invalid(name))?,
            integer(b).ok_or_else(|| invalid(name))?,
        ])
    };
    let sizes = pair(
        dimensions.ok_or_else(|| invalid("Dimensions"))?,
        "Dimensions",
    )?;
    let mut step = match steps {
        Some(i) => pair(i, "Step")?.map(|n| {
            if n <= 0 {
                4
            } else {
                u32::try_from(n).unwrap_or(u32::MAX)
            }
        }),
        None => [4; 2],
    };
    let flip_normals = match flip.map(properties) {
        None => false,
        Some([Property::Bool(b) | Property::BoolAlt(b)]) => *b != 0,
        Some([value]) => integer(value).ok_or_else(|| invalid("FlipNormals"))? != 0,
        _ => return Err(invalid("FlipNormals")),
    };

    let values =
        |i: Option<usize>, field| i.and_then(|i| array(doc, i)).ok_or_else(|| invalid(field));
    let dimension = |n: i64| {
        usize::try_from(n)
            .ok()
            .filter(|&n| n >= 2)
            .ok_or_else(|| invalid("Dimensions"))
    };
    let dims = [dimension(sizes[0])?, dimension(sizes[1])?];
    let count = dims[0]
        .checked_mul(dims[1])
        .ok_or_else(|| invalid("Dimensions"))?;
    let points = control_net(
        node,
        values(points, "Points")?,
        count,
        if patch { 3 } else { 4 },
        remaining,
        limits,
    )?;
    let (bases, patch) = if patch {
        let unsupported = |field| Error::UnsupportedPatch { node, field };
        for (i, field) in [(cap_u, "UCapped"), (cap_v, "VCapped")] {
            if let Some(i) = i {
                if pair(i, field)? != [0, 0] {
                    return Err(unsupported(field));
                }
            }
        }
        let [u, v] = properties(types.ok_or_else(|| invalid("PatchType"))?) else {
            return Err(invalid("PatchType"));
        };
        let kind = |p: &Property<'_>| match bytes(p) {
            Some(b"Linear") => Ok(PatchType::Linear),
            Some(b"BSpline") => Ok(PatchType::BSpline),
            Some(b"Bezier") => Ok(PatchType::Bezier),
            _ => Err(unsupported("PatchType")),
        };
        let types = [kind(u)?, kind(v)?];
        let closed = pair(closed.ok_or_else(|| invalid("Closed"))?, "Closed")?;
        let axis = |i: usize| patch_basis(node, dims[i], types[i], closed[i], limits);
        for i in 0..2 {
            if types[i] == PatchType::Bezier {
                step[i] = step[i].saturating_mul(3);
            }
        }
        ([axis(0)?, axis(1)?], Some(types))
    } else {
        let orders = pair(
            orders.ok_or_else(|| invalid("NurbsSurfaceOrder"))?,
            "NurbsSurfaceOrder",
        )?;
        let [u, v] = properties(forms.ok_or_else(|| invalid("Form"))?) else {
            return Err(invalid("Form"));
        };
        let bases = [
            basis(
                node,
                dims[0],
                orders[0],
                form(node, u)?,
                values(knots_u, "KnotVectorU")?,
                "KnotVectorU",
                limits,
            )?,
            basis(
                node,
                dims[1],
                orders[1],
                form(node, v)?,
                values(knots_v, "KnotVectorV")?,
                "KnotVectorV",
                limits,
            )?,
        ];

        (bases, None)
    };
    Ok(Surface {
        source,
        models,
        trimmed,
        patch,
        flip_normals,
        step,
        bases,
        points,
    })
}

fn patch_basis(
    node: usize,
    count: usize,
    kind: PatchType,
    closed: i64,
    limits: &Limits,
) -> Result<Basis, Error> {
    let form = match closed {
        0 => Form::Open,
        1 if kind != PatchType::Bezier => Form::Periodic,
        _ => {
            return Err(Error::UnsupportedPatch {
                node,
                field: "Closed",
            })
        }
    };
    let order = if kind == PatchType::Linear { 2 } else { 4 };
    if count < order || (kind == PatchType::Bezier && !(count - 1).is_multiple_of(3)) {
        return Err(Error::InvalidSurface {
            node,
            field: "Dimensions",
        });
    }
    let wrap = if form == Form::Periodic { order - 1 } else { 0 };
    let length = count
        .checked_add(order + wrap)
        .ok_or(Error::LimitExceeded("max_allocation"))?;
    let mut knots = Vec::new();
    reserve(&mut knots, length, limits)?;
    let spans = if kind == PatchType::Bezier {
        (count - 1) / 3
    } else {
        count + wrap + 1 - order
    };
    for i in 0..length {
        let k = if kind == PatchType::Bezier {
            (i.saturating_sub(1) / 3).min(spans) as f64
        } else {
            i as f64 - (order - 1) as f64
        };
        knots.push(k / spans as f64);
    }
    Ok(Basis {
        count,
        order,
        form,
        knots,
        spans,
    })
}

fn finite(values: NumericArray<'_>, i: usize) -> Option<f64> {
    if let NumericArray::Property(Property::AsciiArray(a)) = values {
        if matches!(a.get(i)?, AsciiValue::Bare(_)) {
            return None;
        }
    }
    values.f64(i).filter(|x| x.is_finite())
}

fn basis(
    node: usize,
    count: usize,
    order: i64,
    form: Form,
    values: NumericArray<'_>,
    field: &'static str,
    limits: &Limits,
) -> Result<Basis, Error> {
    let invalid = Error::InvalidSurface { node, field };
    let order = usize::try_from(order)
        .ok()
        .filter(|&n| n >= 2)
        .ok_or(Error::InvalidSurface {
            node,
            field: if field == "KnotVector" {
                "Order"
            } else {
                "NurbsSurfaceOrder"
            },
        })?;
    if order > MAX_ORDER {
        return Err(Error::LimitExceeded("order"));
    }
    let wrap = match form {
        Form::Open => 0,
        Form::Closed => 1,
        Form::Periodic => order - 1,
    };
    if count < order || count.checked_add(order + wrap) != Some(values.len()) {
        return Err(invalid);
    }
    let mut knots = Vec::new();
    reserve(&mut knots, values.len(), limits)?;
    let mut repeats = 0;
    let start = order - 1;
    let end = values.len() - order;
    let mut spans = 0;
    for i in 0..values.len() {
        let Some(v) = finite(values, i) else {
            return Err(invalid);
        };
        if i > 0 && v < knots[i - 1] {
            return Err(invalid);
        }
        if i > 0 && v == knots[i - 1] {
            repeats += 1;
            // An interior knot with full multiplicity would require two
            // different positions at the same parameter, not one shared edge.
            if repeats >= order || (repeats == order - 1 && i > start && i - repeats < end) {
                return Err(invalid);
            }
        } else {
            repeats = 0;
            if i > start && i <= end {
                spans += 1;
            }
        }
        knots.push(v);
    }
    if spans == 0 || knots[start] == knots[start + 1] || knots[end] == knots[end - 1] {
        return Err(invalid);
    }
    // Closed curves meet at the duplicated control point. Periodic curves
    // need the same knot spacing across both copies of the wrapped support.
    if form == Form::Closed && (knots[0] != knots[start] || knots[end] != knots[values.len() - 1]) {
        return Err(invalid);
    }
    if form == Form::Periodic && order > 2 {
        let period = knots[end] - knots[start];
        if !period.is_finite() {
            return Err(invalid);
        }
        for (&a, &b) in knots.iter().zip(&knots[count..]) {
            if (b - a - period).abs() > 1e-10 * period {
                return Err(invalid);
            }
        }
    }
    Ok(Basis {
        count,
        order,
        form,
        knots,
        spans,
    })
}
