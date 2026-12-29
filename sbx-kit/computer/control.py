#!/usr/bin/python3 -I
"""Token-authenticated desktop control endpoint for Saydo container computers."""

import argparse
import base64
import hmac
import json
import os
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

TOKEN = os.environ.get("SAYDO_COMPUTER_CONTROL_TOKEN", "")
DISPLAY = os.environ.get("DISPLAY", ":1")
WORKSPACE_ROOT = os.path.realpath(os.environ.get("SAYDO_WORKSPACE_DIR", "/home/agent/workspace"))
MAX_BODY_BYTES = 256 * 1024
MAX_UPLOAD_BYTES = 25 * 1024 * 1024
DISPLAY_LOCK = threading.Lock()
CHILD_PATH = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"

KEY_MAP = {
    "enter": "Return",
    "return": "Return",
    "esc": "Escape",
    "escape": "Escape",
    "tab": "Tab",
    "backspace": "BackSpace",
    "delete": "Delete",
    "space": "space",
    "up": "Up",
    "down": "Down",
    "left": "Left",
    "right": "Right",
    "home": "Home",
    "end": "End",
    "pageup": "Prior",
    "pagedown": "Next",
    "ctrl": "ctrl",
    "control": "ctrl",
    "alt": "alt",
    "shift": "shift",
    "super": "super",
    "meta": "super",
}


def child_env():
    env = {k: v for k, v in os.environ.items() if k != "SAYDO_COMPUTER_CONTROL_TOKEN"}
    env["PATH"] = CHILD_PATH
    env["DISPLAY"] = DISPLAY
    return env


def run(argv, timeout=15):
    return subprocess.run(
        argv,
        env=child_env(),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        timeout=timeout,
        check=True,
    )


def screen_size():
    out = run(["xdotool", "getdisplaygeometry"]).stdout.decode("utf-8", errors="replace").strip()
    parts = out.split()
    return int(parts[0]), int(parts[1])


def capture_png():
    with tempfile.NamedTemporaryFile(suffix=".png", delete=False) as tmp:
        path = tmp.name
    try:
        run(["scrot", "-o", path], timeout=15)
        with open(path, "rb") as fh:
            data = fh.read()
        w, h = screen_size()
        return {
            "ok": True,
            "mime_type": "image/png",
            "width": w,
            "height": h,
            "image_base64": base64.b64encode(data).decode("ascii"),
        }
    finally:
        if os.path.exists(path):
            os.remove(path)


def map_key(name):
    low = str(name).strip().lower()
    return KEY_MAP.get(low, str(name).strip())


def resolve_workspace_path(rel_path):
    """Resolves a relative path strictly inside WORKSPACE_ROOT, rejecting escapes."""
    os.makedirs(WORKSPACE_ROOT, exist_ok=True)
    cleaned = str(rel_path or "").replace("\\", "/").strip().lstrip("/")
    if not cleaned:
        return WORKSPACE_ROOT
    if "\x00" in cleaned:
        raise ValueError("invalid path")
    parts = [p for p in cleaned.split("/") if p not in ("", ".")]
    if any(p == ".." for p in parts):
        raise ValueError("path traversal denied")
    candidate = os.path.realpath(os.path.join(WORKSPACE_ROOT, *parts))
    if candidate != WORKSPACE_ROOT and not candidate.startswith(WORKSPACE_ROOT + os.sep):
        raise ValueError("path escapes workspace")
    return candidate


def list_workspace(rel_path):
    target = resolve_workspace_path(rel_path)
    if not os.path.isdir(target):
        raise ValueError("directory not found")
    entries = []
    for name in sorted(os.listdir(target)):
        full = os.path.join(target, name)
        # Skip symlinks that resolve outside the workspace.
        real = os.path.realpath(full)
        if real != WORKSPACE_ROOT and not real.startswith(WORKSPACE_ROOT + os.sep):
            continue
        rel = os.path.relpath(real, WORKSPACE_ROOT).replace("\\", "/")
        is_dir = os.path.isdir(real)
        size = 0 if is_dir else os.path.getsize(real)
        entries.append({"name": name, "path": rel, "is_dir": is_dir, "size": size})
    rel_dir = "" if target == WORKSPACE_ROOT else os.path.relpath(target, WORKSPACE_ROOT).replace("\\", "/")
    return {"ok": True, "path": rel_dir, "entries": entries[:500]}


def spawn_detached(argv):
    subprocess.Popen(
        argv,
        env=child_env(),
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
    )


