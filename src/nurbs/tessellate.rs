use super::{allocation, reserve, Basis, Curve, Error, Form, Limits, Mesh, Surface, MAX_ORDER};
use crate::scene_mesh::{cross, quad_indices, sub};

struct Sample {
    parameter: f64,
    first: usize,
    weights: [f64; MAX_ORDER],
    derivative: [f64; MAX_ORDER],
}

impl Basis {
    // Cox-de Boor basis on one non-empty interval. Only "order" local
    // coefficients survive. Each denominator straddles the interval.
    fn sample(&self, span: usize, t: f64) -> Sample {
        let mut weights = [0.; MAX_ORDER];
        let mut derivative = [0.; MAX_ORDER];
        weights[0] = 1.;
        for degree in 1..self.order {
            let mut carry = 0.;
            for (j, weight) in weights[..degree].iter_mut().enumerate() {
                let left = self.knots[span + 1 + j - degree];
                let right = self.knots[span + 1 + j];
                let w = *weight / (right - left);
                // The derivative of the final degree is a difference of
                // two degree-minus-one basis functions on this support.
                if degree + 1 == self.order {
                    let scaled = degree as f64 * w;
                    derivative[j] -= scaled;
                    derivative[j + 1] += scaled;
                }
                *weight = carry + (right - t) * w;
                carry = (t - left) * w;
            }
            weights[degree] = carry;
        }
        Sample {
            parameter: t,
            first: span + 1 - self.order,
            weights,
            derivative,
        }
    }

    fn samples(&self, steps: u32) -> impl Iterator<Item = Sample> + '_ {
        let end = self.knots.len() - self.order;
        let intervals = (self.order - 1..end).filter(|&i| self.knots[i] < self.knots[i + 1]);
        let interior = intervals.flat_map(move |i| {
            (0..steps).map(move |j| {
                let t = f64::from(j) / f64::from(steps);
                self.sample(i, (1. - t) * self.knots[i] + t * self.knots[i + 1])
            })
        });
        let mut last = if self.form == Form::Open {
            self.sample(end - 1, self.knots[end])
        } else {
            // Evaluate both copies of a seam identically but keep distinct UVs.
            self.sample(self.order - 1, self.knots[self.order - 1])
        };
        last.parameter = self.knots[end];
        interior.chain(std::iter::once(last))
    }

    fn cells(&self, subdivisions: u32, limits: &Limits) -> Result<usize, Error> {
        if subdivisions == 0 {
            return Err(Error::ZeroSubdivision);
        }
        if subdivisions > limits.max_subdivision {
            return Err(Error::LimitExceeded("max_subdivision"));
        }
        let count = self
            .spans
            .checked_mul(subdivisions as usize)
            .ok_or(Error::LimitExceeded("max_vertices"))?;
        if self.form != Form::Open && count < 3 {
            return Err(Error::Degenerate);
        }
        Ok(count)
    }
}

impl Curve<'_> {
    /// Sample a polyline in source space with `subdivisions` line segments
    /// per nonempty knot span. A closed or periodic curve ends with an
    /// exact copy of its first point.
    pub fn tessellate(&self, subdivisions: u32, limits: &Limits) -> Result<Vec<[f64; 3]>, Error> {
        let vertices = self
            .basis
            .cells(subdivisions, limits)?
            .checked_add(1)
            .filter(|&n| n <= limits.max_vertices)
            .ok_or(Error::LimitExceeded("max_vertices"))?;
        let n = self.basis.order;
        if vertices > limits.max_work / (n * n + n) {
            return Err(Error::LimitExceeded("max_work"));
        }
        let _scope = allocation::LoadScope::new(limits.max_allocation);
        let mut positions = Vec::new();
        reserve(&mut positions, vertices, limits)?;
        for sample in self.basis.samples(subdivisions) {
            let mut sum = [0.; 3];
            let mut total = 0.;
            for (i, &w) in sample.weights[..n].iter().enumerate() {
                let p = self.points[(sample.first + i) % self.points.len()];
                total += w * p[3];
                for k in 0..3 {
                    sum[k] += p[k] * (w * p[3]);
                }
            }
            positions.push(cartesian(sum, total)?);
        }
        Ok(positions)
    }
}

