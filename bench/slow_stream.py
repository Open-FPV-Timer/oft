#!/usr/bin/env python3
"""A stream client that reads slowly, or stops reading: checks what the Timer does with it.

  bench/slow_stream.py <host[:port]> [--bytes-per-s N] [--secs S] [--decimate D]

It subscribes to crossings, every seat's samples and status with a small receive buffer and
takes N bytes a second (0 = nothing at all). A Timer should close a client that takes
nothing (after a few seconds), and should send a slow one every crossing, in order, however
many samples it has to leave out. Prints what it saw; exit status 1 if a crossing was missed.
"""
import argparse, base64, json, os, re, socket, sys, time

ap = argparse.ArgumentParser()
ap.add_argument("target")
ap.add_argument("--bytes-per-s", type=int, default=3000)
ap.add_argument("--secs", type=float, default=30)
ap.add_argument("--decimate", type=int, default=1)
a = ap.parse_args()
host, _, port = a.target.partition(":")
port = int(port or 7270)

s = socket.socket()
s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 2048)
s.connect((host, port))
key = base64.b64encode(os.urandom(16)).decode()
s.sendall(f"GET /oft/v1/stream HTTP/1.1\r\nHost: {host}:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode())
buf = b""
while b"\r\n\r\n" not in buf:
    buf += s.recv(1024)
buf = buf.split(b"\r\n\r\n", 1)[1]

def send(obj):
    body = json.dumps(obj).encode()
    mask = os.urandom(4)
    head = bytes([0x81, 0x80 | len(body)]) if len(body) < 126 else bytes([0x81, 0x80 | 126]) + len(body).to_bytes(2, "big")
    s.sendall(head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(body)))

send({"type": "sub", "crossings": {}, "samples": {"seats": "all", "decimate": a.decimate}, "status": True})
seqs, kinds, closed, got = [], {}, None, 0
t0 = time.time()
s.settimeout(0.2)
while time.time() - t0 < a.secs:
    tick = time.time()
    want = a.bytes_per_s // 5
    if want:
        try:
            d = s.recv(want)
            if not d:
                closed = "closed by the Timer"
                break
            buf += d
            got += len(d)
        except socket.timeout:
            pass
        except OSError as e:
            closed = f"error: {e}"
            break
    # whole frames (the Timer's are never masked)
    while len(buf) >= 2:
        n, at = buf[1] & 0x7F, 2
        if n == 126:
            if len(buf) < 4: break
            n, at = int.from_bytes(buf[2:4], "big"), 4
        if len(buf) < at + n: break
        op, body, buf = buf[0] & 0x0F, buf[at:at + n], buf[at + n:]
        if op == 8:
            closed = f"close frame {int.from_bytes(body[:2], 'big') if len(body) >= 2 else ''} {body[2:].decode(errors='replace')}"
            break
        if op == 1:
            m = re.match(rb'\{"type":"(\w+)"', body)
            k = m.group(1).decode() if m else "?"
            kinds[k] = kinds.get(k, 0) + 1
            if k == "crossing":
                seqs.append(json.loads(body)["seq"])
    if closed: break
    time.sleep(max(0, 0.2 - (time.time() - tick)))
if not a.bytes_per_s and not closed:
    # Reading nothing: see whether the Timer has closed the connection.
    s.settimeout(3)
    try:
        while True:
            d = s.recv(65536)
            if not d:
                closed = "closed by the Timer"
                break
    except socket.timeout:
        closed = None
    except OSError as e:
        closed = f"error: {e}"
gaps = [(x, y) for x, y in zip(seqs, seqs[1:]) if y != x + 1]
print(f"slow stream at {a.bytes_per_s} B/s for {time.time() - t0:.0f} s: {got} bytes, messages {kinds}, "
      f"crossings {len(seqs)}" + (f" (seq {seqs[0]}..{seqs[-1]})" if seqs else "") + f", out of order or missed: {gaps or 'none'}; " + (closed or "still open at the end"))
sys.exit(1 if gaps else 0)
