"""Validate the negative input receipt separately from real host acceptance."""
import unittest
from unittest.mock import Mock

from tools.e2e.foundation_references import check_unavailable_article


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