fn cartesian(sum: [f64; 3], total: f64) -> Result<[f64; 3], Error> {
    let point = sum.map(|x| x / total);
    if total > 0. && total.is_finite() && point.iter().all(|v| v.is_finite()) {
        Ok(point)
    } else {
        Err(Error::Degenerate)
    }
}

impl Surface<'_> {
    // All supported Patch bases have unit weights. Their geometric normal
    // uses the V × U partial derivatives, unlike the NURBS polygon normals.
    fn patch_normal(&self, u: &Sample, v: &Sample) -> [f64; 3] {
        let [a, b] = &self.bases;
        let mut du = [0.; 3];
        let mut dv = [0.; 3];
        for (j, &y) in v.weights[..b.order].iter().enumerate() {
            let row = ((v.first + j) % b.count) * a.count;
            for (i, &x) in u.weights[..a.order].iter().enumerate() {
                let p = self.points[row + (u.first + i) % a.count];
                for k in 0..3 {
                    du[k] += p[k] * (u.derivative[i] * y);
                    dv[k] += p[k] * (x * v.derivative[j]);
                }
            }
        }
        cross(dv, du)
    }
    fn position(&self, u: &Sample, v: &Sample) -> Result<[f64; 3], Error> {
        let [a, b] = &self.bases;
        let mut sum = [0.; 3];
        let mut total = 0.;
        for (j, &y) in v.weights[..b.order].iter().enumerate() {
            let row = ((v.first + j) % b.count) * a.count;
            for (i, &x) in u.weights[..a.order].iter().enumerate() {
                let p = self.points[row + (u.first + i) % a.count];
                let w = x * y * p[3];
                total += w;
                for k in 0..3 {
                    sum[k] += p[k] * w;
                }
            }
        }
        cartesian(sum, total)
    }

    // Treat only clamped, constant control-net edges as poles. A proximity
    // threshold in world units would silently weld small features.
    fn pole(&self, axis: usize, high: bool) -> bool {
        let b = &self.bases[axis];
        if b.form != Form::Open {
            return false;
        }
        let k = if high { b.knots.len() - 1 } else { 0 };
        if b.knots[k] != b.domain()[usize::from(high)] {
            return false;
        }
        let w = self.bases[0].count;
        let first = if high {
            (b.count - 1) * if axis == 0 { 1 } else { w }
        } else {
            0
        };
        let stride = if axis == 0 { w } else { 1 };
        (1..self.bases[1 - axis].count)
            .all(|i| self.points[first][..3] == self.points[first + i * stride][..3])
    }

    /// Divide each non-empty U and V knot span by the requested positive
    /// counts. For example, `[4, 2]` yields eight cells per span pair.
    /// Counts, work and output bytes are checked before allocating the grid.
    ///
    /// NURBS normals are area-weighted over the adjacent grid faces.
    /// Patch normals come from the V × U partial derivatives. Both UV
    /// copies of each wrapped seam share a normal. A collapsed control-net
    /// edge forms a pole and produces triangles instead of degenerate quads.
    /// A degenerate result can indicate a need for more subdivisions.
    pub fn tessellate(&self, subdivisions: [u32; 2], limits: &Limits) -> Result<Mesh, Error> {
        if self.trimmed {
            return Err(Error::Trimmed);
        }
        let [a, b] = &self.bases;
        let nx = a.cells(subdivisions[0], limits)?;
        let ny = b.cells(subdivisions[1], limits)?;
        let width = nx
            .checked_add(1)
            .ok_or(Error::LimitExceeded("max_vertices"))?;
        let vertices = ny
            .checked_add(1)
            .and_then(|h| h.checked_mul(width))
            .filter(|&n| n <= limits.max_vertices && u32::try_from(n).is_ok())
            .ok_or(Error::LimitExceeded("max_vertices"))?;
        let faces = (nx * ny)
            .checked_mul(2)
            .filter(|&n| n <= limits.max_triangles)
            .ok_or(Error::LimitExceeded("max_triangles"))?;
        let work = a.order * a.order + b.order * b.order + a.order * b.order;
        if vertices > limits.max_work / work {
            return Err(Error::LimitExceeded("max_work"));
        }
        let bytes = vertices
            .checked_mul(size_of::<[f64; 8]>())
            .and_then(|n| n.checked_add(faces.checked_mul(size_of::<[u32; 3]>())?));
        if bytes.is_none_or(|n| n > limits.max_allocation) {
            return Err(Error::LimitExceeded("max_allocation"));
        }

        let _scope = allocation::LoadScope::new(limits.max_allocation);
        let mut mesh = Mesh {
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            triangles: Vec::new(),
        };
        reserve(&mut mesh.positions, vertices, limits)?;
        reserve(&mut mesh.normals, vertices, limits)?;
        reserve(&mut mesh.uvs, vertices, limits)?;
        reserve(&mut mesh.triangles, faces, limits)?;
        mesh.normals.resize(vertices, [0.; 3]);

        let left = self.pole(0, false);
        let right = self.pole(0, true);
        let bottom = self.pole(1, false);
        let top = self.pole(1, true);
        let representative = |i: usize| {
            let mut x = i % width;
            let mut y = i / width;
            if a.form != Form::Open && x == nx {
                x = 0;
            }
            if b.form != Form::Open && y == ny {
                y = 0;
            }
            if (left && x == 0) || (right && x == nx) {
                y = 0;
            }
            if (bottom && y == 0) || (top && y == ny) {
                x = 0;
            }
            y * width + x
        };

        for v in b.samples(subdivisions[1]) {
            for u in a.samples(subdivisions[0]) {
                let i = mesh.positions.len();
                let primary = representative(i);
                let position = if primary == i {
                    self.position(&u, &v)?
                } else {
                    mesh.positions[primary]
                };
                if self.patch.is_some() && primary == i {
                    mesh.normals[i] = self.patch_normal(&u, &v);
                }
                mesh.positions.push(position);
                mesh.uvs.push([u.parameter, v.parameter]);
            }
        }
        for y in 0..ny {
            for x in 0..nx {
                let i = y * width + x;
                let corners = [i, i + 1, i + width + 1, i + width];
                mesh.add_cell(corners, corners.map(representative), self.patch.is_some())?;
            }
        }
        if self.patch.is_some() {
            for triangle in &mut mesh.triangles {
                triangle.swap(1, 2);
            }
        }
        let sign = if self.flip_normals { -1. } else { 1. };
        for i in 0..vertices {
            let primary = representative(i);
            if primary == i {
                let [x, y, z] = mesh.normals[i];
                let length = x.hypot(y).hypot(z);
                if !length.is_finite() || length == 0. {
                    return Err(Error::Degenerate);
                }
                mesh.normals[i] = mesh.normals[i].map(|n| sign * n / length);
            } else {
                mesh.normals[i] = mesh.normals[primary];
            }
        }
        Ok(mesh)
    }
}

