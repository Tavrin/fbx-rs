//! List the constraint graph in file order. Try `cargo run --example constraints`
//! or append `-- [--bake] [--arm | path/to/scene.fbx]`. Baking is opt-in.
use fbx_rs::{
    constraints::{self, Object},
    syntax,
};

const SAMPLE: &[u8] = br#"; FBX 7.4.0 project file
FBXHeaderExtension: {
    FBXVersion: 7400
}
Objects: {
    Model: 1, "Model::Mount", "Null" {
        Properties70: {
            P: "Lcl Translation", "Lcl Translation", "", "A",2,3,4
        }
    }
    Model: 2, "Model::Camera", "Null" {}
    Constraint: 3, "Constraint::Rig", "Parent-Child" {
        Properties70: {
            P: "Mount.Weight", "Number", "", "A",75
            P: "Mount.Offset R", "Vector", "", "A",0,15,0
        }
    }
}
Connections: {
    C: "OO",1,0
    C: "OO",2,0
    C: "OP",2,3,"Constrained object (Child)"
    C: "OP",1,3,"Source (Parent)"
}
"#;

fn label(m: Option<Object<'_>>) -> String {
    m.map_or_else(
        || "-".into(),
        |m| String::from_utf8_lossy(m.name).into_owned(),
    )
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1).peekable();
    let bake = args.next_if(|a| a == "--bake").is_some();
    let arm = args.next_if(|a| a == "--arm").is_some();
    let path = if arm { None } else { args.next() };
    if args.next().is_some() {
        return Err("Usage: constraints [--bake] [--arm | file.fbx]".into());
    }
    let input = path.map(std::fs::read).transpose()?;
    let bytes = if arm {
        include_bytes!("../tests/fixtures/constraint-arm.fbx").as_slice()
    } else {
        input.as_deref().unwrap_or(SAMPLE)
    };
    let doc =
        syntax::parse(bytes, &Default::default()).map_err(|e| format!("FBX syntax error {e:?}"))?;
    let items = constraints::read(&doc, &Default::default())?;
    println!("{} constraints", items.len());
    for c in &items {
        println!("{:?} {} driven={} active={} weight={} up={} end={} effector={} axes={:?}/{:?}/{:?} offset={:?} pole={:?}",
            c.kind, label(Some(c.object)), label(c.driven), c.active, c.weight,
            label(c.world_up), label(c.end_joint), label(c.effector),
            c.translation_axes, c.rotation_axes, c.scale_axes, c.offset, c.pole_vector
        );
        for t in &c.targets {
            println!(
                "  {} -> {} weight={} offset={:?}",
                String::from_utf8_lossy(t.binding),
                label(Some(t.model)),
                t.weight,
                t.offset
            );
        }
        for b in &c.animation {
            println!(
                "  {} drives {}",
                label(Some(b.curve_node)),
                String::from_utf8_lossy(b.property)
            );
        }
    }
    if bake {
        let scene = fbx_rs::load(bytes, &Default::default())?;
        let solver = constraints::Solver::new(&scene, &items)?;
        let times = [0.0, 0.5, 1.0];
        let frames = solver.bake(None, &times)?;
        let nodes = scene.nodes();
        let driven: std::collections::BTreeSet<_> = items
            .iter()
            .filter_map(|item| item.driven?.source_id)
            .collect();
        for (t, frame) in times.iter().zip(frames.chunks_exact(nodes.len())) {
            for (node, trs) in nodes.iter().zip(frame) {
                if node
                    .source_id()
                    .is_some_and(|id| arm || driven.contains(&id))
                {
                    println!(
                        "{t:.2}s {} local T={:?} R={:?} S={:?}",
                        node.name(),
                        trs.translation,
                        trs.rotation,
                        trs.scale
                    );
                }
            }
        }
    }
    Ok(())
}
