"""A stand-in for the Anthropic and OpenAI APIs, used by the end-to-end tests.

It plays a short scripted agent and, more importantly, checks every request the
way the real services would: headers, roles, tool results that answer every tool
call, and a history that is only ever appended to. Violations get a 400 and make
the test run fail.

    python tests/mock_llm.py [port]
"""
import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

seen = {}  # first user text -> previous list of messages


def fail(msg):
    print("MOCK: BAD REQUEST:", msg, flush=True)
    return msg


def check_claude(h, b):
    if h.get("x-api-key") != "test-key":
        return 401, "invalid x-api-key"
    if h.get("anthropic-version") != "2026-10-21":
        return 400, fail("anthropic-version")
    for k in ("model", "max_tokens", "messages"):
        if k not in b:
            return 400, fail("missing " + k)
    if b.get("thinking", {}).get("type") == "disabled" or "temperature" in b:
        return 400, fail("parameter rejected by this model")
    open_calls = []
    for i, m in enumerate(b["messages"]):
        want = "user" if i % 2 == 0 else "assistant"
        if m["role"] != want or not m["content"]:
            return 400, fail(f"messages.{i}: expected a non-empty {want} message")
        results = [c["tool_use_id"] for c in m["content"] if c["type"] == "tool_result"]
        if sorted(results) != sorted(open_calls):
            return 400, fail(f"messages.{i}: tool_use {open_calls} answered by {results}")
        open_calls = [c["id"] for c in m["content"] if c["type"] == "tool_use"]
        for c in m["content"]:
            if c["type"] == "thinking" and c.get("signature") != "sig-" + c["thinking"][:8]:
                return 400, fail(f"messages.{i}: thinking block was modified")
    return check_append_only(b["messages"], b["system"])


def check_codex(h, b):
    if h.get("authorization") != "Bearer test-key":
        return 401, "Incorrect API key provided"
    calls = [i["call_id"] for i in b["input"] if i.get("type") == "function_call"]
    outs = [i["call_id"] for i in b["input"] if i.get("type") == "function_call_output"]
    if calls != outs:
        return 400, fail(f"function calls {calls} answered by {outs}")
    if b.get("store") is not False:
        return 400, fail("store must be false")
    return check_append_only(b["input"], b["instructions"])


def check_append_only(items, system):
    key = json.dumps(items[0]) + system
    old = seen.get(key, [])
    if items[: len(old)] != old:
        return 400, fail("history was edited, not appended to")
    seen[key] = items
    return 200, None


