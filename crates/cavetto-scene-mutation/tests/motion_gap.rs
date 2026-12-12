use cavetto_scene_mutation::{contract::MotionOp, MotionGap, Mutation, Scene};

#[test]
fn rejected_batch_does_not_trim_and_exact_boundary_remains_replayable() {
    let update = Mutation::Motion {
        id: None,
        command: MotionOp::UpdateEnvironment {
            reduce_motion: None,
        },
    };
    let mut scene = Scene::default();
    scene.apply_mutations(&vec![update.clone(); 4096]).unwrap();
    let before = scene.clone();
    assert!(scene
        .apply_mutations(&[
            update.clone(),
            Mutation::Attribute {
                id: 8,
                key: "id".into(),
                value: None,
            }
        ])
        .is_err());
    assert_eq!(scene.motion_events_since(0).unwrap().len(), 4096);
    scene.apply_mutations(&[update]).unwrap();
    assert_eq!(
        scene.motion_events_since(1000).unwrap_err(),
        MotionGap {
            cursor: 1000,
            first_available: 2050,
            latest: 4097
        }
    );
    let events = scene.motion_events_since(2049).unwrap();
    assert_eq!(events.len(), 2048);
    assert_eq!(events[0].0, 2050);
    assert!(scene.motion_events_since(4097).unwrap().is_empty());
    assert_eq!(before.motion_events_since(4097).unwrap_err().latest, 4096);
}