def handle_action(payload):
    action = payload.get("action", "")
    if action in ("screenshot", "snapshot"):
        return capture_png()
    if action == "screen_info":
        w, h = screen_size()
        return {"ok": True, "width": w, "height": h, "display": DISPLAY}
    if action == "windows":
        try:
            ids = run(["xdotool", "search", "--onlyvisible", "--name", "."]).stdout.decode("utf-8", errors="replace").splitlines()
        except subprocess.CalledProcessError:
            ids = []
        items = []
        for wid in ids[:30]:
            try:
                title = run(["xdotool", "getwindowname", wid]).stdout.decode("utf-8", errors="replace").strip()
                if title:
                    items.append({"id": wid, "title": title})
            except subprocess.CalledProcessError:
                continue
        return {"ok": True, "windows": items}
    if action == "open_url":
        url = str(payload.get("url", "")).strip()
        if url and not (url.startswith("http://") or url.startswith("https://")):
            url = f"https://{url}"
        if not (url.startswith("http://") or url.startswith("https://")):
            return {"ok": False, "error": "url must start with http:// or https://"}
        spawn_detached([
            "chromium",
            "--no-sandbox",
            "--test-type",
            "--disable-dev-shm-usage",
            "--disable-gpu",
            "--no-first-run",
            "--disable-infobars",
            "--start-maximized",
            url,
        ])
        return {"ok": True, "action": action, "url": url}
    if action == "open_app":
        app = str(payload.get("app", "")).strip().lower()
        if app in ("chromium", "chrome", "browser", "edge"):
            spawn_detached([
                "chromium",
                "--no-sandbox",
                "--test-type",
                "--disable-dev-shm-usage",
                "--disable-gpu",
                "--no-first-run",
                "--disable-infobars",
                "--start-maximized",
            ])
            return {"ok": True, "action": action, "app": "chromium"}
        if app in ("xterm", "terminal", "shell", "console"):
            spawn_detached(["xterm", "-fa", "DejaVu Sans Mono", "-fs", "11", "-bg", "#09090b", "-fg", "#f4f4f5"])
            return {"ok": True, "action": action, "app": "xterm"}
        if app in ("explorer", "files", "file_manager", "file-manager", "pcmanfm", "computer"):
            os.makedirs(WORKSPACE_ROOT, exist_ok=True)
            spawn_detached(["pcmanfm", WORKSPACE_ROOT])
            return {"ok": True, "action": action, "app": "pcmanfm", "path": WORKSPACE_ROOT}
        return {"ok": False, "error": f"app `{app}` is not installed in this container (available: chromium, xterm, pcmanfm/explorer)"}
    if action == "cursor_position":
        out = run(["xdotool", "getmouselocation", "--shell"]).stdout.decode("utf-8", errors="replace")
        kv = dict(line.split("=", 1) for line in out.splitlines() if "=" in line)
        return {"ok": True, "x": int(kv.get("X", 0)), "y": int(kv.get("Y", 0))}
    if action == "move":
        if "dx" in payload or "dy" in payload:
            run(["xdotool", "mousemove_relative", "--", str(int(payload.get("dx", 0))), str(int(payload.get("dy", 0)))])
        else:
            run(["xdotool", "mousemove", str(int(payload.get("x", 0))), str(int(payload.get("y", 0)))])
        return {"ok": True, "action": action}
    if action in ("click", "double_click", "right_click"):
        if "x" in payload and "y" in payload:
            run(["xdotool", "mousemove", str(int(payload["x"])), str(int(payload["y"]))])
        btn = {"left": "1", "middle": "2", "right": "3"}.get(payload.get("button", "left"), "1")
        if action == "right_click":
            btn = "3"
        argv = ["xdotool", "click"]
        if action == "double_click":
            argv.extend(["--repeat", "2", "--delay", "80"])
        argv.append(btn)
        run(argv)
        return {"ok": True, "action": action}
    if action == "drag":
        run(["xdotool", "mousemove", str(int(payload["from_x"])), str(int(payload["from_y"]))])
        run(["xdotool", "mousedown", "1"])
        run(["xdotool", "mousemove", str(int(payload["to_x"])), str(int(payload["to_y"]))])
        run(["xdotool", "mouseup", "1"])
        return {"ok": True, "action": action}
    if action == "scroll":
        dy = int(payload.get("delta_y", 0))
        btn = "4" if dy > 0 else "5"
        for _ in range(min(abs(dy), 20)):
            run(["xdotool", "click", btn])
        return {"ok": True, "action": action}
    if action == "type_text":
        text = str(payload.get("text", ""))
        run(["xdotool", "type", "--delay", "12", "--", text], timeout=30)
        return {"ok": True, "action": action}
    if action == "key":
        run(["xdotool", "key", map_key(payload.get("key", ""))])
        return {"ok": True, "action": action}
    if action == "hotkey":
        keys = [map_key(k) for k in payload.get("keys", []) if str(k).strip()]
        if not keys:
            return {"ok": False, "error": "hotkey requires non-empty `keys`"}
        run(["xdotool", "key", "+".join(keys)])
        return {"ok": True, "action": action}
    if action == "wait":
        ms = max(50, min(int(payload.get("ms", 250)), 5000))
        time.sleep(ms / 1000.0)
        return {"ok": True, "action": action, "ms": ms}
    if action == "sequence":
        steps = payload.get("steps", [])
        if not isinstance(steps, list) or not steps:
            return {"ok": False, "error": "sequence requires non-empty `steps`"}
        results = []
        for step in steps[:16]:
            res = handle_action(step)
            results.append(res)
            if not res.get("ok"):
                return {"ok": False, "completed": len(results) - 1, "error": res.get("error")}
        return {"ok": True, "completed": len(results)}
    return {"ok": False, "error": f"unsupported action `{action}`"}