def plan(text, results):
    """What the pretend model does: (thought, text, [(tool, input)])."""
    n = len(results)
    if "to-do" in text.lower() or "todo" in text.lower():
        if n == 0:
            return "Checking what is already there.", "I'll look at your files first.", [("list_files", {"path": "/"})]
        if n == 1:
            c = "# Today\n- Boot Orion\n- Say \"hello\" to Claude\n- Ship it \u2713\n"
            return None, "", [("write_file", {"path": "/todo.txt", "content": c})]
        ok = "Wrote" in results[-1]
        return None, "Done. **todo.txt** now has three items:\n\n- Boot Orion\n- Say hello\n- Ship it\n" if ok else "Understood, I left your files alone.", []
    if "running" in text.lower():
        if n == 0:
            return "I should look at the system.", "", [("system_info", {}), ("run_command", {"command": "ps | head 5"})]
        return None, f"I received {n} results. The busiest processes are listed by `ps`, for example **windowd**, the compositor.", []
    return "A simple question.", "A **capability** is an unforgeable token that names a resource *and* grants the right to use it.\n\n1. Programs start with none.\n2. They get exactly what they need.\n\n```\nmint(handle, rights) -> weaker handle\n```\n", []


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def error(self, code, msg):
        body = json.dumps({"type": "error", "error": {"type": "error", "message": msg}}).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def sse(self, ev):
        d = f"event: {ev['type']}\ndata: {json.dumps(ev)}\n\n".encode()
        # Split oddly on purpose: chunk borders never match event borders.
        for part in (d[:7], d[7:]):
            self.wfile.write(b"%x\r\n%s\r\n" % (len(part), part))
        self.wfile.flush()

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        headers = {k.lower(): v for k, v in self.headers.items()}
        claude = self.path == "/v1/messages"
        code, msg = (check_claude if claude else check_codex)(headers, body)
        print(f"MOCK: {self.path} {body.get('model')} -> {code}", flush=True)
        if code != 200:
            return self.error(code, msg)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Transfer-Encoding", "chunked")
        self.end_headers()
        (self.claude if claude else self.codex)(body)
        self.wfile.write(b"0\r\n\r\n")

    def claude(self, b):
        turn = max(i for i, m in enumerate(b["messages"]) if any(c["type"] == "text" for c in m["content"]) and m["role"] == "user")
        text = [c["text"] for c in b["messages"][turn]["content"] if c["type"] == "text"][-1]
        results = [c["content"] for m in b["messages"][turn:] for c in m["content"] if c["type"] == "tool_result"]
        thought, say, calls = plan(text, results)
        self.sse({"type": "message_start", "message": {"id": "msg_1", "usage": {"input_tokens": 900 + 40 * len(results)}}})
        i = 0
        if thought:
            self.sse({"type": "content_block_start", "index": i, "content_block": {"type": "thinking", "thinking": "", "signature": ""}})
            self.sse({"type": "content_block_delta", "index": i, "delta": {"type": "thinking_delta", "thinking": thought}})
            self.sse({"type": "content_block_delta", "index": i, "delta": {"type": "signature_delta", "signature": "sig-" + thought[:8]}})
            self.sse({"type": "content_block_stop", "index": i})
            i += 1
        self.sse({"type": "ping"})
        if say:
            self.sse({"type": "content_block_start", "index": i, "content_block": {"type": "text", "text": ""}})
            for w in say.split(" "):
                self.sse({"type": "content_block_delta", "index": i, "delta": {"type": "text_delta", "text": w + " "}})
            self.sse({"type": "content_block_stop", "index": i})
            i += 1
        for n, (tool, arg) in enumerate(calls):
            j = json.dumps(arg)
            self.sse({"type": "content_block_start", "index": i, "content_block": {"type": "tool_use", "id": f"toolu_{len(results)}_{n}", "name": tool, "input": {}}})
            for k in range(0, len(j), 9):
                self.sse({"type": "content_block_delta", "index": i, "delta": {"type": "input_json_delta", "partial_json": j[k : k + 9]}})
            self.sse({"type": "content_block_stop", "index": i})
            i += 1
        self.sse({"type": "message_delta", "delta": {"stop_reason": "tool_use" if calls else "end_turn"}, "usage": {"output_tokens": 57}})
        self.sse({"type": "message_stop"})

    def codex(self, b):
        users = [i for i, m in enumerate(b["input"]) if m.get("role") == "user"]
        text = b["input"][users[-1]]["content"][0]["text"]
        results = [i["output"] for i in b["input"][users[-1]:] if i.get("type") == "function_call_output"]
        thought, say, calls = plan(text, results)
        if thought:
            self.sse({"type": "response.reasoning_summary_text.delta", "delta": thought})
            self.sse({"type": "response.output_item.done", "item": {"id": "rs_1", "type": "reasoning", "summary": [], "encrypted_content": "xyz"}})
        if say:
            for w in say.split(" "):
                self.sse({"type": "response.output_text.delta", "delta": w + " "})
            self.sse({"type": "response.output_item.done", "item": {"type": "message", "content": [{"type": "output_text", "text": say}]}})
        for n, (tool, arg) in enumerate(calls):
            self.sse({"type": "response.output_item.done", "item": {"type": "function_call", "id": "fc_1", "call_id": f"call_{len(results)}_{n}", "name": tool, "arguments": json.dumps(arg)}})
        self.sse({"type": "response.completed", "response": {"usage": {"input_tokens": 700, "output_tokens": 44}}})


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8181
    print(f"MOCK: listening on 127.0.0.1:{port}", flush=True)
    ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
