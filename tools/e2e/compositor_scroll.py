"""Relate X11 UI Kit scroll receipts to the actual painted viewport and pixels."""

from effect_pixels import EffectSamples, check_effect_pixels, validate_effect_stats
from uikit_viewport import check_bounds, uikit_frame

BLUR = "content-blur-auto"
STAGE = "transform-stage"
BLEND = "blend-stage"
REFERENCE = "crisp-sibling"
VISIBLE = (STAGE, "backdrop-stage", "opacity-group")


def read_scroll_view(query, revision):
    """A clipped node still has exactly one match, with no painted bounds."""
    view = {}
    for key in ("viewport", BLUR, REFERENCE, BLEND, *VISIBLE):
        identifier = "showcase-scroll-body" if key == "viewport" else "compositor-" + key
        data = query(identifier)
        assert data["boundsConsistent"] is True and data["truncated"] is False, key
        for field in ("sceneRevision", "renderedSceneRevision"):
            assert type(data[field]) is int and data[field] == revision, key
        rows = data["matches"]
        assert type(data["totalMatches"]) is int and data["totalMatches"] == len(rows) == 1, key
        assert rows[0]["id"] == identifier, key
        bounds = rows[0].get("bounds")
        if bounds is not None:
            check_bounds(identifier, bounds)
            assert bounds["coordinateSpace"] == "window-logical", key
            assert type(bounds["scaleFactor"]) in (int, float) and bounds["scaleFactor"] == 1, key
        view[key] = bounds
    return view


def check_scroll_receipt(data, previous, stats):
    """Bind the single public action to a paint newer than the preceding observation."""
    outcome = data["outcome"]
    receipt = data["receipt"]
    assert receipt["overall_ok"] is True and outcome["eventDispatched"] is True
    assert outcome["requestedTarget"] == outcome["routedPublicId"] == "showcase-scroll-body"
    assert outcome["sceneRevision"] == data["sceneRevision"] == stats["revision"]
    assert outcome["frameChanged"] is True and outcome["frameId"] == data["frameId"]
    for name in ("LayoutComplete", "FrameComplete"):
        stage = receipt["stages"][name]
        evidence = {field: stage[field] for field in ("status", "scene_revision", "frame_id")}
        frame = uikit_frame(dict(outcome, frameReceipt=evidence), "frame-", legacy=False)
        assert previous["drawn_frames"] < frame <= stats["drawn_frames"], "unconfirmed scroll frame"
    return data["frameId"]


def _inside(box, viewport):
    assert box and viewport, "missing visible bounds"
    for axis, size in (("x", "width"), ("y", "height")):
        assert viewport[axis] <= box[axis] and box[axis] + box[size] <= viewport[axis] + viewport[size], box


def _blend_samples(image, view):
    """Two untouched fields and the interiors of Multiply and Screen, away from labels."""
    pixels = EffectSamples(image, view)
    samples = {}
    for name, offset, expected in (
        ("green", -100, (128, 255, 0)), ("multiply", -55, (64, 128, 0)),
        ("purple", 100, (128, 0, 128)), ("screen", 55, (192, 128, 128)),
    ):
        value = pixels.sample(BLEND, offset)
        assert max(abs(a - b) for a, b in zip(value, expected)) <= 2, (name, value)
        samples[name] = value
    return samples


def check_scroll_frame(start, view, previous, stats, requested, image, *, returning):
    """Only a fully clipped outbound GPU layer is allowed to have no blur draws."""
    if not __debug__:
        raise RuntimeError("Python optimizations disable the frame assertions")
    for name in ("generation", "revision", "drawn_frames"):
        value = stats[name]
        assert type(value) is int and value > 0, name
        assert (value > previous[name] if name == "drawn_frames" else value == previous[name]), name
    viewport = start["viewport"]
    assert viewport and view["viewport"] == viewport, "viewport changed"
    for name in (*VISIBLE, BLUR, REFERENCE):
        _inside(start[name], viewport)
    for name in VISIBLE:
        _inside(view[name], viewport)
    dy = view[STAGE]["y"] - start[STAGE]["y"]
    for name in VISIBLE:
        assert view[name] == dict(start[name], y=start[name]["y"] + dy), name
    renderer = stats["render_path"]["renderer"]
    clipped = False
    if returning:
        assert abs(dy) < 1, dy
        assert view[BLEND] is None and start[BLEND] is None, BLEND
        for name in (BLUR, REFERENCE):
            assert view[name] == dict(start[name], y=start[name]["y"] + dy), name
        samples = check_effect_pixels(image, view)
    else:
        assert dy < 0 and start[BLEND] is None, dy
        for name in (BLUR, REFERENCE):
            box = start[name]
            assert box["y"] + box["height"] + dy <= viewport["y"] and view[name] is None, name
        _inside(view[BLEND], viewport)
        assert (view[BLEND]["width"], view[BLEND]["height"]) == (220, 62), view[BLEND]
        # Undo the common translation. A missing initial box is consistent
        # only if the entire blend layer started below the viewport.
        assert view[BLEND]["y"] - dy >= viewport["y"] + viewport["height"], BLEND
        # The CPU path processes the attached blur even outside the viewport.
        # Only GPU culling changes the draw count. CPU has no blend guarantee.
        clipped = renderer == "gpu"
        samples = _blend_samples(image, view) if clipped else {}
    validate_effect_stats(stats, renderer if requested == "auto" else requested, content_clipped=clipped)
    return {"gpu_blur_culled": clipped, "translation_y": dy, "samples": samples}
