//! Curve reconstruction and property bindings from pinned ufbx 0.23.1 (MIT).
use crate::animation::*;
use crate::canon::{s, Obj, V};
use crate::canon_dom::CurveArray;
use crate::canon_scene::{CanonScene, DumpLimits, ElementType as T};
use crate::conversion_budget::{Budget, Path};
use crate::fallible_map::Map as BTreeMap;
use crate::scene_property;
use crate::Error;

fn auto_tangent(
    times: [f64; 3],
    values: [f64; 3],
    weights: [f32; 2],
    bias: f32,
    flags: u32,
) -> f32 {
    let [prev, time, next] = times;
    let [pv, v, nv] = values;
    if flags & 0x1000 != 0 && (pv - v).abs().min((nv - v).abs()) <= 0.0 {
        return 0.0;
    }
    let mut slope = (nv - pv) / (next - prev);
    if flags & 0x2000 == 0 {
        let left = (v - pv) / (time - prev);
        let right = (nv - v) / (next - time);
        let delta = (time - prev) / (next - prev);
        slope = slope * 0.5 + (left * (1.0 - delta) + right * delta) * 0.5;
        let bw = f64::from(bias).abs() / 100.0;
        if bw > 0.0001 {
            let target = if bias > 0.0 { right } else { left };
            let bd = target - slope;
            slope = slope * (1.0 - bw) + target * bw;
            let abw = bw - 5.0;
            if abw > 0.0 {
                let sign = if bd.abs() > 0.00001 {
                    bd
                } else {
                    f64::from(bias)
                };
                let sign = if sign > 0.0 { 1.0 } else { -1.0 };
                slope += abw * abw * sign * 40.0;
            }
        }
    }
    if flags & 0x4000 != 0 {
        let sign = if slope >= 0.0 { 1.0 } else { -1.0 };
        let mut abs = sign * slope;
        let rl = f64::from(weights[0]) * (time - prev);
        let rr = f64::from(weights[1]) * (next - time);
        let ml = if rl > 0.0 { sign * (v - pv) / rl } else { 0.0 };
        let mr = if rr > 0.0 { sign * (nv - v) / rr } else { 0.0 };
        let ml = if ml > 0.0 { ml } else { 0.0 };
        let mr = if mr > 0.0 { mr } else { 0.0 };
        if abs > ml {
            abs = ml;
        }
        if abs > mr {
            abs = mr;
        }
        slope = sign * abs;
    }
    crate::numeric::round_f32(slope)
}
fn auto_edge(t0: f64, t1: f64, v0: f64, v1: f64, bias: f32, flags: u32) -> f32 {
    if flags & 0x4000 != 0 || (flags & 0x1000 != 0 && (v1 - v0).abs() <= 0.0) {
        return 0.0;
    }
    let mut slope = (v1 - v0) / (t1 - t0);
    if flags & 0x2000 == 0 {
        let b = f64::from(bias).abs() / 100.0 - 5.0;
        if b > 0.0 {
            slope += b * b * if bias > 0.0 { 1.0 } else { -1.0 } * 40.0;
        }
    }
    crate::numeric::round_f32(slope)
}
struct Reader<'s, 'd> {
    doc: &'s crate::syntax::Document<'d>,
    ascii: bool,
    elements: &'s [crate::canon_scene::Element],
    children: &'s scene_property::PropertyIndex,
    budget: &'s Budget,
}
impl Reader<'_, '_> {
    fn child(&self, n: usize, name: &[u8]) -> Option<usize> {
        self.children
            .children(n)
            .find(|&c| self.doc.nodes[c].name == name)
    }
    fn array(
        &self,
        n: usize,
        name: &[u8],
        width: usize,
        limit: usize,
    ) -> Result<CurveArray<'_>, Error> {
        let c = self
            .child(n, name)
            .ok_or("animation: missing curve array")?;
        self.budget.work(crate::canon_dom::data_len(self.doc, c)?)?;
        for p in &self.doc.properties[self.doc.nodes[c].properties.clone()] {
            let count = match p {
                crate::syntax::Property::Array { count, .. } => *count,
                crate::syntax::Property::AsciiArray(v) => v.len(),
                _ => 0,
            };
            if count > limit / width {
                return Err(crate::Error::LimitExceeded(crate::Limit::Allocation));
            }
        }
        if name == b"KeyTime" {
            use crate::syntax::{AsciiValue, Property};
            for p in &self.doc.properties[self.doc.nodes[c].properties.clone()] {
                match p {
                    Property::Array { kind, .. } if !matches!(kind, b'l' | b'i') => {
                        return Err("animation: key times require integer storage".into())
                    }
                    Property::F32(b) if !f32::from_bits(*b).is_finite() => {
                        return Err("animation: nonfinite key time".into())
                    }
                    Property::F64(b) if !f64::from_bits(*b).is_finite() => {
                        return Err("animation: nonfinite key time".into())
                    }
                    Property::AsciiArray(v)
                        if v.iter().any(|v| {
                            matches!(v,AsciiValue::F64(b) if !f64::from_bits(*b).is_finite())
                                || matches!(v, AsciiValue::Bare(_))
                        }) =>
                    {
                        return Err("animation: invalid key time".into())
                    }
                    _ => {}
                }
            }
        }

