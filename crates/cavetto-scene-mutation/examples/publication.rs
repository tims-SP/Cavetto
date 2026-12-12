//! Compare this same source against two versions of Scene in release mode.
use cavetto_scene_mutation::{Mutation, Scene};
use std::hint::black_box;
use std::sync::Mutex;
use std::time::Instant;

fn main() {
    for count in [1_000u64, 10_000] {
        let mut scene = Scene::default();
        let create = (0..=count)
            .flat_map(|id| {
                let root = id == 0;
                let make = Mutation::Create {
                    id,
                    kind: if root { "fragment" } else { "text" }.into(),
                    name: String::new(),
                    text: id.to_string(),
                };
                std::iter::once(make).chain((!root).then_some(Mutation::Insert {
                    id,
                    parent: 0,
                    before: None,
                }))
            })
            .collect::<Vec<_>>();
        scene.apply_mutations(&create).unwrap();
        let published = Mutex::new(scene.clone());
        let mut edits = Vec::new();
        let mut writes = Vec::new();
        let mut reads = Vec::new();
        for n in 0..110 {
            let batch = [Mutation::Text {
                id: count,
                value: format!("edit {n}"),
            }];
            let t = Instant::now();
            scene.apply_mutations(&batch).unwrap();
            let edit = t.elapsed().as_nanos();
            let t = Instant::now();
            let previous = std::mem::replace(&mut *published.lock().unwrap(), scene.clone());
            let publication = t.elapsed().as_nanos();
            let t = Instant::now();
            let callbacks = (0..32)
                .map(|_| black_box(published.lock().unwrap().clone()))
                .collect::<Vec<_>>();
            let capture = t.elapsed().as_nanos();
            assert_eq!(previous.revision() + 1, callbacks[0].revision());
            assert_ne!(
                previous.node(count).unwrap().data,
                callbacks[31].node(count).unwrap().data
            );
            if n >= 10 {
                edits.push(edit);
                writes.push(publication);
                reads.push(capture);
            }
        }
        let stats = |mut samples: Vec<u128>| {
            samples.sort_unstable();
            [samples[49], samples[94]]
        };
        println!(
            "nodes={} p50/p95 ns: edit={:?} publish={:?} capture32={:?}",
            count + 1,
            stats(edits),
            stats(writes),
            stats(reads)
        );
    }
}