impl Mesh {
    fn add_cell(&mut self, corners: [usize; 4], ids: [usize; 4], patch: bool) -> Result<(), Error> {
        let [a, b, c, d] = corners.map(|i| self.positions[i]);
        let normal = cross(sub(c, a), sub(d, b));
        if normal == [0.; 3] || !normal.iter().all(|x| x.is_finite()) {
            return Err(Error::Degenerate);
        }
        let mut count = 0;
        let mut face = [0; 4];
        for (i, &id) in ids.iter().enumerate() {
            // Keep the first corner encountered along a collapsed edge,
            // including the cyclic edge from the last corner to the first.
            // This assigns the pole the same UV as the source polygon.
            if ids[(i + 3) % 4] == id {
                continue;
            }
            if !patch {
                for (acc, value) in self.normals[id].iter_mut().zip(normal) {
                    *acc += value;
                }
            }
            face[count] = corners[i];
            count += 1;
        }
        if count == 3 {
            self.triangle([face[0], face[1], face[2]])?;
        } else if count == 4 {
            let [p, q, r, s, t, u] = quad_indices([a, b, c, d]).map(|k| corners[k]);
            self.triangle([p, q, r])?;
            self.triangle([s, t, u])?;
        } else {
            return Err(Error::Degenerate);
        }
        Ok(())
    }

    fn triangle(&mut self, [i, j, k]: [usize; 3]) -> Result<(), Error> {
        let [a, b, c] = [i, j, k].map(|id| self.positions[id]);
        let n = cross(sub(b, a), sub(c, a));
        if n == [0.; 3] || !n.iter().all(|x| x.is_finite()) {
            return Err(Error::Degenerate);
        }
        let index = |v| u32::try_from(v).map_err(|_| Error::LimitExceeded("max_vertices"));
        self.triangles.push([index(i)?, index(j)?, index(k)?]);
        Ok(())
    }
}