        let array = crate::canon_dom::curve_array(self.doc, c, self.ascii, self.budget)?
            .ok_or("animation: invalid curve array")?;
        // Charge the canonical byte width even when f32 values are widened
        // on demand. The declared count was checked before conversion.
        let len = match &array {
            CurveArray::FloatValues(v) => v.len().checked_mul(8),
            _ => Some(array.bytes().len()),
        };
        if len.is_none_or(|len| len > limit || !len.is_multiple_of(width)) {
            return Err("animation: array limit or type".into());
        }
        Ok(array)
    }
    fn ext(&self, n: usize, name: &[u8]) -> Result<Extrapolation, Error> {
        use crate::canon_dom::{node_data, NodeData, Scalar};
        let mut out = Extrapolation {
            mode: ExtrapolationMode::Constant,
            repeat_count: -1,
        };
        let Some(n) = self.child(n, name) else {
            return Ok(out);
        };
        let number = |name| -> Result<Option<i64>, Error> {
            self.child(n, name)
                .map(|c| {
                    Ok(match node_data(self.doc, c, self.ascii, self.budget)? {
                        NodeData::Values(v) => v.first().and_then(|x| match x {
                            Scalar::Num(i, _) => Some(*i),
                            Scalar::Str(_) => None,
                        }),
                        _ => None,
                    })
                })
                .transpose()
                .map(Option::flatten)
        };
        if let Some(c) = number(b"Type")? {
            let c = i32::try_from(c).map_err(|_| "animation: extrapolation type out of range")?;
            out.mode = match c {
                65 => ExtrapolationMode::RepeatRelative,
                75 => ExtrapolationMode::Slope,
                77 => ExtrapolationMode::Mirror,
                82 => ExtrapolationMode::Repeat,
                _ => ExtrapolationMode::Constant,
            };
            out.repeat_count = i32::try_from(number(b"Repetition")?.unwrap_or(-1))
                .map_err(|_| "animation: extrapolation repetition out of range")?
                .max(-1);
        }
        Ok(out)
    }
    fn legacy_curve(
        &self,
        i: usize,
        n: usize,
        limit: usize,
        max_keys: usize,
    ) -> Result<AnimationCurve, Error> {
        let keys = legacy_keys(
            self.doc,
            self.ascii,
            self.children,
            self.budget,
            n,
            limit,
            max_keys,
        )?;
        Ok(AnimationCurve {
            element: i,
            source_id: 0,
            keys,
            pre_extrapolation: self.ext(n, b"Pre-Extrapolation")?,
            post_extrapolation: self.ext(n, b"Post-Extrapolation")?,
        })
    }
    fn curve(
        &self,
        i: usize,
        n: usize,
        limit: usize,
        max_keys: usize,
    ) -> Result<AnimationCurve, Error> {
        if self.doc.version < 7000 {
            return self.legacy_curve(i, n, limit, max_keys);
        }
        let ticks = self.array(n, b"KeyTime", 8, limit.min(max_keys.saturating_mul(8)))?;
        let values = self.array(n, b"KeyValueFloat", 8, limit)?;
        let flags = self.array(n, b"KeyAttrFlags", 4, limit)?;
        let attrs = self.array(n, b"KeyAttrDataFloat", 4, limit)?;
        let refs = self.array(n, b"KeyAttrRefCount", 4, limit)?;
        self.decode_curve(i, n, limit, max_keys, [ticks, values, flags, attrs, refs])
    }

    fn decode_curve(
        &self,
        i: usize,
        n: usize,
        limit: usize,
        max_keys: usize,
        [ticks, values, flags, attrs, refs]: [CurveArray<'_>; 5],
    ) -> Result<AnimationCurve, Error> {
        // File data can be unaligned. Chunking bytes and reading little-endian
        // words avoids copying every array into a second typed scratch buffer.
        let times = ticks.bytes().as_chunks::<8>().0;
        let flags = flags.bytes().as_chunks::<4>().0;
        let attrs = attrs.bytes().as_chunks::<4>().0;
        let refs = refs.bytes().as_chunks::<4>().0;
        let count = times.len();
        if count > max_keys
            || count
                .checked_mul(std::mem::size_of::<Keyframe>())
                .is_none_or(|b| b > limit)
        {
            return Err(crate::Error::LimitExceeded(crate::Limit::AnimationKeys));
        }
        let doubles = values.bytes().as_chunks::<8>().0;
        let value_count = match &values {
            CurveArray::FloatValues(v) => v.len(),
            _ => doubles.len(),
        };
        if value_count != count
            || flags.len() != refs.len()
            || attrs.len()
                != refs
                    .len()
                    .checked_mul(4)
                    .ok_or("animation: count overflow")?
        {
            return Err("animation: mismatched curve arrays".into());
        }
        if times
            .windows(2)
            .any(|p| i64::from_le_bytes(p[0]) > i64::from_le_bytes(p[1]))
        {
            return Err("animation: unsorted key times".into());
        }
        let value_at = |k: usize| match &values {
            CurveArray::FloatValues(v) => f64::from(f32::from_le_bytes(v[k])),
            _ => f64::from_le_bytes(doubles[k]),
        };
        if (0..count).any(|k| !value_at(k).is_finite()) {
            return Err("animation: nonfinite key value".into());
        }
        let mut total = 0usize;
        for r in refs.iter().copied().map(i32::from_le_bytes) {
            if r <= 0 {
                return Err("animation: invalid attribute repetition".into());
            }
            total = total
                .checked_add(
                    usize::try_from(r)
                        .map_err(|_| "animation: attribute repetition out of range")?,
                )
                .ok_or("animation: count overflow")?;
        }
        if total != count {
            return Err("animation: attribute count mismatch".into());
        }
        let mut keys = Vec::new();
        self.budget.reserve(&mut keys, count)?;
        let (mut sl, mut wl) = (0.0f32, 0.333333f32);
        let mut prev = 0.0;
        let mut run = 0;
        let mut left = refs.first().copied().map_or(0, i32::from_le_bytes);
        for k in 0..count {
            let ticks = i64::from_le_bytes(times[k]);
            let time = ticks as f64 / KTIME;
            let next = times
                .get(k + 1)
                .map_or(time, |&t| i64::from_le_bytes(t) as f64 / KTIME);
            let value = value_at(k);
            let f = u32::from_le_bytes(flags[run]);
            let a =
                [attrs[run * 4], attrs[run * 4 + 1], attrs[run * 4 + 2]].map(f32::from_le_bytes);
            let (mut sr, mut wr, mut nsl, mut nwl) = (a[0], 0.333333f32, a[1], 0.333333f32);
            if f & 0x1000000 != 0 {
                wr = (a[2].to_bits() & 0xffff) as f32 * 0.0001f32;
            }
            if f & 0x2000000 != 0 {
                nwl = (a[2].to_bits() >> 16) as f32 * 0.0001f32;
            }
            let interpolation;
            if f & 2 != 0 {
                interpolation = if f & 0x100 != 0 {
                    Interpolation::ConstantNext
                } else {
                    Interpolation::ConstantPrevious
                };
                wr = 0.333333;
                nwl = 0.333333;
                sr = 0.0;
                nsl = 0.0;
            } else if f & 8 != 0 {
                interpolation = Interpolation::Cubic;
                if f & 0x200 != 0 {
                    let ls = if k > 0 && time > prev {
                        (value - value_at(k - 1)) / (time - prev)
                    } else {
                        0.0
                    };
                    let rs = if k + 1 < count && next > time {
                        (value_at(k + 1) - value) / (next - time)
                    } else {
                        0.0
                    };
                    let factor = if k == 0 || k + 1 == count || time <= prev || next <= time {
                        1.0
                    } else {
                        0.5
                    };
                    let (t, c, b) = (f64::from(a[0]), f64::from(a[1]), f64::from(a[2]));
                    let d00 = factor * (1.0 - t) * (1.0 + b) * (1.0 - c);
                    let d01 = factor * (1.0 - t) * (1.0 - b) * (1.0 + c);
                    let d10 = factor * (1.0 - t) * (1.0 + b) * (1.0 + c);
                    let d11 = factor * (1.0 - t) * (1.0 - b) * (1.0 - c);
                    sl = crate::numeric::round_f32(d00 * ls + d01 * rs);
                    sr = crate::numeric::round_f32(d10 * ls + d11 * rs);
                    nsl = 0.0;
                    nwl = 0.333333;
                } else if f & 0x400 == 0 {
                    if k > 0 && k + 1 < count && time > prev && next > time {
                        let ts = [prev, time, next];
                        let vs = [value_at(k - 1), value, value_at(k + 1)];
                        let ws = [wl, wr];
                        if (sl + sr).abs() <= 0.0001f32 {
                            sr = auto_tangent(ts, vs, ws, sr, f);
                            sl = sr;
                        } else {
                            sl = auto_tangent(ts, vs, ws, -sl, f);
                            sr = auto_tangent(ts, vs, ws, sr, f);
                        }
                    } else if k > 0 && time > prev {
                        sr = auto_edge(prev, time, value_at(k - 1), value, -sl, f);
                        sl = sr;
                    } else if k + 1 < count && next > time {
                        sr = auto_edge(time, next, value, value_at(k + 1), sr, f);
                        sl = sr;
                    } else {
                        sr = 0.0;
                        sl = 0.0;
                    }
                }
            } else {
                interpolation = Interpolation::Linear;
                wr = 0.333333;
                nwl = 0.333333;
                sr = if next > time {
                    crate::numeric::round_f32((value_at(k + 1) - value) / (next - time))
                } else {
                    0.0
                };
                nsl = sr;
            }
            let ld = if time > prev {
                crate::numeric::round_f32(f64::from(wl) * (time - prev))
            } else {
                0.0
            };
            let rd = if next > time {
                crate::numeric::round_f32(f64::from(wr) * (next - time))
            } else {
                0.0
            };
            let key = Keyframe {
                ticks,
                time,
                value,
                interpolation,
                left: Tangent {
                    dx: ld,
                    dy: if time > prev { ld * sl } else { 0.0 },
                },
                right: Tangent {
                    dx: rd,
                    dy: if next > time { rd * sr } else { 0.0 },
                },
            };
            if ![key.left.dx, key.left.dy, key.right.dx, key.right.dy]
                .iter()
                .all(|v| v.is_finite())
            {
                return Err("animation: nonfinite tangent".into());
            }
            self.budget.push(&mut keys, key)?;
            sl = nsl;
            wl = nwl;
            prev = time;
            left -= 1;
            if left == 0 {
                run += 1;
                left = refs.get(run).copied().map_or(0, i32::from_le_bytes);
            }
        }
        Ok(AnimationCurve {
            element: i,
            source_id: self.elements[i].source_id.unwrap_or(0),
            keys,
            pre_extrapolation: self.ext(n, b"Pre-Extrapolation")?,
            post_extrapolation: self.ext(n, b"Post-Extrapolation")?,
        })
    }
}
/// `ufbxi_read_take_anim_channel`: heterogeneous Key array, versions 4003–4005.
fn legacy_keys(
    doc: &crate::syntax::Document<'_>,
    ascii: bool,
    children: &scene_property::PropertyIndex,
    budget: &Budget,
    n: usize,
    limit: usize,
    max_keys: usize,
) -> Result<Vec<Keyframe>, Error> {
    let child = |n: usize, name: &[u8]| children.children(n).find(|&c| doc.nodes[c].name == name);
    use crate::canon_dom::{node_data, NodeData, Scalar};
    let scalar = |name: &[u8]| -> Result<Option<f64>, Error> {
        child(n, name)
            .map(|c| {
                Ok(match node_data(doc, c, ascii, budget)? {
                    NodeData::Values(v) => v.first().and_then(|s| match s {
                        Scalar::Num(_, v) => Some(*v),
                        _ => None,
                    }),
                    _ => None,
                })
            })
            .transpose()
            .map(Option::flatten)
    };
    let count = scalar(b"KeyCount")?.ok_or("animation: missing legacy key count")?;
    if !count.is_finite() || count < 0.0 || count.fract() != 0.0 || count > max_keys as f64 {
        return Err(Error::LimitExceeded(crate::Limit::AnimationKeys));
    }
    let count = usize::try_from(crate::numeric::saturating_i64(count))
        .map_err(|_| Error::LimitExceeded(crate::Limit::AnimationKeys))?;
    budget.charge(count, std::mem::size_of::<Keyframe>())?;
    let version = scalar(b"KeyVer")?
        .filter(|&v| v > 0.0)
        .unwrap_or(if doc.version < 6000 { 4004.0 } else { 4005.0 });
    let c = child(n, b"Key").ok_or("animation: missing legacy keys")?;
    let data = match node_data(doc, c, ascii, budget)? {
        NodeData::Reals(v) => v,
        _ => return Err("animation: invalid legacy keys".into()),
    };
    if data.len() > limit / 8 {
        return Err(Error::LimitExceeded(crate::Limit::Allocation));
    }
    budget.work(data.len())?;
    let mut at = 0usize;
    let next = |at: &mut usize| -> Result<f64, Error> {
        let v = *data.get(*at).ok_or("animation: truncated legacy key")?;
        *at = at.checked_add(1).ok_or("animation: legacy key overflow")?;
        if !v.is_finite() {
            return Err("animation: nonfinite legacy key".into());
        }
        Ok(v)
    };
    let mut keys: Vec<Keyframe> = Vec::new();
    let (mut sl, mut wl) = (0.0f32, 0.333333f32);
    let mut prev = 0.0;
    for k in 0..count {
        let tick = next(&mut at)?;
        let time = tick / KTIME;
        let value = next(&mut at)?;
        if k > 0 && time < prev {
            return Err("animation: unsorted legacy keys".into());
        }
        let mode = next(&mut at)?;
        let (mut sr, mut wr, mut nsl, mut nwl) = (0.0f32, 0.333333f32, 0.0f32, 0.333333f32);
        let mut auto = false;
        let interpolation = if mode == f64::from(b'U') {
            let slope = next(&mut at)?;
            let mut weights = 1;
            if slope == f64::from(b's') || slope == f64::from(b'b') {
                sr = crate::numeric::round_f32(next(&mut at)?);
                nsl = crate::numeric::round_f32(next(&mut at)?);
                if version == 4003.0 {
                    weights = 0;
                }
            } else if slope == f64::from(b'a') {
                auto = true;
                if version <= 4004.0 {
                    weights = 0;
                }
            } else if slope == f64::from(b'p') || slope == f64::from(b'q') {
                auto = true;
                next(&mut at)?;
                next(&mut at)?;
                weights = if version <= 4004.0 { 1 } else { 2 };
            } else if slope == f64::from(b't') {
                auto = true;
                next(&mut at)?;
                next(&mut at)?;
                next(&mut at)?;
                weights = 0;
            } else if slope == f64::from(b'd') {
                auto = true;
                next(&mut at)?;
            } else {
                return Err("animation: unknown legacy slope mode".into());
            }
            for _ in 0..weights {
                match next(&mut at)? {
                    v if v == f64::from(b'n') || v == f64::from(b'c') => {}
                    v if v == f64::from(b'a') => {
                        wr = crate::numeric::round_f32(next(&mut at)?);
                        nwl = crate::numeric::round_f32(next(&mut at)?);
                    }
                    v if v == f64::from(b'l') => {
                        nwl = crate::numeric::round_f32(next(&mut at)?);
                    }
                    v if v == f64::from(b'r') => {
                        wr = crate::numeric::round_f32(next(&mut at)?);
                    }
                    _ => return Err("animation: unknown legacy weight mode".into()),
                }
            }
            Interpolation::Cubic
        } else if mode == f64::from(b'L') {
            Interpolation::Linear
        } else if mode == f64::from(b'C') {
            if version >= 4004.0 && next(&mut at)? == f64::from(b'n') {
                Interpolation::ConstantNext
            } else {
                Interpolation::ConstantPrevious
            }
        } else {
            return Err("animation: unknown legacy key mode".into());
        };
        let (nt, nv) = if k + 1 < count {
            (
                *data.get(at).ok_or("animation: missing next key")? / KTIME,
                *data.get(at + 1).ok_or("animation: missing next value")?,
            )
        } else {
            (time, value)
        };
        if auto {
            sl = if k > 0 {
                auto_tangent(
                    [prev, time, nt],
                    [keys[k - 1].value, value, nv],
                    [wl, wr],
                    0.0,
                    0x6000,
                )
            } else {
                0.0
            };
            sr = sl;
        }
        if interpolation == Interpolation::Linear {
            sr = if nt > time {
                crate::numeric::round_f32((nv - value) / (nt - time))
            } else {
                0.0
            };
            nsl = sr;
        }
        let ld = if time > prev {
            crate::numeric::round_f32(f64::from(wl) * (time - prev))
        } else {
            0.0
        };
        let rd = if nt > time {
            crate::numeric::round_f32(f64::from(wr) * (nt - time))
        } else {
            0.0
        };
        if ![ld, rd, sl, sr, ld * sl, rd * sr]
            .iter()
            .all(|v| v.is_finite())
        {
            return Err("animation: nonfinite legacy tangent".into());
        }
        budget.push(
            &mut keys,
            Keyframe {
                ticks: crate::numeric::saturating_i64(tick),
                time,
                value,
                interpolation,
                left: Tangent::new(ld, if time > prev { ld * sl } else { 0.0 }),
                right: Tangent::new(rd, if nt > time { rd * sr } else { 0.0 }),
            },
        )?;
        sl = nsl;
        wl = nwl;
        prev = time;
    }
    if at != data.len() {
        return Err("animation: trailing legacy key data".into());
    }
    Ok(keys)
}

