"""Validate the negative input receipt separately from real host acceptance."""
import unittest
from importlib import import_module
from unittest.mock import Mock

from tools.e2e.foundation_references import check_unavailable_article

foundation = import_module("tools.e2e.run-foundation-cli")


class CacheCleanupTest(unittest.TestCase):
    def setUp(self):
        self.scroll = dict(requestedTarget="app-surface", routedPublicId="app-surface",
                           route="host_input", eventDispatched=True, frameChanged=True)
        self.cli = Mock(return_value={"outcome": self.scroll})
        self.query = Mock(side_effect=[{"bounds": None}, {"bounds": {"y": 304.25}}])

    def test_clipped_control_needs_a_painted_move_on_the_shell_surface(self):
        evidence = foundation.reveal_cleanup(self.cli, self.query, 424.25)
        self.cli.assert_called_once_with("act", "app-surface", "--anchor", "left", "--action", "scroll",
                                         "--value", "[0,-180]")
        self.assertEqual(evidence, {"before_y": 424.25, "after_y": 304.25})
        self.assertEqual([call.args[0] for call in self.query.call_args_list],
                         ["storage-cleanup-caches", "storage-sync-status"])

    def test_visible_control_is_not_scrolled(self):
        self.assertIsNone(foundation.reveal_cleanup(self.cli, lambda _: {"bounds": {"y": 290}}, 240))
        self.cli.assert_not_called()

    def test_wrong_viewport_or_no_painted_change_is_not_a_reveal(self):
        for key, value in (("routedPublicId", "files"), ("requestedTarget", None), ("frameChanged", False),
                           ("eventDispatched", False), ("route", "framework_invoke")):
            with self.subTest(key=key), self.assertRaises(AssertionError):
                cli = Mock(return_value={"outcome": {**self.scroll, key: value}})
                foundation.reveal_cleanup(cli, lambda _: {"bounds": None}, 424)
        self.query.side_effect = [{"bounds": None}, {"bounds": {"y": 424}}]
        with self.assertRaises(AssertionError):
            foundation.reveal_cleanup(self.cli, self.query, 424)


class UnavailableArticleTest(unittest.TestCase):
    def setUp(self):
        self.button = {"states": {"enabled": False}}
        self.node = {
            "board-title": {"name": "Article unavailable"},
            "read-unavailable": {
                "name": "Reopen the original feed in Reader to read or save this article again."
            },
            "save-as": self.button,
        }.__getitem__
        self.receipt = dict(requestedTarget="save-as", route="host_input", sceneRevision=12, eventDispatched=True,
                            routedPublicId=None, listenerInvoked=False, sceneCommitted=False)

    def test_must_deliver_real_click_to_disabled_control(self):
        send = Mock(return_value={**self.receipt, "value": "private"})
        self.assertEqual(check_unavailable_article(self.node, send), self.receipt)
        send.assert_called_once_with("save-as", self.button)
        self.button["states"]["enabled"] = True
        with self.assertRaises(AssertionError):
            check_unavailable_article(self.node, send)

    def test_reject_misdirected_missing_or_effective_click(self):
        for key, value in dict(requestedTarget="other", route="framework_invoke", eventDispatched=False,
                               routedPublicId="other", listenerInvoked=True, sceneCommitted=True).items():
            with self.subTest(key=key), self.assertRaises(AssertionError):
                check_unavailable_article(self.node, Mock(return_value={**self.receipt, key: value}))

    def test_null_does_not_prove_an_inactive_listener_or_scene(self):
        for key in ("listenerInvoked", "sceneCommitted"):
            with self.subTest(key=key), self.assertRaises(AssertionError):
                check_unavailable_article(self.node, Mock(return_value={**self.receipt, key: None}))

    def test_native_click_uses_the_painted_center_and_keeps_the_actual_receipt(self):
        self.button["bounds"] = dict(x=385.046875, y=206.25, width=81.6875, height=35.5,
                                     scaleFactor=2, coordinateSpace="window-logical")
        center = [425.890625, 224.0]
        receipt = dict(self.receipt, requestedTarget=None, resolvedPoint=center, routedNodeId=None)
        send = Mock(return_value=dict(receipt, value="private"))
        self.assertEqual(check_unavailable_article(self.node, send, by_point=True), receipt)
        send.assert_called_once_with("save-as", self.button, point=center)

    def test_native_receipt_cannot_substitute_a_blank_click_or_reach_another_node(self):
        self.button["bounds"] = dict(x=2, y=6, width=30, height=10, coordinateSpace="window-logical")
        receipt = dict(self.receipt, requestedTarget=None, resolvedPoint=[17, 11], routedNodeId=None)
        for key, value in (("resolvedPoint", [5, 5]), ("resolvedPoint", [17]), ("resolvedPoint", None),
                           ("resolvedPoint", [17, float("nan")]), ("requestedTarget", "save-as"),
                           ("routedNodeId", 42), ("routedPublicId", "other"), ("eventDispatched", False),
                           ("listenerInvoked", True), ("sceneCommitted", True), ("route", "framework_invoke")):
            with self.subTest(key=key, value=value), self.assertRaises(AssertionError):
                check_unavailable_article(self.node, Mock(return_value={**receipt, key: value}), by_point=True)

    def test_native_refuses_wrong_coordinate_space_before_any_input(self):
        self.button["bounds"] = dict(x=2, y=6, width=30, height=10, coordinateSpace="screen-physical")
        send = Mock()
        with self.assertRaises(AssertionError):
            check_unavailable_article(self.node, send, by_point=True)
        send.assert_not_called()
