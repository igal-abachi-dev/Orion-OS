"""Loopback-only Ethernet peer for Orion. No external requests by default."""
import argparse
import http.client
import json
import os
from pathlib import Path
import socket
import tempfile

GUEST = bytes.fromhex("5254004f5332")
HOST = bytes.fromhex("020000000001")
TYPE = b"\x88\xb5"


def decode(frame):
    if not frame.startswith(HOST + GUEST + TYPE) or len(frame) > 1514:
        return None
    head, sep, body = frame[18:].partition(b"\r\n\r\n")
    if not sep or not 1 <= len(body) <= 192 or not all(32 <= c <= 126 for c in body):
        return None
    for provider in ("Claude", "Codex"):
        expected = (f"POST /{provider} HTTP/1.1\r\nHost: relay.orion\r\n"
                    f"Content-Type: text/plain\r\nContent-Length: {len(body)}")
        if head == expected.encode("ascii"):
            return frame[14:18], provider, body.decode("ascii")
    return None


def encode(seq, answer):
    clean = " ".join(answer.split()).encode("ascii", "replace")
    if len(clean) > 1024:
        clean = clean[:1021] + b"..."
    clean = bytes(c if 32 <= c <= 126 else 63 for c in clean) or b"No text returned."
    header = f"HTTP/1.1 200 OK\r\nContent-Length: {len(clean)}\r\n\r\n"
    return GUEST + HOST + TYPE + seq + header.encode("ascii") + clean


def post(host, path, headers, payload):
    # Fixed hosts, certificate validation, no redirects or automatic retries.
    conn = http.client.HTTPSConnection(host, timeout=60)
    try:
        conn.request("POST", path, json.dumps(payload).encode(),
                     {"Content-Type": "application/json", **headers})
        res = conn.getresponse()
        if res.status != 200:
            raise ValueError(f"Provider HTTP {res.status}")
        data = res.read(1_048_577)
        if len(data) > 1_048_576:
            raise ValueError("Oversize provider response")
        return json.loads(data)
    finally:
        conn.close()


def raw(provider, prompt):
    if provider == "Claude":
        res = post("api.anthropic.com", "/v1/messages",
                   {"x-api-key": os.environ["ANTHROPIC_API_KEY"], "anthropic-version": "2023-06-01"},
                   {"model": os.environ["ANTHROPIC_MODEL"], "max_tokens": 384,
                    "messages": [{"role": "user", "content": prompt}]})
        return " ".join(c["text"] for c in res["content"] if c["type"] == "text")
    res = post("api.openai.com", "/v1/responses",
               {"Authorization": "Bearer " + os.environ["OPENAI_API_KEY"]},
               {"model": os.environ["CODEX_MODEL"], "input": prompt,
                "max_output_tokens": 1024, "store": False})
    return " ".join(c["text"] for item in res["output"] if item["type"] == "message"
                    for c in item["content"] if c["type"] == "output_text")


def sdk(provider, prompt):
    if provider == "Claude":
        from anthropic import Anthropic
        with Anthropic(max_retries=0, timeout=60, base_url="https://api.anthropic.com") as client:
            res = client.messages.create(model=os.environ["ANTHROPIC_MODEL"], max_tokens=384,
                                         messages=[{"role": "user", "content": prompt}])
            return " ".join(c.text for c in res.content if c.type == "text")
    # This opt-in mode invokes a real local agent. A temporary cwd is not
    # isolation. Only use on a dedicated agent host with trusted prompts.
    from openai_codex import Codex, CodexConfig, Sandbox
    with tempfile.TemporaryDirectory(prefix="orion-agent-") as folder:
        with Codex(CodexConfig(cwd=Path(folder))) as codex:
            thread = codex.thread_start(cwd=Path(folder), sandbox=Sandbox.read_only)
            return thread.run(prompt).final_response


def handle(frame, mode):
    request = decode(frame)
    if request is None:
        return None
    seq, provider, prompt = request
    if mode == "mock":
        answer = f"[Offline {provider} demo] Received your prompt over Ethernet. You wrote: {prompt}"
    else:
        print(f"\n{provider} [{mode}]   {prompt}", flush=True)
        if mode == "sdk" and provider == "Codex":
            print("This starts a local read-only Codex agent. It may read host files.")
        if input("Approve this single request? Type yes to continue > ").strip() != "yes":
            answer = "Host declined the request."
        else:
            try:
                answer = (raw if mode == "raw" else sdk)(provider, prompt)
            except Exception as error:
                # Avoid reflecting provider errors, headers, or tokens into the VM.
                answer = f"Host request failed ({type(error).__name__}). Check configuration."
                print(answer, flush=True)
    return encode(seq, answer)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--mode", choices=["mock", "raw", "sdk"], default="mock")
    mode = parser.parse_args().mode
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        sock.bind(("127.0.0.1", 48221))
        print(f"Orion relay on loopback in {mode} mode. Ctrl+C stops it.", flush=True)
        while True:
            try:
                frame, peer = sock.recvfrom(2048)
            except ConnectionResetError:
                continue
            if peer != ("127.0.0.1", 48222):
                continue
            reply = handle(frame, mode)
            if reply:
                sock.sendto(reply, peer)


if __name__ == "__main__":
    main()