fn property(
    p: &scene_property::AuthoredProperty<'_>,
    a: &crate::api_alloc::Budget,
) -> Result<EvaluatedProperty, Error> {
    Ok(EvaluatedProperty {
        property_type: p.kind as u8,
        flags: p.flags,
        value_int: p.value_int,
        components: p.value_real,
        value_str: a.bytes(p.value_str)?,
        value_blob: a.bytes(p.value_blob)?,
    })
}
fn prop_obj(name: &[u8], p: &EvaluatedProperty) -> V {
    V::Obj(
        Obj::new()
            .with("name", s(name))
            .with("type", V::I(i64::from(p.property_type)))
            .with("flags", V::I(i64::from(p.flags)))
            .with("value_int", V::I(p.value_int))
            .with("value_real_arr", V::Vec(p.components.to_vec()))
            .with("value_str", s(&p.value_str))
            .with("value_blob", s(&p.value_blob)),
    )
}
fn binding_obj(b: &AnimationBinding, a: &Animation) -> Obj {
    Obj::new()
        .with("element", V::Ref(Some(b.element)))
        .with("prop_name", s(&b.property))
        .with("anim_value", V::Ref(Some(a.values[b.value].element)))
}
// Validate and charge every source array before either helper detection or key
// reconstruction can decode it. Repeated connections never repeat decoding.
fn check_curve_counts(
    counts: [usize; 5],
    limits: &DumpLimits,
    budget: &Budget,
) -> Result<(), Error> {
    if counts[0] > limits.max_keys {
        return Err(crate::Error::LimitExceeded(crate::Limit::AnimationKeys));
    }
    if counts[0] != counts[1]
        || counts[2] != counts[4]
        || counts[4].checked_mul(4) != Some(counts[3])
    {
        return Err("animation: mismatched curve arrays".into());
    }
    budget.charge(counts[0], std::mem::size_of::<Keyframe>() * 2)?;
    for count in counts {
        budget.charge(count, 128)?;
    }
    Ok(())
}

