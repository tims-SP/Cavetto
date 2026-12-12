//! Verify both the real GPUI prepaint hitboxes and the Host's geometry query.
#![cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]

use cavetto_gpui_host_renderer::{render_scene_tree, HostStateTable};
use cavetto_scene_mutation::Scene;
use gpui::{point, prelude::*, px, Context, Modifiers, TestAppContext, TestDispatcher, Window};
use serde_json::json;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone)]
struct Fixture {
    scene: Rc<RefCell<Scene>>,
    host: Rc<RefCell<HostStateTable>>,
    events: Rc<RefCell<Vec<u64>>>,
}

impl Render for Fixture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let events = self.events.clone();
        render_scene_tree(
            &self.scene.borrow(),
            self.host.clone(),
            "clip".into(),
            Rc::new(move |chain| {
                events
                    .borrow_mut()
                    .extend(chain.iter().map(|e| e.target_node_id))
            }),
            window,
            cx,
        )
    }
}

#[test]
fn nested_clips_follow_their_own_transforms_during_layout_changes() {
    let root = Fixture {
        scene: Default::default(),
        host: Rc::new(RefCell::new(HostStateTable::new())),
        events: Default::default(),
    };
    root.scene
        .borrow_mut()
        .apply_batch(
            json!([
                ["create",1,"fragment","",""],
                ["create",2,"element","panel",""],
                ["insert",1,2,null],
                ["attr",2,"width",300],["attr",2,"height",200],
                ["create",3,"element","panel",""],["insert",2,3,null],
                ["attr",3,"position","absolute"],["attr",3,"top",16],["attr",3,"left",64],
                ["attr",3,"width",120],["attr",3,"height",104],
                ["attr",3,"overflow","hidden"],["attr",3,"transform2d",{"translateX":10}],
                ["create",4,"element","panel",""],["insert",3,4,null],
                ["attr",4,"position","absolute"],["attr",4,"left",0],["attr",4,"top",12],
                ["attr",4,"width",128],["attr",4,"height",80],
                ["attr",4,"transform2d",{"translateX":32}],
                ["attr",4,"contentBlur",6],["attr",4,"blendMode","multiply"],
                ["event",4,"click",true]
            ])
            .as_array()
            .unwrap(),
        )
        .unwrap();
    let mut app = TestAppContext::build(TestDispatcher::new(0), None);
    let (_, win) = app.add_window_view(|_, _| root.clone());
    let mut check = |x: f32, expected: u64| {
        win.refresh().unwrap();
        assert_eq!(
            root.host.borrow().hit_test_node([x, 65.]),
            Some(expected),
            "Host hit at {x}"
        );
        root.events.borrow_mut().clear();
        win.simulate_click(point(px(x), px(65.)), Modifiers::none());
        let target = if expected == 4 { vec![4] } else { vec![] };
        assert_eq!(*root.events.borrow(), target, "GPUI click at {x}");
    };
    // Parent x in [74,194), child x in [106,234).
    check(90., 3);
    check(125., 4);
    check(190., 4);
    check(203., 2);
    // Move the untransformed child completely outside the parent's mask,
    // then translate it back into view. The old clip must not mask this hit.
    root.scene
        .borrow_mut()
        .apply_batch(&[
            json!(["attr", 3, "width", 100]),
            json!(["attr", 4, "left", 120]),
            json!(["attr",4,"transform2d",{"translateX":-80}]),
        ])
        .unwrap();
    check(90., 3);
    check(125., 4);
    check(165., 4);
    check(190., 2);
}
