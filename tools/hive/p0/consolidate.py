from apply_job import *

p = wd / "crates/cavetto-scene-mutation/tests/motion_ownership.rs"
s = json.loads((out / "late-owner-test.json").read_text())["code"]
s = (
    s[s.index("#[test]") : s.index("    let mut scene")]
    + """    let mut scene = panel();
    let mut global_track = track(2);
    global_track[1] = Value::Null;
    scene.apply_batch(&[track(2)]).unwrap();
"""
    + s[s.index('    scene.apply_batch(&[json!(["remove"') :]
)
s = (
    s[: s.index('    scene\n        .apply_batch(&[json!(["motion", 2')]
    + """    for stale in [
        json!(["motion", 2, {"op": "control_track", "track_id": "spring-w", "action": "cancel"}]),
        evict(2),
    ] {
        scene.apply_batch(&[stale]).unwrap();
        assert_eq!(scene.motion_seq(), cursor);
        assert_eq!(scene.motion_tracks()["spring-w"].0, None);
        assert!(scene.motion_events_since(cursor).unwrap().is_empty());
    }

"""
    + s[s.index('    scene\n        .apply_batch(&[json!(["motion", null') :]
)
p.write_text(p.read_text() + "\n" + s)
