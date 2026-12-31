//! Sample control points of every mesh. Try `cargo run --example skin_pose`
//! with the rotating pivot, or append `-- path/to/scene.fbx 0.5`.
use fbx_rs::{load, Scene};

fn print_frame(scene: &Scene, time: f64) -> Result<(), Box<dyn std::error::Error>> {
    let pose = scene.evaluate(None, time)?;
    for (node, instance) in scene.nodes().iter().enumerate() {
        let Some(index) = instance.mesh() else {
            continue;
        };
        let mesh = &scene.meshes()[index];
        let points = scene.deformed_positions(node, &pose)?;
        print!(
            "{time:.3}s node {node} {:?}, {} points",
            instance.name(),
            points.len()
        );
        for &s in mesh.skin_deformers() {
            print!(", {:?}", scene.skin_deformers()[s].skinning_method);
        }
        println!();
        for (i, [x, y, z]) in points.iter().take(4).enumerate() {
            println!("  {i}  {x:>10.5} {y:>10.5} {z:>10.5} m");
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let bytes = args.next().map(std::fs::read).transpose()?;
    let time = args
        .next()
        .map(|s| s.to_string_lossy().parse::<f64>())
        .transpose()?;
    if args.next().is_some() || time.is_some_and(|t| !t.is_finite()) {
        return Err("Usage: skin_pose [scene.fbx [seconds]]".into());
    }
    let sample = include_bytes!("../tests/fixtures/dq-pivot.fbx");
    let scene = load(bytes.as_deref().unwrap_or(sample), &Default::default())?;
    if bytes.is_some() {
        print_frame(&scene, time.unwrap_or(0.))?;
    } else {
        for t in [0., 0.5, 1.] {
            print_frame(&scene, t)?;
        }
    }
    Ok(())
}
