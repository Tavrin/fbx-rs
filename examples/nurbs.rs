//! Emit an OBJ from a rational quarter cylinder or the untrimmed NURBS
//! surfaces, patches and curves of an FBX document. Output uses the file's geometry space.
//!
//! ```text
//! cargo run --example nurbs > quarter.obj
//! cargo run --example nurbs -- model.fbx 8 > surfaces.obj
//! ```
use fbx_rs::{nurbs, syntax};
use std::io::{self, Write};

const QUARTER: &[u8] = br#"; FBX 7.4.0 project file
FBXHeaderExtension: {
    FBXVersion: 7400
}
Objects: {
    Geometry: 1, "Geometry::Quarter", "NurbsSurface" {
        NurbsSurfaceOrder: 3, 2
        Dimensions: 3, 2
        Form: "Open", "Open"
        Step: 8, 1
        Points: *24 {
            a: 1,0,0,1, 1,1,0,0.7071067811865476, 0,1,0,1,
               1,0,1,1, 1,1,1,0.7071067811865476, 0,1,1,1
        }
        KnotVectorU: *6 { a: 0,0,0,1,1,1 }
        KnotVectorV: *4 { a: 0,0,1,1 }
    }
    Model: 2, "Model::Quarter", "NurbsSurface" {}
}
Connections: {
    C: "OO",1,2
    C: "OO",2,0
}
"#;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let bytes = args.next().map(std::fs::read).transpose()?;
    let detail = args
        .next()
        .map(|s| s.to_string_lossy().parse::<u32>())
        .transpose()?;
    let doc = syntax::parse(
        bytes.as_deref().unwrap_or(QUARTER),
        &syntax::Limits::default(),
    )
    .map_err(|error| format!("FBX syntax error {error:?}"))?;
    let limits = nurbs::Limits::default();
    let mut output = io::BufWriter::new(io::stdout().lock());
    let mut base = 1u64;
    let surfaces = nurbs::surfaces(&doc, &limits)?;
    let patches = nurbs::patches(&doc, &limits)?;
    for (i, surface) in surfaces.iter().chain(&patches).enumerate() {
        if surface.is_trimmed() {
            eprintln!("Skipping trimmed surface {i}");
            continue;
        }
        let steps = detail.map_or_else(|| surface.step(), |n| [n, n]);
        let mesh = surface.tessellate(steps, &limits)?;
        eprintln!(
            "Surface {i} triangles={} instances={}",
            mesh.triangles.len(),
            surface.models().len()
        );
        writeln!(output, "o Surface_{i}")?;
        for [x, y, z] in &mesh.positions {
            writeln!(output, "v {x} {y} {z}")?;
        }
        for [u, v] in &mesh.uvs {
            writeln!(output, "vt {u} {v}")?;
        }
        for [x, y, z] in &mesh.normals {
            writeln!(output, "vn {x} {y} {z}")?;
        }
        for triangle in mesh.triangles {
            let [a, b, c] = triangle.map(|index| base + u64::from(index));
            writeln!(output, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}")?;
        }
        base += mesh.positions.len() as u64;
    }
    for (i, curve) in nurbs::curves(&doc, &limits)?.iter().enumerate() {
        let line = curve.tessellate(detail.unwrap_or(4), &limits)?;
        eprintln!(
            "Curve {i} points={} instances={}",
            line.len(),
            curve.models().len()
        );
        writeln!(output, "o Curve_{i}")?;
        for [x, y, z] in &line {
            writeln!(output, "v {x} {y} {z}")?;
        }
        write!(output, "l")?;
        for _ in line {
            write!(output, " {base}")?;
            base += 1;
        }
        writeln!(output)?;
    }
    output.flush()?;
    if base == 1 {
        return Err("no supported untrimmed surfaces or curves".into());
    }
    Ok(())
}
