
#[test]
fn a_new_transition_uses_the_current_parent_inset_after_layout_moves() {
    thread_local! {
        static TOP: std::cell::Cell<f32> = const { std::cell::Cell::new(40.) };
    }
    fn inset(view: &RuneView, cx: &mut rune::Cx<RuneView>) -> El {
        col().w_full().h_full().pt(TOP.get()).child(crate::view(view, cx).h(100.))
    }
    let (mut rt, _) = build_in(inset, (320., 140.));
    for top in [40., 16., 40.] {
        TOP.set(top);
        draw(&mut rt, 0., &[]);
        assert_eq!(rt.state.surface_origin.get(), [0., top]);
        assert_eq!(rt.state.shared.0.lock().painted_bounds[&3].y, top + 20.);
        let image = draw(&mut rt, 80., &[transition("thumb", "detail")]);
        let proxy = rt.state.motion().lock().sessions["move"].proxy.as_ref().unwrap().bounds;
        let painted = rt.elements().into_iter()
            .find(|el| el.key.as_deref().is_some_and(|key| key.starts_with(PREFIX))).unwrap();
        assert_eq!(proxy.y, top + 20.);
        assert!((painted.rect[1] - proxy.y).abs() < 1.);
        assert_eq!(pixel(&image, proxy.x.round() as usize + 6, 26), [0, 255, 0]);
        draw(&mut rt, 2000., &[]);
        assert_eq!(rt.state.drawn_live_proxies(), 0);
    }
}