fn preflight_curves(
    doc: &crate::syntax::Document<'_>,
    elements: &[crate::canon_scene::Element],
    children: &scene_property::PropertyIndex,
    deferred: &crate::syntax::DeferredData<'_>,
    limits: &DumpLimits,
    budget: &Budget,
) -> Result<(), Error> {
    for e in elements {
        if e.ty != T::AnimCurve {
            continue;
        }
        let n = e.node.ok_or("animation: curve source")?;
        if let Some(summary) = deferred.curve_summary(n) {
            budget.work(summary.children as usize)?;
            check_curve_counts(summary.counts.map(|n| n as usize), limits, budget)?;
            continue;
        }
        let restored = deferred
            .restore(n, &limits.syntax)
            .map_err(crate::canon_scene::syntax_error)?;
        let index = restored
            .as_ref()
            .map(|d| scene_property::PropertyIndex::build(d, limits.max_allocation))
            .transpose()
            .map_err(crate::api::property_error)?;
        let (doc, n, children) = match (&restored, &index) {
            (Some(d), Some(p)) => (&**d, d.object_node(), p),
            _ => (doc, n, children),
        };
        budget.work(children.children(n).count())?;
        if doc.version < 7000 {
            for c in children.children(n) {
                if doc.nodes[c].name == b"Key" {
                    let count = crate::canon_dom::data_len(doc, c)?;
                    budget.work(count)?;
                    budget.charge(count, 16)?;
                }
            }
            continue;
        }
        let mut arrays = [None; 5];
        for c in children.children(n) {
            let slot = match doc.nodes[c].name {
                b"KeyTime" => 0,
                b"KeyValueFloat" => 1,
                b"KeyAttrFlags" => 2,
                b"KeyAttrDataFloat" => 3,
                b"KeyAttrRefCount" => 4,
                _ => continue,
            };
            if arrays[slot].is_none() {
                arrays[slot] = Some(c);
            }
        }
        let mut counts = [0; 5];
        for (i, node) in arrays.into_iter().enumerate() {
            let node = node.ok_or("animation: missing curve array")?;
            counts[i] = crate::canon_dom::data_len(doc, node)?;
        }
        check_curve_counts(counts, limits, budget)?;
        for c in arrays.into_iter().flatten() {
            for p in &doc.properties[doc.nodes[c].properties.clone()] {
                if let crate::syntax::Property::String(v) = p {
                    budget.charge(v.len(), 8)?;
                }
            }
        }
    }
    Ok(())
}
fn validate_cycles(
    elements: &[crate::canon_scene::Element],
    conns: &crate::conn_table::Connections,
    budget: &Budget,
) -> Result<(), Error> {
    let anim = |k: usize| {
        matches!(
            elements[k].ty,
            T::AnimCurve | T::AnimValue | T::AnimLayer | T::AnimStack
        )
    };
    let mut color = crate::allocation::Temporary::new(budget.filled(elements.len(), 0u8)?)?;
    let mut stack = Vec::new();
    for start in 0..elements.len() {
        if !anim(start) || color[start] != 0 {
            continue;
        }
        color[start] = 1;
        budget.push(&mut stack, (start, 0))?;
        while let Some((i, next)) = stack.last_mut() {
            let Some((k, _)) = conns.src(*i).get(*next) else {
                color[*i] = 2;
                stack.pop();
                continue;
            };
            budget.work(1)?;
            *next += 1;
            if !anim(k) {
                continue;
            }
            if color[k] == 1 {
                return Err("animation: connection cycle".into());
            }
            if color[k] == 0 {
                color[k] = 1;
                budget.push(&mut stack, (k, 0))?;
            }
        }
    }
    drop(crate::allocation::Temporary::new(stack)?);
    Ok(())
}
/// Element-indexed helper and owner membership, built once per projection.
type HelperIndex = (
    crate::allocation::Temporary<Option<usize>>,
    crate::allocation::Temporary<Option<usize>>,
);
pub(crate) fn helper_index(
    n: usize,
    pairs: &[(usize, usize)],
    budget: &crate::api_alloc::Budget,
) -> Result<HelperIndex, Error> {
    let mut helper = crate::allocation::Temporary::new(budget.filled(n, None)?)?;
    let mut owner = crate::allocation::Temporary::new(budget.filled(n, None)?)?;
    for &(o, h) in pairs {
        helper[o] = Some(h);
        owner[h] = Some(o);
    }
    Ok((helper, owner))
}
type PropertyMap = BTreeMap<Vec<u8>, EvaluatedProperty>;
#[derive(Default)]
struct PropertyMaps {
    maps: BTreeMap<usize, PropertyMap>,
    empty: PropertyMap,
}
impl std::ops::Index<usize> for PropertyMaps {
    type Output = PropertyMap;
    fn index(&self, index: usize) -> &Self::Output {
        self.maps.get(&index).unwrap_or(&self.empty)
    }
}
impl PropertyMaps {
    fn ensure(
        &mut self,
        index: usize,
        a: &crate::api_alloc::Budget,
    ) -> Result<&mut PropertyMap, Error> {
        self.maps
            .try_get_or_insert_with(index, a, || Ok(PropertyMap::new()))
    }
}
/// Template default lists of the elements. FBX 7 objects of one type share
/// one template, so its decoded list is stored once (`shared`, keyed by the
/// template's property container) instead of once per object; other lists
/// (FBX 6 takes and channels) stay per element.
#[derive(Default)]
struct DefaultMaps {
    per_element: PropertyMaps,
    shared: Vec<PropertyMap>,
    /// `(container node, index in shared)`, sorted by container.
    by_container: Vec<(usize, usize)>,
    shared_of: Vec<Option<usize>>,
}
impl std::ops::Index<usize> for DefaultMaps {
    type Output = PropertyMap;
    fn index(&self, index: usize) -> &Self::Output {
        match self.shared_of.get(index).copied().flatten() {
            Some(k) => &self.shared[k],
            None => &self.per_element[index],
        }
    }
}
impl DefaultMaps {
    fn set(
        &mut self,
        doc: &crate::syntax::Document<'_>,
        element: usize,
        list: &[scene_property::AuthoredProperty<'_>],
        a: &crate::api_alloc::Budget,
    ) -> Result<(), Error> {
        let container = list
            .first()
            .filter(|_| doc.version >= 7000)
            .and_then(|p| doc.nodes.get(p.source_node))
            .and_then(|n| n.parent);
        let (Some(container), Some(slot)) = (container, self.shared_of.get_mut(element)) else {
            let map = self.per_element.ensure(element, a)?;
            for p in list {
                map.try_insert(a.bytes(p.name)?, property(p, a)?, a)?;
            }
            return Ok(());
        };
        let k = match self
            .by_container
            .binary_search_by_key(&container, |&(c, _)| c)
        {
            Ok(pos) => self.by_container[pos].1,
            Err(pos) => {
                let mut map = PropertyMap::new();
                for p in list {
                    map.try_insert(a.bytes(p.name)?, property(p, a)?, a)?;
                }
                let k = self.shared.len();
                a.push(&mut self.shared, map)?;
                a.reserve(&mut self.by_container, 1)?;
                self.by_container.insert(pos, (container, k));
                k
            }
        };
        *slot = Some(k);
        Ok(())
    }
}
pub(crate) fn project(scn: &mut CanonScene<'_>, limits: &DumpLimits) -> Result<(), Error> {
    let budget = Budget::new(
        limits.max_allocation,
        limits.max_animation_work,
        Path::Curves,
    );
    budget.charge(scn.doc.nodes.len(), 64)?;
    budget.charge(scn.elements.len(), 1024)?;
    budget.work(scn.doc.nodes.len() + scn.elements.len())?;
    // Standard XYZ channels need no intermediate maps unless another
    // channel animates their properties (which mutates flags below).
    let mut compact_xyz = scn.lean;
    for i in 0..scn.elements.len() {
        let conns = scn.conns.src(i);
        budget.charge(conns.len(), 128)?;
        for (dst, prop) in conns {
            budget.charge(prop.len(), 8)?;
            if !prop.is_empty()
                && scn.elements[i].ty == T::AnimValue
                && scn.elements[dst].ty == T::AnimValue
            {
                compact_xyz = false;
            }
        }
    }
    let children = &scn.props;
    preflight_curves(
        &scn.doc,
        &scn.elements,
        children,
        &scn.deferred,
        limits,
        &budget,
    )?;
    validate_cycles(&scn.elements, &scn.conns, &budget)?;
    let mut a = std::mem::take(&mut scn.animation);
    a.allocation_limit = limits.max_allocation;
    a.creation = budget.collect((0..scn.elements.len()).map(|i| scn.created(i)))?;
    a.ids = budget.collect(scn.elements.iter().map(|e| e.source_id))?;
    let mut authored = PropertyMaps::default();
    let mut defaults = DefaultMaps {
        // The parity path writes every element's defaults into its records.
        shared_of: if scn.lean {
            budget.filled(scn.elements.len(), None)?
        } else {
            Vec::new()
        },
        ..DefaultMaps::default()
    };
    let (helper_for, owner_for) = helper_index(scn.elements.len(), &scn.scale_helpers, &budget)?;
    // Animation lists follow ufbx's creation order, not the canonical order.
    // Creation ranks are a permutation for both legacy and modern files.
    // Invert it directly, keeping the conservative work charge.
    let mut by_creation = budget.filled(scn.elements.len(), 0)?;
    budget.sort_work(by_creation.len())?;
    for (i, &rank) in a.creation.iter().enumerate() {
        by_creation[rank] = i;
    }
    let by_creation = crate::allocation::Temporary::new(by_creation)?;
    let r = Reader {
        doc: &scn.doc,
        ascii: scn.ascii,
        elements: &scn.elements,
        children,
        budget: &budget,
    };
    let alloc = &r.budget;
    alloc.reserve(
        &mut a.curves,
        scn.elements.iter().filter(|e| e.ty == T::AnimCurve).count(),
    )?;
    alloc.reserve(
        &mut a.values,
        scn.elements.iter().filter(|e| e.ty == T::AnimValue).count(),
    )?;
    let channel_index: BTreeMap<_, _> =
        BTreeMap::try_from_iter(scn.deformers.channels.iter().map(|(k, c)| (*k, c)), alloc)?;
    let compact_bits = |i: usize| {
        let e = &scn.elements[i];
        if compact_xyz && e.ty == T::AnimValue {
            e.node.and_then(|n| scn.deferred.xyz(n))
        } else {
            None
        }
    };
    let mut xyz_count = 0usize;
    let mut empty_curve_template = false;
    for &i in &by_creation {
        let e = &scn.elements[i];
        let Some(n) = e.node else {
            continue;
        };
        // A summarized curve has no authored property container. Once the
        // normal reader has checked the empty subtype and found no defaults,
        // other such curves in this document have no layers to publish.
        let node = &scn.doc.nodes[n];
        let plain_curve = e.ty == T::AnimCurve
            && node.name == b"AnimationCurve"
            && scn.deferred.curve_summary(n).is_some()
            && matches!(scn.doc.properties[node.properties.clone()].get(2),
                Some(crate::syntax::Property::String(s)) if s.is_empty())
            && owner_for[i].is_none()
            && helper_for[i].is_none();
        if node.name != b"Shape" && !(plain_curve && empty_curve_template) {
            let xyz = if e.ty == T::AnimValue {
                scn.deferred
                    .xyz(n)
                    .map(|bits| {
                        scene_property::xyz_properties(
                            bits,
                            limits.max_properties,
                            limits.max_allocation,
                        )
                    })
                    .transpose()
                    .map_err(crate::api::property_error)?
            } else {
                None
            };
            let restored = if e.ty == T::AnimValue && xyz.is_none() {
                scn.deferred
                    .restore(n, &limits.syntax)
                    .map_err(crate::canon_scene::syntax_error)?
            } else {
                None
            };
            let restored_index = restored
                .as_ref()
                .map(|d| scene_property::PropertyIndex::build(d, limits.max_allocation))
                .transpose()
                .map_err(crate::api::property_error)?;
            let mut layers = node_layers(
                &scn.doc,
                &scn.props,
                n,
                e.ty,
                owner_for[i].is_some(),
                helper_for[i].is_some(),
                limits,
            )?;
            if let (Some(doc), Some(index)) = (&restored, &restored_index) {
                layers.authored = scene_property::authored_indexed(
                    doc,
                    index,
                    doc.object_node(),
                    limits.max_properties,
                    limits.max_allocation,
                )
                .map_err(crate::api::property_error)?;
            }
            let direct = xyz
                .as_ref()
                .map_or(layers.authored.as_slice(), |p| p.as_slice());
            if compact_xyz && xyz.is_some() {
                xyz_count = xyz_count
                    .checked_add(3)
                    .ok_or(Error::LimitExceeded(crate::Limit::Allocation))?;
            } else if !direct.is_empty() {
                let map = authored.ensure(i, alloc)?;
                for p in direct {
                    map.try_insert(alloc.bytes(p.name)?, property(p, alloc)?, alloc)?;
                }
            }
            if let Some(list) = &layers.defaults {
                defaults.set(&scn.doc, i, list, alloc)?;
            } else if plain_curve && layers.authored.is_empty() {
                empty_curve_template = true;
            }
            scene_property::release_layers(layers)?;
        }
        if e.ty == T::BlendChannel {
            let weight = channel_index.get(&i).map_or(0.0, |c| c.weight);
            let percent = if scn.doc.nodes[n].name == b"Shape" {
                let owner = scn.doc.nodes[n].parent.ok_or("animation: shape owner")?;
                let l = scene_property::layers_indexed(
                    &scn.doc,
                    &scn.props,
                    owner,
                    limits.max_properties,
                    limits.max_allocation,
                )
                .map_err(crate::api::property_error)?;
                l.find(&e.name).map_or(weight * 100.0, |p| p.value_real[0])
            } else if authored[i].is_empty() {
                use crate::canon_dom::{node_data, NodeData, Scalar};
                r.child(n, b"DeformPercent")
                    .map(|c| {
                        Ok::<_, Error>(match node_data(&scn.doc, c, scn.ascii, alloc)? {
                            NodeData::Values(v) => match v.first() {
                                Some(Scalar::Num(_, f)) => Some(*f),
                                _ => None,
                            },
                            _ => None,
                        })
                    })
                    .transpose()?
                    .flatten()
                    .unwrap_or(weight * 100.0)
            } else {
                weight * 100.0
            };
            authored.ensure(i, alloc)?.try_get_or_insert_with(
                alloc.bytes(b"DeformPercent")?,
                alloc,
                || {
                    Ok(EvaluatedProperty {
                        property_type: 3,
                        flags: if scn.doc.nodes[n].name == b"Shape" && percent != 0.0 {
                            0x8000
                        } else {
                            0
                        },
                        components: [percent, 0.0, 0.0, 0.0],
                        ..EvaluatedProperty::default()
                    })
                },
            )?;
        }
        if e.ty == T::AnimCurve {
            // The common little-endian layout needs no restored DOM. Check
            // the same work and widened byte counts as Reader::array before
            // inspecting any values. The general reader handles other layouts.
            if let Some([ticks, values, flags, attrs, refs]) = scn.deferred.curve_arrays(n) {
                let cap = limits.max_allocation;
                for (bytes, source, canonical) in [
                    (ticks, 8, 8),
                    (values, 4, 8),
                    (flags, 4, 4),
                    (attrs, 4, 4),
                    (refs, 4, 4),
                ] {
                    let count = bytes.len() / source;
                    alloc.work(count)?;
                    if count > cap / canonical {
                        return Err(crate::Error::LimitExceeded(crate::Limit::Allocation));
                    }
                }
                let attrs = crate::canon_dom::attribute_words(attrs, alloc)?;
                let curve = r.decode_curve(
                    i,
                    n,
                    cap,
                    limits.max_keys,
                    [
                        CurveArray::Borrowed(ticks),
                        CurveArray::FloatValues(values.as_chunks::<4>().0),
                        CurveArray::Borrowed(flags),
                        attrs,
                        CurveArray::Borrowed(refs),
                    ],
                )?;
                alloc.push(&mut a.curves, curve)?;
                continue;
            }
            let restored = scn
                .deferred
                .restore(n, &limits.syntax)
                .map_err(crate::canon_scene::syntax_error)?;
            let curve = if let Some(doc) = restored.as_ref() {
                let children = scene_property::PropertyIndex::build(doc, limits.max_allocation)
                    .map_err(crate::api::property_error)?;
                let reader = Reader {
                    doc,
                    ascii: scn.ascii,
                    elements: &scn.elements,
                    children: &children,
                    budget: alloc,
                };
                reader.curve(i, doc.object_node(), limits.max_allocation, limits.max_keys)?
            } else {
                r.curve(i, n, limits.max_allocation, limits.max_keys)?
            };
            alloc.push(&mut a.curves, curve)?;
        }
    }
    drop(helper_for);
    drop(owner_for);
    drop(channel_index);
    let mut curve_index =
        crate::allocation::Temporary::new(alloc.filled(scn.elements.len(), None)?)?;
    for (k, c) in a.curves.iter().enumerate() {
        curve_index[c.element] = Some(k);
    }
    for &i in &by_creation {
        let e = &scn.elements[i];
        if e.ty != T::AnimValue {
            continue;
        }
        let xyz = compact_bits(i).map(|bits| bits.map(f64::from_bits));
        let direct = xyz.is_none().then(|| &authored[i]);
        let get = |name: &[u8]| {
            direct
                .and_then(|map| map.get(name))
                .or_else(|| defaults[i].get(name))
                .map(|p| p.components[0])
        };
        let mut v = AnimationValue {
            element: i,
            source_id: e.source_id.unwrap_or(0),
            default_value: [0.0; 3],
            curves: [None; 3],
        };
        if let Some(components) = xyz {
            v.default_value = components;
        } else {
            for (c, (plain, prefixed)) in [
                (b"X".as_slice(), b"d|X".as_slice()),
                (b"Y", b"d|Y"),
                (b"Z", b"d|Z"),
            ]
            .into_iter()
            .enumerate()
            {
                v.default_value[c] = get(prefixed).or_else(|| get(plain)).unwrap_or(0.0);
            }
        }
        if scn.doc.version < 7000 {
            if let Some(n) = e.node {
                v.default_value =
                    crate::legacy::defaults(&scn.doc, &scn.props, n, scn.ascii, alloc)?;
            }
        }
        let dst_conns = scn.conns.dst(i);
        r.budget.sort_work(dst_conns.len())?;
        let mut bind = |(src, name): (usize, &[u8])| {
            if let Some(k) = curve_index[src] {
                let c = match name {
                    b"Y" | b"d|Y" => 1,
                    b"Z" | b"d|Z" => 2,
                    _ => 0,
                };
                v.curves[c] = Some(k);
                if let Some(value) = xyz
                    .filter(|_| name == crate::syntax::XYZ_NAMES[c])
                    .map(|v| v[c])
                    .or_else(|| get(name))
                {
                    v.default_value[c] = value;
                }
            }
        };
        if dst_conns.iter().is_sorted_by(|a, b| a.1 <= b.1) {
            dst_conns.iter().for_each(bind);
        } else {
            let mut conns = alloc.collect(dst_conns.iter())?;
            alloc.stable_sort(&mut conns, |a, b| a.1.cmp(b.1))?;
            for connection in crate::allocation::Temporary::new(conns)? {
                bind(connection);
            }
        }
        alloc.push(&mut a.values, v)?;
    }
    drop(curve_index);
    let mut value_index =
        crate::allocation::Temporary::new(alloc.filled(scn.elements.len(), None)?)?;
    for (k, v) in a.values.iter().enumerate() {
        value_index[v.element] = Some(k);
    }
    r.budget.path.set(Path::Layers);
    for v in &a.values {
        let src_conns = scn.conns.src(v.element);
        r.budget.work(src_conns.len())?;
        for (dst, name) in src_conns {
            if name.is_empty() {
                continue;
            }
            let map = authored.ensure(dst, alloc)?;
            if let Some(p) = map.get_mut(name) {
                p.flags |= 0x2000;
                continue;
            }
            let p = map.try_get_or_insert_with(alloc.bytes(name)?, alloc, || {
                let mut p = match defaults[dst].get(name) {
                    Some(p) => p.try_clone(alloc)?,
                    None => EvaluatedProperty {
                        flags: 0,
                        components: if name == b"Lcl Scaling" {
                            [1.0, 1.0, 1.0, 0.0]
                        } else {
                            [0.0; 4]
                        },
                        property_type: match name {
                            b"Lcl Translation" => 9,
                            b"Lcl Rotation" => 10,
                            b"Lcl Scaling" => 11,
                            _ => 0,
                        },
                        ..EvaluatedProperty::default()
                    },
                };
                if scn.doc.version < 6000 && defaults[dst].get(name).is_none() {
                    p.components[..3].copy_from_slice(&v.default_value);
                }
                p.flags |= 0x1001;
                p.value_str.clear();
                p.value_blob.clear();
                Ok(p)
            })?;
            p.flags |= 0x2000;
        }
    }
    for &i in &by_creation {
        let e = &scn.elements[i];
        if e.ty != T::AnimLayer {
            continue;
        }
        let get = |name: &[u8]| authored[i].get(name).or_else(|| defaults[i].get(name));
        let int = |name: &[u8]| get(name).map_or(0, |p| p.value_int);
        let mode = int(b"BlendMode");
        let mut layer = AnimationLayer {
            element: i,
            source_id: e.source_id.unwrap_or(0),
            name: alloc.text(&e.name)?,
            weight: clamp_weight(get(b"Weight").map_or(1.0, |p| p.components[0] / 100.0)),
            weight_is_animated: false,
            blended: mode == 0 || mode == 2,
            additive: mode == 0,
            compose_rotation: int(b"RotationAccumulationMode") == 0,
            compose_scale: int(b"ScaleAccumulationMode") == 0,
            values: Vec::new(),
            bindings: Vec::new(),
        };
        let dst_conns = scn.conns.dst(i);
        r.budget.sort_work(dst_conns.len())?;
        // Consume each index once, restoring it for the next layer below.
        // Keep the conservative charge for deduplication and the value list.
        r.budget.charge(dst_conns.len(), 80)?;
        for (src, name) in dst_conns {
            if !name.is_empty() {
                continue;
            }
            let Some(value) = value_index[src].take() else {
                continue;
            };
            alloc.push(&mut layer.values, value)?;
            let src_conns = scn.conns.src(src);
            r.budget.work(src_conns.len())?;
            for (dst, prop) in src_conns {
                if !prop.is_empty() {
                    r.budget
                        .charge(1, std::mem::size_of::<AnimationBinding>() * 4)?;
                    r.budget.charge(prop.len(), 2)?;
                    alloc.push(
                        &mut layer.bindings,
                        AnimationBinding {
                            element: dst,
                            source_id: scn.elements[dst].source_id.unwrap_or(0),
                            property: alloc.bytes(prop)?,
                            value,
                        },
                    )?;
                }
            }
        }
        for &k in &layer.values {
            value_index[a.values[k].element] = Some(k);
        }
        r.budget.sort_work(layer.bindings.len())?;
        alloc.stable_sort(&mut layer.bindings, |a, b| {
            a.element.cmp(&b.element).then(a.property.cmp(&b.property))
        })?;
        layer.weight_is_animated = get(b"Weight").is_some_and(|p| p.flags & 0x2000 != 0);
        alloc.push(&mut a.layers, layer)?;
    }
    drop(value_index);
    let mut layer_index =
        crate::allocation::Temporary::new(alloc.filled(scn.elements.len(), None)?)?;
    for (k, l) in a.layers.iter().enumerate() {
        layer_index[l.element] = Some(k);
    }
    for &i in &by_creation {
        let e = &scn.elements[i];
        if e.ty != T::AnimStack {
            continue;
        }
        let get = |name: &[u8]| authored[i].get(name).or_else(|| defaults[i].get(name));
        let bounds = get(b"LocalStart")
            .zip(get(b"LocalStop"))
            .or_else(|| get(b"ReferenceStart").zip(get(b"ReferenceStop")));
        let (time_begin, time_end) = bounds.map_or((0.0, 0.0), |(b, e)| {
            (b.value_int as f64 / KTIME, e.value_int as f64 / KTIME)
        });
        let dst_conns = scn.conns.dst(i);
        r.budget.sort_work(dst_conns.len())?;
        r.budget.charge(dst_conns.len(), 80)?;
        let mut layers = Vec::new();
        for (src, name) in dst_conns {
            if !name.is_empty() {
                continue;
            }
            if let Some(k) = layer_index[src].take() {
                alloc.push(&mut layers, k)?;
            }
        }
        for &k in &layers {
            layer_index[a.layers[k].element] = Some(k);
        }
        alloc.push(
            &mut a.stacks,
            AnimationStack {
                element: i,
                source_id: e.source_id.unwrap_or(0),
                name: alloc.text(&e.name)?,
                time_begin,
                time_end,
                layers,
            },
        )?;
    }
    drop(layer_index);
    drop(by_creation);
    a.default_stack =
        (0..a.stacks.len()).min_by_key(|&i| scn.elements[a.stacks[i].element].ordinal);
    let mut property_count = a
        .properties
        .len()
        .checked_add(xyz_count)
        .ok_or(Error::LimitExceeded(crate::Limit::Allocation))?;
    for map in authored.maps.values() {
        property_count = property_count
            .checked_add(map.len())
            .ok_or(Error::LimitExceeded(crate::Limit::Allocation))?;
    }
    // Shared template lists are not copied into the table (see below).
    for (&i, map) in &defaults.per_element.maps {
        for (name, _) in map {
            let authored_xyz =
                compact_bits(i).is_some() && crate::syntax::XYZ_NAMES.contains(&name.as_slice());
            if !authored_xyz && !authored[i].contains_key(name) {
                property_count = property_count
                    .checked_add(1)
                    .ok_or(Error::LimitExceeded(crate::Limit::Allocation))?;
            }
        }
    }
    if scn.lean {
        let sorted = a.properties.is_empty() && defaults.per_element.maps.is_empty();
        let maps = std::mem::take(&mut authored.maps);
        if sorted && xyz_count == 0 {
            let entries = maps
                .into_iter()
                .flat_map(|(i, map)| map.into_iter().map(move |(name, p)| ((i, name), p)));
            a.properties = BTreeMap::try_from_sorted_unique(entries, alloc, property_count)?;
        } else {
            // Emit channels in element order alongside ordinary authored
            // maps. Every source is already sorted by name and disjoint.
            type PushProperty<'a> =
                dyn FnMut((usize, Vec<u8>), EvaluatedProperty) -> Result<(), Error> + 'a;
            let publish = |push: &mut PushProperty<'_>| {
                let mut maps = maps.into_iter().peekable();
                for i in 0..scn.elements.len() {
                    if let Some((_, map)) = maps.next_if(|(j, _)| *j == i) {
                        for (name, p) in map {
                            push((i, name), p)?;
                        }
                    } else if let Some(bits) = compact_bits(i) {
                        let props = scene_property::xyz_properties(
                            bits,
                            limits.max_properties,
                            limits.max_allocation,
                        )
                        .map_err(crate::api::property_error)?;
                        for p in props {
                            push((i, alloc.bytes(p.name)?), property(&p, alloc)?)?;
                        }
                    }
                }
                Ok(())
            };
            if sorted {
                a.properties = BTreeMap::try_fill_sorted_unique(alloc, property_count, publish)?;
            } else {
                for (i, map) in std::mem::take(&mut defaults.per_element.maps) {
                    for (name, p) in map {
                        a.properties
                            .try_insert_bounded((i, name), p, alloc, property_count)?;
                    }
                }
                publish(&mut |key, p| {
                    a.properties
                        .try_insert_bounded(key, p, alloc, property_count)?;
                    Ok(())
                })?;
            }
        }
        // Shared template defaults stay one list per template; lookups fall
        // back to them after the element's own entries (as the merged table
        // did, where authored entries replaced defaults of the same name).
        a.template_of = std::mem::take(&mut defaults.shared_of);
        a.templates = std::mem::take(&mut defaults.shared);
    } else {
        for i in 0..scn.elements.len() {
            for (name, p) in defaults[i].iter().chain(&authored[i]) {
                a.properties.try_insert_bounded(
                    (i, alloc.bytes(name)?),
                    p.try_clone(alloc)?,
                    alloc,
                    property_count,
                )?;
            }
        }
    }
    let shape_links = scn.elements.iter().any(|e| {
        e.ty == T::BlendChannel && e.node.is_some_and(|n| scn.doc.nodes[n].name == b"Shape")
    });
    let mut node_element = alloc.filled(if shape_links { scn.doc.nodes.len() } else { 0 }, None)?;
    if shape_links {
        for (i, e) in scn.elements.iter().enumerate() {
            if let Some(n) = e.node {
                if scn.doc.version < 7000 && e.ty == T::Mesh {
                    node_element[n] = Some(i);
                } else {
                    node_element[n].get_or_insert(i);
                }
            }
        }
    }
    let mut node_slots = if scn.deformers.clusters.is_empty() {
        Vec::new()
    } else {
        alloc.collect(a.nodes.iter().enumerate().map(|(k, n)| (n.element, k)))?
    };
    node_slots.sort_unstable_by_key(|&(element, _)| element);
    // Property-to-property links (including generated legacy shape channels).
    for (i, e) in scn.elements.iter().enumerate() {
        if e.ty == T::BlendChannel && e.node.is_some_and(|n| scn.doc.nodes[n].name == b"Shape") {
            let owner = scn.doc.nodes[e.node.unwrap()].parent;
            if let Some(owner) = owner.and_then(|n| node_element[n]) {
                if a.stored_property(owner, &e.name).is_some() {
                    a.connections.try_insert(
                        (i, alloc.bytes(b"DeformPercent")?),
                        (owner, alloc.bytes(&e.name)?),
                        alloc,
                    )?;
                    if let Some(p) = a.properties.get_mut(&(i, alloc.bytes(b"DeformPercent")?)) {
                        p.flags |= 0x8000;
                    }
                    if let Some(p) = authored
                        .maps
                        .get_mut(&i)
                        .and_then(|m| m.get_mut(b"DeformPercent".as_slice()))
                    {
                        p.flags |= 0x8000;
                    }
                }
            }
        }
    }
    // Evaluated weights and skin matrices follow the public deformer lists,
    // which are in ufbx creation order.
    a.channels = alloc.collect(scn.deformers.channels.iter().map(|(i, _)| *i))?;
    alloc.stable_sort(&mut a.channels, |&x, &y| {
        scn.created(x).cmp(&scn.created(y))
    })?;
    let mut clusters = alloc.collect(scn.deformers.clusters.iter())?;
    alloc.stable_sort(&mut clusters, |x, y| {
        scn.created(x.0).cmp(&scn.created(y.0))
    })?;
    a.clusters = alloc.collect(clusters.into_iter().map(|(_, c)| {
        (
            c.bone_node.and_then(|e| {
                node_slots
                    .binary_search_by_key(&e, |&(element, _)| element)
                    .ok()
                    .map(|slot| node_slots[slot].1)
            }),
            if c.bone_node.is_some() {
                c.geometry_to_bone.0
            } else {
                c.geometry_to_world.0
            },
        )
    }))?;
    if !scn.lean {
        for (i, e) in scn.elements.iter_mut().enumerate() {
            if let Some(V::Obj(header)) = e.obj.get_mut("element") {
                if let Some(V::Obj(props)) = header.get_mut("props") {
                    let num = authored[i]
                        .values()
                        .filter(|p| p.flags & 0xa000 != 0)
                        .count();
                    if num > 0 {
                        props.set("num_animated", V::U(num as u64));
                        props.set(
                            "props",
                            V::Obj(Obj::new().with(
                                "data",
                                V::List(authored[i].iter().map(|(n, p)| prop_obj(n, p)).collect()),
                            )),
                        );
                    }
                }
            }
        }
        for c in &a.curves {
            let o = &mut scn.elements[c.element].obj;
            o.set(
                "keyframes",
                V::List(
                    c.keys
                        .iter()
                        .map(|k| {
                            V::Obj(
                                Obj::new()
                                    .with("time", V::F(k.time))
                                    .with("value", V::F(k.value))
                                    .with("interpolation", V::I(k.interpolation as i64))
                                    .with(
                                        "left",
                                        V::Obj(
                                            Obj::new()
                                                .with("dx", V::F32(k.left.dx))
                                                .with("dy", V::F32(k.left.dy)),
                                        ),
                                    )
                                    .with(
                                        "right",
                                        V::Obj(
                                            Obj::new()
                                                .with("dx", V::F32(k.right.dx))
                                                .with("dy", V::F32(k.right.dy)),
                                        ),
                                    ),
                            )
                        })
                        .collect(),
                ),
            );
            for (name, v) in [
                ("min_time", c.keys.first().map_or(0.0, |k| k.time)),
                ("max_time", c.keys.last().map_or(0.0, |k| k.time)),
                (
                    "min_value",
                    c.keys
                        .iter()
                        .map(|k| k.value)
                        .reduce(|a, b| if a < b { a } else { b })
                        .unwrap_or(0.0),
                ),
                (
                    "max_value",
                    c.keys
                        .iter()
                        .map(|k| k.value)
                        .reduce(|a, b| if a < b { b } else { a })
                        .unwrap_or(0.0),
                ),
            ] {
                o.set(name, V::F(v));
            }
            for (name, e) in [
                ("pre_extrapolation", c.pre_extrapolation),
                ("post_extrapolation", c.post_extrapolation),
            ] {
                o.set(
                    name,
                    V::Obj(
                        Obj::new()
                            .with("mode", V::I(e.mode as i64))
                            .with("repeat_count", V::I(i64::from(e.repeat_count))),
                    ),
                );
            }
        }
        for v in &a.values {
            let o = &mut scn.elements[v.element].obj;
            o.set("default_value", V::Vec(v.default_value.to_vec()));
            o.set(
                "curves",
                V::List(
                    v.curves
                        .iter()
                        .map(|v| V::Ref(v.map(|k| a.curves[k].element)))
                        .collect(),
                ),
            );
        }
        for l in &a.layers {
            let o = &mut scn.elements[l.element].obj;
            o.set("weight", V::F(l.weight));
            o.set("weight_is_animated", V::Bool(l.weight_is_animated));
            o.set(
                "anim_props",
                V::List(
                    l.bindings
                        .iter()
                        .map(|b| V::Obj(binding_obj(b, &a)))
                        .collect(),
                ),
            );
        }
    }
    scn.animation = a;
    scn.unsupported.retain(|(k, _)| {
        !matches!(
            k,
            crate::scene::UnsupportedKind::AnimationStack
                | crate::scene::UnsupportedKind::AnimationLayer
                | crate::scene::UnsupportedKind::AnimationCurveNode
                | crate::scene::UnsupportedKind::AnimationCurve
        )
    });
    Ok(())
}
/// ufbxi_pre_finalize_scene / ufbxi_setup_scale_helper under COMPENSATE.
pub(crate) fn scale_helpers(
    doc: &crate::syntax::Document<'_>,
    deferred: &crate::syntax::DeferredData<'_>,
    props: &scene_property::PropertyIndex,
    elements: &mut Vec<crate::canon_scene::Element>,
    connections: &mut Vec<(usize, usize, Vec<u8>)>,
    ascii: bool,
    limits: &DumpLimits,
) -> Result<Vec<(usize, usize)>, Error> {
    let budget = Budget::new(
        limits.max_allocation,
        limits.max_animation_work,
        Path::Helpers,
    );
    budget.charge(doc.nodes.len(), 64)?;
    budget.charge(elements.len(), 512)?;
    budget.work(doc.nodes.len() + elements.len())?;
    let dom_children = props;
    preflight_curves(doc, elements, dom_children, deferred, limits, &budget)?;
    let n = elements.len();
    let mut original = crate::allocation::Temporary::new(budget.filled(n, 0)?)?;
    let mut scale = crate::allocation::Temporary::new(budget.filled(n, [1.0; 3])?)?;
    let mut animated = crate::allocation::Temporary::new(budget.filled(n, false)?)?;
    let mut parent = crate::allocation::Temporary::new(budget.filled(n, None)?)?;
    for (i, e) in elements.iter().enumerate() {
        if e.ty != T::Node {
            continue;
        }
        let Some(node) = e.node else {
            continue;
        };
        let l = scene_property::layers_indexed(
            doc,
            props,
            node,
            limits.max_properties,
            limits.max_allocation,
        )
        .map_err(crate::api::property_error)?;
        original[i] = match l.find(b"InheritType").map_or(-1, |p| p.value_int) {
            0 => 2,
            2 => 1,
            _ => 0,
        };
        if let Some(p) = l.find(b"Lcl Scaling") {
            scale[i].copy_from_slice(&p.value_real[..3]);
        }
    }
    let mut constant = crate::allocation::Temporary::new(budget.filled(n, [f64::NAN; 3])?)?;
    let mut has_constant = crate::allocation::Temporary::new(budget.filled(n, true)?)?;
    for (i, e) in elements.iter().enumerate() {
        if e.ty == T::AnimValue {
            if let Some(node) = e.node {
                let l = scene_property::layers_indexed(
                    doc,
                    props,
                    node,
                    limits.max_properties,
                    limits.max_allocation,
                )
                .map_err(crate::api::property_error)?;
                if doc.version < 7000 {
                    constant[i] = crate::legacy::defaults(doc, props, node, ascii, &budget)?;
                    continue;
                }
                if let Some(bits) = deferred.xyz(node) {
                    let direct = scene_property::xyz_properties(
                        bits,
                        limits.max_properties,
                        limits.max_allocation,
                    )
                    .map_err(crate::api::property_error)?;
                    constant[i] = direct.map(|p| p.value_real[0]);
                    continue;
                }
                let restored = deferred
                    .restore(node, &limits.syntax)
                    .map_err(crate::canon_scene::syntax_error)?;
                let restored_index = restored
                    .as_ref()
                    .map(|d| scene_property::PropertyIndex::build(d, limits.max_allocation))
                    .transpose()
                    .map_err(crate::api::property_error)?;
                let direct = match (&restored, &restored_index) {
                    (Some(d), Some(p)) => Some(
                        scene_property::authored_indexed(
                            d,
                            p,
                            d.object_node(),
                            limits.max_properties,
                            limits.max_allocation,
                        )
                        .map_err(crate::api::property_error)?,
                    ),
                    _ => None,
                };
                let find = |name: &[u8]| {
                    direct
                        .as_ref()
                        .and_then(|p| p.binary_search_by(|p| p.name.cmp(name)).ok().map(|i| &p[i]))
                        .or_else(|| l.find(name))
                };
                for (c, (plain, prefixed)) in [
                    (b"X".as_slice(), b"d|X".as_slice()),
                    (b"Y", b"d|Y"),
                    (b"Z", b"d|Z"),
                ]
                .into_iter()
                .enumerate()
                {
                    constant[i][c] = find(prefixed)
                        .or_else(|| find(plain))
                        .map_or(f64::NAN, |p| p.value_real[0]);
                }
            }
        }
    }
    let mut ranges = crate::allocation::Temporary::new(budget.filled(n, None)?)?;
    for (i, e) in elements.iter().enumerate() {
        if e.ty != T::AnimCurve {
            continue;
        }
        let node = e.node.ok_or("animation: curve source")?;
        if let Some(values) = deferred.curve_values(node) {
            budget.work(values.len())?;
            ranges[i] = Some(crate::syntax::curve_range(
                values.iter().map(|x| f64::from(f32::from_le_bytes(*x))),
            ));
            continue;
        }
        let restored = deferred
            .restore(node, &limits.syntax)
            .map_err(crate::canon_scene::syntax_error)?;
        let restored_index = restored
            .as_ref()
            .map(|d| scene_property::PropertyIndex::build(d, limits.max_allocation))
            .transpose()
            .map_err(crate::api::property_error)?;
        let (doc, node, dom_children) = match (&restored, &restored_index) {
            (Some(d), Some(p)) => (&**d, d.object_node(), p),
            _ => (doc, node, dom_children),
        };
        if doc.version < 7000 {
            let keys = legacy_keys(
                doc,
                ascii,
                dom_children,
                &budget,
                node,
                limits.max_allocation,
                limits.max_keys,
            )?;
            ranges[i] = Some(
                keys.iter()
                    .fold(None::<(f64, f64)>, |acc, k| {
                        Some(acc.map_or((k.value, k.value), |(lo, hi)| {
                            (
                                if lo < k.value { lo } else { k.value },
                                if hi < k.value { k.value } else { hi },
                            )
                        }))
                    })
                    .unwrap_or((0.0, 0.0)),
            );
            continue;
        }
        let value_node = dom_children
            .children(node)
            .find(|&c| doc.nodes[c].name == b"KeyValueFloat")
            .ok_or("animation: missing curve array")?;
        budget.work(crate::canon_dom::data_len(doc, value_node)?)?;
        let values = crate::canon_dom::node_data(doc, value_node, ascii, &budget)?;
        ranges[i] = Some(match values {
            crate::canon_dom::NodeData::Reals(v) => crate::syntax::curve_range(budget.scratch(v)?),
            _ => (0.0, 0.0),
        });
    }
    budget.work(connections.len())?;
    for (src, dst, prop) in connections.iter() {
        if elements[*src].ty == T::AnimCurve && elements[*dst].ty == T::AnimValue {
            let (min, max) = ranges[*src].ok_or("animation: curve range")?;
            let c = match prop.as_slice() {
                b"Y" | b"d|Y" => 1,
                b"Z" | b"d|Z" => 2,
                _ => 0,
            };
            if max - min >= f64::from(0.001f32) {
                has_constant[*dst] = false;
            } else {
                let value = (min + max) * 0.5;
                if constant[*dst][c].is_nan() {
                    constant[*dst][c] = value;
                }
                if (constant[*dst][c] - value).abs() > f64::from(0.001f32) {
                    has_constant[*dst] = false;
                }
            }
        }
    }
    budget.work(connections.len())?;
    for (src, dst, prop) in connections.iter() {
        if elements[*src].ty == T::AnimValue && prop == b"Lcl Scaling" {
            animated[*dst] |= !has_constant[*src]
                || (constant[*src][0] - scale[*dst][0]).abs()
                    + (constant[*src][1] - scale[*dst][1]).abs()
                    + (constant[*src][2] - scale[*dst][2]).abs()
                    >= f64::from(0.001f32);
        }
        if elements[*src].ty == T::Node
            && elements[*dst].ty == T::Node
            && prop.is_empty()
            && parent[*src].is_none()
        {
            parent[*src] = Some(*dst);
        }
    }
    let mut required = crate::allocation::Temporary::new(budget.filled(n, false)?)?;
    for (i, p) in parent.iter().enumerate() {
        if original[i] != 0 {
            if let Some(p) = p.filter(|&p| p != 0) {
                let v = scale[p];
                let r = v[0];
                if animated[p]
                    || (v[0] - r).abs() + (v[1] - r).abs() + (v[2] - r).abs() >= f64::from(0.001f32)
                    || v[0].abs() <= f64::from(0.01f32)
                {
                    required[p] = true;
                }
            }
        }
    }
    // ufbxi_pre_finalize_scene recursively carries helpers through a
    // componentwise branch, including ignore-parent-scale descendants.
    let mut children = crate::allocation::Temporary::new(budget.filled(n, Vec::new())?)?;
    for (i, p) in parent.iter().enumerate() {
        if let Some(p) = p {
            budget.push(&mut children[*p], i)?;
        }
    }
    let initial: Vec<_> = budget.collect((1..n).filter(|&i| required[i]))?;
    let mut recursive = crate::allocation::Temporary::new(budget.filled(n, false)?)?;
    for owner in initial {
        let mut pending = budget.collect(children[owner].iter().copied())?;
        while let Some(i) = pending.pop() {
            budget.work(1)?;
            if (parent[i] != Some(owner) || original[i] == 2) && original[i] != 0 && !recursive[i] {
                recursive[i] = true;
                required[i] = true;
                budget.reserve(&mut pending, children[i].len())?;
                pending.extend_from_slice(&children[i]);
            }
        }
    }
    let additional = required.iter().skip(1).filter(|&&v| v).count();
    if additional != 0
        && elements
            .len()
            .checked_add(additional)
            .is_none_or(|n| n > limits.index.max_objects)
    {
        return Err(Error::LimitExceeded(crate::Limit::Objects));
    }
    budget.reserve(elements, additional)?;
    let mut pairs = Vec::new();
    let mut helpers = crate::allocation::Temporary::new(budget.filled(n, None)?)?;
    for i in 1..n {
        if required[i] {
            if elements.len() >= limits.index.max_objects {
                return Err(crate::Error::LimitExceeded(crate::Limit::Objects));
            }
            budget.charge(1, 1024)?;
            let e = &elements[i];
            let helper = elements.len();
            let key = budget.format(format_args!(
                "synthetic:{}:role:scale-helper:type:1:ordinal:0",
                e.key_display()
            ))?;
            let element = crate::canon_scene::Element::new(
                e.ordinal,
                e.source_id,
                T::Node,
                e.node,
                Vec::new(),
            )
            .with_key(key);
            budget.push(elements, element)?;
            helpers[i] = Some(helper);
            budget.push(&mut pairs, (i, helper))?;
        }
    }
    budget.work(connections.len())?;
    for (src, dst, prop) in connections.iter_mut() {
        if let Some(h) = helpers.get(*dst).copied().flatten() {
            let redirect = match elements[*src].ty {
                T::Node => original[*src] == 0,
                T::AnimValue => prop == b"Lcl Scaling",
                _ => true,
            };
            if redirect {
                *dst = h;
            }
        } else if elements[*dst].ty == T::SkinCluster {
            if let Some(h) = helpers.get(*src).copied().flatten() {
                *src = h;
            }
        }
    }
    for &(owner, helper) in &pairs {
        budget.push(connections, (helper, owner, Vec::new()))?;
    }
    Ok(pairs)
}
pub(crate) fn node_layers<'a>(
    doc: &'a crate::syntax::Document<'a>,
    props: &scene_property::PropertyIndex,
    n: usize,
    ty: T,
    helper: bool,
    owner: bool,
    limits: &DumpLimits,
) -> Result<scene_property::PropertyLayers<'a>, Error> {
    let mut l =
        scene_property::layers_indexed(doc, props, n, limits.max_properties, limits.max_allocation)
            .map_err(crate::api::property_error)?;
    if doc.version < 7000 && doc.nodes[n].name == b"Model" {
        l.authored.retain(|p| {
            (crate::legacy::node_property(p.name) || p.flags & 0x2 != 0) == (ty == T::Node)
        });
    }
    if doc.version < 7000 && ty == T::AnimLayer {
        l.authored.clear();
    }
    let moved = |name: &[u8]| {
        matches!(
            name,
            b"Lcl Scaling" | b"GeometricTranslation" | b"GeometricRotation" | b"GeometricScaling"
        )
    };
    if helper {
        l.authored.retain(|p| moved(p.name));
        l.defaults = None;
    }
    if owner {
        for p in &mut l.authored {
            if moved(p.name) {
                p.value_real = [0.0; 4];
                if p.name == b"Lcl Scaling" || p.name == b"GeometricScaling" {
                    p.value_real[..3].fill(1.0);
                }
                p.value_int = crate::numeric::saturating_i64(p.value_real[0]);
            }
        }
    }
    Ok(l)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::syntax::Property;

    const INPUT: &[u8] = br#"; FBX 7.4.0
