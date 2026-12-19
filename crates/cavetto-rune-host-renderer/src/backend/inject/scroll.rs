//! Scroll requests must move a live Rune viewport. A logical Scene listener
//! alone cannot prove that any pixels moved. Keep injected ownership until
//! both the new offset and any real scroll listener have been observed.
use super::{finish, node_key, Pending, RuneView, UiInputPermit};
use cavetto_scene_mutation::contract::{
    extract_public_id, parse_layout_and_visual, NodeCategory, OverflowProp,
};
use rune::Tx;
use serde_json::Value;

pub(super) struct Confirmation {
    id: u64,
    target: [f32; 2],
    remaining: u8,
}

fn viewport(pending: &Pending) -> Option<u64> {
    let mut id = pending.id?;
    loop {
        let node = pending.scene.node(id)?;
        if node
            .attrs
            .get("disabled")
            .is_some_and(|v| v == true || v == "true")
        {
            return None;
        }
        let kind = NodeCategory::from_node(&node.kind, &node.name);
        let scrollable = matches!(
            kind,
            NodeCategory::Scroll | NodeCategory::VirtualList | NodeCategory::Textarea
        ) || parse_layout_and_visual(id, None, &node.attrs, &mut Vec::new())
            .0
            .overflow
            == Some(OverflowProp::Scroll);
        if scrollable {
            if let Some(requested) = pending.job.req.target_id.as_deref() {
                if extract_public_id(&node.attrs).as_deref() != Some(requested) {
                    return None;
                }
            }
            return Some(id);
        }
        id = node.parent?;
    }
}

fn delta(pending: &Pending) -> Option<[f32; 2]> {
    let request = &pending.job.req;
    // Wheel coordinates follow Rune: negative y reveals later rows.
    // Scenario replay represents a vertical wheel step as a scalar value.
    let amount = match (request.scroll_delta, request.value.as_ref()) {
        (Some(amount), None) => amount,
        (None, Some(Value::Number(y))) => [0., y.as_f64()? as f32],
        (None, Some(value)) => serde_json::from_value(value.clone()).ok()?,
        (None, None) => [0., -40.],
        _ => return None,
    };
    (amount != [0., 0.] && amount.iter().all(|n| n.is_finite())).then_some(amount)
}

pub(super) fn begin(view: &mut RuneView, tx: &mut Tx, mut pending: Pending) {
    let Some(id) = viewport(&pending).filter(|_| pending.point.is_some()) else {
        let _ = pending.job.reply.send(Err(
            "NODE_NOT_ACTIONABLE: no matching scroll viewport".into()
        ));
        return;
    };
    let Some(delta) = delta(&pending) else {
        let _ = pending.job.reply.send(Err(
            "INVALID_ARGUMENT: expected a nonzero finite scroll delta".into(),
        ));
        return;
    };
    pending.id = Some(id);
    let key = node_key(view.generation, id);
    tx.read_scroll_offset(key.clone(), move |view: &mut RuneView, before, tx| {
        // No capture exists during this read. A competing operation may
        // have acquired it in the meantime. Do not consume its events.
        let reject = |message: &str| {
            let _ = pending.job.reply.send(Err(message.into()));
        };
        if !pending.job.permit.pending() {
            return reject(UiInputPermit::EXPIRED);
        }
        if !pending.current(view) {
            return reject("STALE_FRAME: target changed before scroll");
        }
        if view.pending.is_some() || view.injected.borrow().is_some() {
            return reject("BUSY: input still pending");
        }
        let Some(pos) = before else {
            return reject("NODE_NOT_ACTIONABLE: scroll viewport is not mounted");
        };
        let target =
            std::array::from_fn(|axis| (pos.offset[axis] - delta[axis]).clamp(0., pos.max[axis]));
        if target == pos.offset {
            return reject("NODE_NOT_ACTIONABLE: scroll would not move the viewport");
        }
        if !pending.job.permit.try_begin() {
            return reject(UiInputPermit::EXPIRED);
        }
        view.injected.replace(Some(Vec::new()));
        pending.scroll = Some(Confirmation {
            id,
            target,
            remaining: 3,
        });
        view.pending = Some(pending);
        tx.scroll_to_instant(key, target[0], target[1]);
        tx.request_poll();
    });
    tx.request_poll();
}

pub(super) fn confirm(view: &mut RuneView, tx: &mut Tx, mut pending: Pending) {
    let mut state = pending.scroll.take().expect("scroll confirmation");
    let key = node_key(view.generation, state.id);
    tx.read_scroll_offset(key, move |view: &mut RuneView, current, tx| {
        let moved = current.is_some_and(|position| position.offset == state.target);
        let listener = !pending.scene.has_listener(state.id, "scroll")
            || view.injected.borrow().as_ref().is_some_and(|batch| {
                batch.iter().any(|event| {
                    event.event_type == "scroll"
                        && event.target_node_id == state.id
                        && event.scroll_offset == Some(state.target)
                })
            });
        if moved && listener {
            return finish(view, pending, Ok(()));
        }
        if state.remaining == 0
            || current.is_none()
            || !pending.current(view)
            || pending.job.permit.expired()
        {
            return finish(view, pending, Err(UiInputPermit::UNKNOWN.into()));
        }
        state.remaining -= 1;
        pending.scroll = Some(state);
        view.pending = Some(pending);
        tx.request_poll();
    });
}