class Handler(BaseHTTPRequestHandler):
    def log_message(self, format, *args):
        return

    def send_json(self, code, payload):
        raw = json.dumps(payload).encode("utf-8")
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.end_headers()
        self.wfile.write(raw)

    def authorized(self):
        header = self.headers.get("Authorization", "")
        if not TOKEN or not header.startswith("Bearer "):
            return False
        return hmac.compare_digest(header[7:].strip(), TOKEN)

    def do_GET(self):
        parsed = urlparse(self.path)
        if parsed.path == "/health":
            self.send_json(200, {"ok": True, "display": DISPLAY})
            return
        if parsed.path == "/files":
            if not self.authorized():
                self.send_json(401, {"error": "unauthorized"})
                return
            qs = parse_qs(parsed.query)
            rel = (qs.get("path") or [""])[0]
            try:
                self.send_json(200, list_workspace(rel))
            except ValueError as exc:
                self.send_json(400, {"ok": False, "error": str(exc)})
            return
        if parsed.path == "/files/download":
            if not self.authorized():
                self.send_json(401, {"error": "unauthorized"})
                return
            qs = parse_qs(parsed.query)
            rel = (qs.get("path") or [""])[0]
            try:
                target = resolve_workspace_path(rel)
                if not os.path.isfile(target):
                    self.send_json(404, {"ok": False, "error": "file not found"})
                    return
                size = os.path.getsize(target)
                if size > MAX_UPLOAD_BYTES:
                    self.send_json(413, {"ok": False, "error": "file exceeds 25 MB limit"})
                    return
                with open(target, "rb") as fh:
                    data = fh.read()
                self.send_response(200)
                self.send_header("Content-Type", "application/octet-stream")
                self.send_header("X-Content-Type-Options", "nosniff")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)
            except ValueError as exc:
                self.send_json(400, {"ok": False, "error": str(exc)})
            return
        self.send_json(404, {"error": "not found"})

    def do_POST(self):
        parsed = urlparse(self.path)
        if parsed.path == "/files/upload":
            if not self.authorized():
                self.send_json(401, {"error": "unauthorized"})
                return
            length = int(self.headers.get("Content-Length", "0"))
            max_json = (MAX_UPLOAD_BYTES * 4 // 3) + 4096
            if length <= 0 or length > max_json:
                self.send_json(413, {"ok": False, "error": "invalid upload size (max 25 MB)"})
                return
            try:
                payload = json.loads(self.rfile.read(length).decode("utf-8"))
                target = resolve_workspace_path(payload.get("path", ""))
                if target == WORKSPACE_ROOT:
                    raise ValueError("file path is required")
                raw = base64.b64decode(str(payload.get("content_base64", "")), validate=True)
                if len(raw) > MAX_UPLOAD_BYTES:
                    self.send_json(413, {"ok": False, "error": "file exceeds 25 MB limit"})
                    return
                os.makedirs(os.path.dirname(target), exist_ok=True)
                with open(target, "wb") as fh:
                    fh.write(raw)
                rel = os.path.relpath(target, WORKSPACE_ROOT).replace("\\", "/")
                self.send_json(200, {"ok": True, "path": rel, "size": len(raw)})
            except ValueError as exc:
                self.send_json(400, {"ok": False, "error": str(exc)})
            except Exception as exc:
                self.send_json(500, {"ok": False, "error": str(exc)})
            return
        if parsed.path != "/control":
            self.send_json(404, {"error": "not found"})
            return
        if not self.authorized():
            self.send_json(401, {"error": "unauthorized"})
            return
        length = int(self.headers.get("Content-Length", "0"))
        if length <= 0 or length > MAX_BODY_BYTES:
            self.send_json(413, {"error": "invalid request body size"})
            return
        try:
            payload = json.loads(self.rfile.read(length).decode("utf-8"))
        except Exception:
            self.send_json(400, {"error": "invalid json"})
            return
        with DISPLAY_LOCK:
            try:
                result = handle_action(payload)
            except subprocess.CalledProcessError as exc:
                self.send_json(500, {"ok": False, "error": exc.stderr.decode("utf-8", errors="replace").strip() or str(exc)})
                return
            except Exception as exc:
                self.send_json(500, {"ok": False, "error": str(exc)})
                return
        self.send_json(200 if result.get("ok") else 400, result)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--host", default="0.0.0.0")
    parser.add_argument("--port", type=int, default=6081)
    args = parser.parse_args()
    if not TOKEN:
        raise SystemExit("SAYDO_COMPUTER_CONTROL_TOKEN is required")
    server = ThreadingHTTPServer((args.host, args.port), Handler)
    server.serve_forever()


if __name__ == "__main__":
    main()