Objects: {
 AnimationCurve: 1, "AnimCurve::C", "" {
 KeyTime: *2 { a: 0,46186158000 }
 KeyValueFloat: *2 { a: 0,10 }
 KeyAttrFlags: *1 { a: 4 }
 KeyAttrDataFloat: *4 { a: 0,0,0,0 }
 KeyAttrRefCount: *1 { a: 2 }
 }
 AnimationCurveNode: 2, "AnimCurveNode::T", "" { }
 AnimationLayer: 3, "AnimLayer::L", "" { }
 AnimationStack: 4, "AnimStack::S", "" { }
 Model: 5, "Model::N", "Null" { }
}
Connections: {
 C: "OP",1,2,"d|X"
 C: "OO",2,3
 C: "OO",3,4
 C: "OP",2,5,"Lcl Translation"
}
"#;
    fn binary_curve(big_endian: bool, wide: bool) -> CanonScene<'static> {
        let mut s = crate::canon_scene::project_with(INPUT, &DumpLimits::default(), false).unwrap();
        let mut set = |name: &[u8], kind: u8, mut bytes: Vec<u8>| {
            let width = if matches!(kind, b'l' | b'd') { 8 } else { 4 };
            if big_endian {
                for word in bytes.chunks_exact_mut(width) {
                    word.reverse();
                }
            }
            let n = s.doc.nodes.iter().find(|n| n.name == name).unwrap();
            s.doc.properties[n.properties.start] = Property::Array {
                kind,
                count: bytes.len() / width,
                big_endian,
                bytes: bytes.into(),
            };
        };
        set(
            b"KeyTime",
            b'l',
            [-1, 0, 46186158000, 46186158000]
                .map(i64::to_le_bytes)
                .concat(),
        );
        let values = [-0.0f32, 1.25, -3.0, 4.0];
        if wide {
            set(
                b"KeyValueFloat",
                b'd',
                values.map(|v| f64::from(v).to_le_bytes()).concat(),
            );
        } else {
            set(
                b"KeyValueFloat",
                b'f',
                values.map(f32::to_le_bytes).concat(),
            );
        }
        set(
            b"KeyAttrFlags",
            b'i',
            [0x3000408, 4].map(i32::to_le_bytes).concat(),
        );
        set(
            b"KeyAttrDataFloat",
            b'f',
            [
                0.5,
                -0.25,
                f32::from_bits(0x23450023),
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
            ]
            .map(f32::to_le_bytes)
            .concat(),
        );
        set(
            b"KeyAttrRefCount",
            b'i',
            [2, 2].map(i32::to_le_bytes).concat(),
        );
        s
    }

    fn read_curve(s: &CanonScene<'_>, bytes: usize, work: usize) -> Result<AnimationCurve, Error> {
        let i = s
            .elements
            .iter()
            .position(|e| e.ty == T::AnimCurve)
            .unwrap();
        let children = scene_property::PropertyIndex::build(&s.doc, usize::MAX).unwrap();
        let _scope = crate::allocation::LoadScope::new(bytes);
        let budget = Budget::new(bytes, work, Path::Curves);
        Reader {
            doc: &s.doc,
            ascii: false,
            elements: &s.elements,
            children: &children,
            budget: &budget,
        }
        .curve(i, s.elements[i].node.unwrap(), usize::MAX, 4)
    }

    #[test]
    fn borrowed_curve_arrays_match_projected_keys_and_need_only_output_storage() {
        let projected = read_curve(&binary_curve(true, false), usize::MAX, 20).unwrap();
        assert_eq!(projected.keys[1].interpolation, Interpolation::Cubic);
        assert_eq!(projected.keys[2].interpolation, Interpolation::Linear);
        assert_eq!(projected.keys[1].right.dx, 35.0f32 * 0.0001);
        for wide in [false, true] {
            let s = binary_curve(false, wide);
            let bytes = 4 * std::mem::size_of::<Keyframe>();
            let curve = read_curve(&s, bytes, 20).unwrap();
            assert_eq!(curve, projected);
            assert_eq!(curve.keys[0].value.to_bits(), (-0.0f64).to_bits());
            assert_eq!(
                read_curve(&s, bytes - 1, 20),
                Err(Error::LimitExceeded(crate::Limit::Allocation))
            );
            assert_eq!(
                read_curve(&s, bytes, 19),
                Err(Error::LimitExceeded(crate::Limit::AnimationWork))
            );
        }
    }

    #[test]
    fn borrowed_curve_arrays_retain_errors_and_nan_attribute_conversion() {
        for (name, replacement, error) in [
            (
                b"KeyTime".as_slice(),
                2i64.to_le_bytes().to_vec(),
                "animation: unsorted key times",
            ),
            (
                b"KeyValueFloat",
                f32::NAN.to_le_bytes().to_vec(),
                "animation: nonfinite key value",
            ),
            (
                b"KeyAttrRefCount",
                0i32.to_le_bytes().to_vec(),
                "animation: invalid attribute repetition",
            ),
        ] {
            let mut s = binary_curve(false, false);
            let n = s.doc.nodes.iter().find(|n| n.name == name).unwrap();
            let Property::Array { bytes, .. } = &mut s.doc.properties[n.properties.start] else {
                unreachable!()
            };
            bytes.to_mut()[..replacement.len()].copy_from_slice(&replacement);
            assert_eq!(read_curve(&s, usize::MAX, 20), Err(error.into()));
        }
        let with_nan = |big_endian| {
            let mut s = binary_curve(big_endian, false);
            let n = s
                .doc
                .nodes
                .iter()
                .find(|n| n.name == b"KeyAttrDataFloat")
                .unwrap();
            let Property::Array { bytes, .. } = &mut s.doc.properties[n.properties.start] else {
                unreachable!()
            };
            let bits = 0x7f800123u32;
            bytes.to_mut()[8..12].copy_from_slice(&if big_endian {
                bits.to_be_bytes()
            } else {
                bits.to_le_bytes()
            });
            read_curve(&s, usize::MAX, 20).unwrap()
        };
        assert_eq!(with_nan(false), with_nan(true));
    }

    #[test]
    fn every_curve_array_is_preflighted_before_helper_decoding() {
        for name in [
            b"KeyTime".as_slice(),
            b"KeyValueFloat",
            b"KeyAttrFlags",
            b"KeyAttrDataFloat",
            b"KeyAttrRefCount",
        ] {
            let limits = DumpLimits::default();
            let mut s = crate::canon_scene::project_with(INPUT, &limits, true).unwrap();
            let c = s.doc.nodes.iter().position(|n| n.name == name).unwrap();
            let p = s.doc.nodes[c].properties.start;
            // Impossible binary payload must be rejected using its declared count,
            // before node_data can discard the bytes as empty or allocate them.
            s.doc.properties[p] = Property::Array {
                kind: b'd',
                count: usize::MAX,
                big_endian: false,
                bytes: Vec::new().into(),
            };
            let mut connections = Vec::new();
            let error = scale_helpers(
                &s.doc,
                &s.deferred,
                &s.props,
                &mut s.elements,
                &mut connections,
                false,
                &limits,
            )
            .unwrap_err();
            assert!(
                error.to_string().contains("key limit")
                    || error.to_string().contains("mismatched")
                    || error.to_string().contains("allocation"),
                "{name:?}: {error}"
            );
        }
        let s = crate::canon_scene::project_with(INPUT, &DumpLimits::default(), true).unwrap();
        let children = scene_property::PropertyIndex::build(&s.doc, usize::MAX).unwrap();
        let budget = Budget::new(0, usize::MAX, Path::Curves);
        assert!(preflight_curves(
            &s.doc,
            &s.elements,
            &children,
            &s.deferred,
            &DumpLimits::default(),
            &budget
        )
        .unwrap_err()
        .to_string()
        .contains("allocation limit"));
        let mut elements = s.elements.clone();
        let curve = elements
            .iter()
            .find(|e| e.ty == T::AnimCurve)
            .unwrap()
            .clone();
        // Each curve fits alone, but their combined reconstruction does not.
        elements.push(curve);
        let budget = Budget::new(2500, usize::MAX, Path::Curves);
        assert!(preflight_curves(
            &s.doc,
            &elements,
            &children,
            &s.deferred,
            &DumpLimits::default(),
            &budget
        )
        .unwrap_err()
        .to_string()
        .contains("allocation limit"));
    }

    #[test]
    fn multiplicative_bindings_are_charged_before_copying() {
        let mut s = crate::canon_scene::project_with(INPUT, &DumpLimits::default(), true).unwrap();
        let value = s
            .elements
            .iter()
            .position(|e| e.ty == T::AnimValue)
            .unwrap();
        let target = s
            .elements
            .iter()
            .position(|e| e.ty == T::Node && e.node.is_some())
            .unwrap();
        let layer = s
            .elements
            .iter()
            .position(|e| e.ty == T::AnimLayer)
            .unwrap();
        // 32 more layers fed by `value`, which drives 128 properties.
        let mut edges: Vec<(usize, usize, Vec<u8>)> = s
            .conns
            .edges()
            .filter(|e| e.0 != value)
            .map(|(src, dst, prop)| (src, dst, prop.to_vec()))
            .collect();
        edges.extend((0..128).map(|k| (value, target, format!("Property{k}").into_bytes())));
        for _ in 0..32 {
            let e = s.elements[layer].clone();
            edges.push((value, s.elements.len(), Vec::new()));
            s.elements.push(e);
        }
        s.conns = crate::conn_table::Connections::build(
            s.elements.len(),
            || {
                edges
                    .iter()
                    .map(|(src, dst, prop)| (*src, *dst, prop.as_slice()))
            },
            &crate::api_alloc::Budget::new(usize::MAX),
        )
        .unwrap();
        let limits = DumpLimits {
            max_allocation: 100_000,
            ..Default::default()
        };
        assert!(project(&mut s, &limits)
            .unwrap_err()
            .to_string()
            .contains("allocation limit"));
    }
}
