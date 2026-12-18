"""No network access or provider credentials required."""
import os
import unittest
from unittest.mock import patch

from tools import relay


def frame(body=b"test"):
    return (relay.HOST + relay.GUEST + relay.TYPE + b"abcd" +
            b"POST /Claude HTTP/1.1\r\nHost: relay.orion\r\n"
            b"Content-Type: text/plain\r\nContent-Length: 4\r\n\r\n" + body)


class RelayTests(unittest.TestCase):
    def test_reject_truncation_and_extra_headers(self):
        for i in range(len(frame())):
            self.assertIsNone(relay.decode(frame()[:i]))
        self.assertIsNone(relay.decode(frame(b"X\r\nY")))
        self.assertIsNone(relay.decode(frame().replace(b"relay.orion", b"foo.invalid")))
        self.assertIsNone(relay.decode(frame().replace(b"POST", b"GET")))
        self.assertIsNone(relay.decode(frame() + b"extra"))
        self.assertEqual(relay.decode(frame()), (b"abcd", "Claude", "test"))

    def test_mock_and_limit(self):
        reply = relay.handle(frame(), "mock")
        self.assertEqual(reply[14:18], b"abcd")
        self.assertIn(b"Offline Claude", reply)
        self.assertTrue(relay.encode(b"abcd", "\n" + "a"*1040).endswith(b"a"*1021+b"..."))

    @patch("builtins.input", return_value="no")
    @patch("tools.relay.raw")
    def test_declined(self, raw, _):
        self.assertIn(b"declined", relay.handle(frame(), "raw"))
        raw.assert_not_called()

    @patch.dict(os.environ, {"OPENAI_API_KEY": "test-only", "CODEX_MODEL": "coding",
                             "ANTHROPIC_MODEL": "claude", "ANTHROPIC_API_KEY": "test-only"})
    @patch("tools.relay.post")
    def test_raw_adapters(self, post):
        post.return_value = {"output": [{"type": "reasoning"}, {"type": "message",
                             "content": [{"type": "output_text", "text": "ok"}]}]}
        self.assertEqual(relay.raw("Codex", "hello"), "ok")
        host, path, headers, body = post.call_args.args
        self.assertEqual((host, path), ("api.openai.com", "/v1/responses"))
        self.assertEqual(headers["Authorization"], "Bearer test-only")
        self.assertEqual(body["input"], "hello")
        self.assertFalse(body["store"])
        post.return_value = {"content": [{"type": "text", "text": "ok"}]}
        self.assertEqual(relay.raw("Claude", "hello"), "ok")
        host, path, headers, body = post.call_args.args
        self.assertEqual((host, path), ("api.anthropic.com", "/v1/messages"))
        self.assertEqual(headers["x-api-key"], "test-only")
        self.assertEqual(body["messages"], [{"role": "user", "content": "hello"}])
