"""Shared native WebDriver, app lifecycle and clipboard helpers for Linux smokes."""

from __future__ import annotations

import base64
import contextlib
import json
import os
import socket
import subprocess
import time
import urllib.error
import urllib.request
from pathlib import Path


ELEMENT_KEY = "element-6066-11e4-a52e-4f735466cecf"
HTTP = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def wait_for(probe, description, timeout=12):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if observed := probe():
            return observed
        time.sleep(0.08)
    raise AssertionError(f"Timed out waiting for {description}")


def request(port, method, path, payload=None, timeout=8):
    body = None if payload is None else json.dumps(payload).encode()
    message = urllib.request.Request(
        f"http://127.0.0.1:{port}{path}",
        data=body,
        headers={"Content-Type": "application/json"},
        method=method,
    )
    try:
        with HTTP.open(message, timeout=timeout) as reply:
            return json.load(reply)["value"]
    except urllib.error.HTTPError as error:
        raise RuntimeError(f"{method} {path}: {error.read().decode()}") from error


def driver_ports():
    with socket.socket() as first, socket.socket() as second:
        first.bind(("127.0.0.1", 0))
        second.bind(("127.0.0.1", 0))
        return first.getsockname()[1], second.getsockname()[1]


class Driver:
    def __init__(self, port, session):
        self.port = port
        self.route = "/session/" + session

    def call(self, method, path, payload=None):
        return request(self.port, method, self.route + path, payload)

    def script(self, source, *args):
        return self.call("POST", "/execute/sync", {"script": source, "args": args})

    def shows(self, selector):
        return self.script(
            "return Boolean(document.querySelector(arguments[0])?.getClientRects().length);",
            selector,
        )

    def click(self, selector, using="css selector"):
        element = self.call("POST", "/element", {"using": using, "value": selector})
        self.call("POST", f"/element/{element[ELEMENT_KEY]}/click", {})

    def type_text(self, selector, text):
        element = self.call("POST", "/element", {"using": "css selector", "value": selector})
        self.call("POST", f"/element/{element[ELEMENT_KEY]}/value", {"text": text})

    def ctrl_enter(self):
        self.call("POST", "/actions", {"actions": [{
            "type": "key", "id": "keyboard", "actions": [
                {"type": "keyDown", "value": "\ue009"},
                {"type": "keyDown", "value": "\ue007"},
                {"type": "keyUp", "value": "\ue007"},
                {"type": "keyUp", "value": "\ue009"},
            ],
        }]})

    def page_down(self):
        self.call("POST", "/actions", {"actions": [{
            "type": "key", "id": "keyboard", "actions": [
                {"type": "keyDown", "value": "\ue00f"},
                {"type": "keyUp", "value": "\ue00f"},
            ],
        }]})

    def screenshot(self, destination):
        destination.write_bytes(base64.b64decode(self.call("GET", "/screenshot")))

    def settled_viewport(self):
        previous = None
        changed_at = time.monotonic()

        def stable_geometry():
            nonlocal previous, changed_at
            geometry = self.script("""
                const frame = document.querySelector('[data-translation-frame]')?.getBoundingClientRect();
                return [innerWidth, innerHeight, frame?.width, frame?.height];
            """)
            if geometry != previous:
                previous, changed_at = geometry, time.monotonic()
            if time.monotonic() - changed_at >= 0.6:
                return geometry
            return None

        return wait_for(stable_geometry, "the native window to settle")


@contextlib.contextmanager
def application(args, profile, endpoint, log_path, *, env_overrides=None):
    env = dict(os.environ, AURA_TRACE="1")
    env.update(env_overrides or {})
    env.pop("AURA_GUEST_TRIAL_URL", None)
    env.pop("AURA_GUEST_TRIAL_URL_OVERRIDE", None)
    if endpoint is not None:
        env["AURA_GUEST_TRIAL_URL_OVERRIDE"] = endpoint
    for name in ("config", "data", "cache", "state"):
        directory = profile / name
        directory.mkdir()
        env[f"XDG_{name.upper()}_HOME"] = str(directory)
    driver_port, native_port = driver_ports()
    command = [
        args.tauri_driver, "--port", str(driver_port), "--native-port", str(native_port),
        "--native-driver", args.native_driver,
    ]
    with log_path.open("w") as log:
        proc = subprocess.Popen(command, env=env, stdout=log, stderr=subprocess.STDOUT)
        driver = None
        try:
            def accepts_sessions():
                if proc.poll() is not None:
                    raise RuntimeError(f"tauri-driver exited. See {log_path}")
                try:
                    return request(driver_port, "GET", "/status", timeout=0.5)
                except OSError:
                    return None

            wait_for(accepts_sessions, "tauri-driver")
            response = request(driver_port, "POST", "/session", {
                "capabilities": {"alwaysMatch": {
                    "tauri:options": {"application": str(args.binary.resolve()), "args": []},
                }},
            }, timeout=24)
            driver = Driver(driver_port, response["sessionId"])
            yield driver
        finally:
            if driver is not None:
                with contextlib.suppress(RuntimeError, OSError):
                    driver.call("DELETE", "")
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()


def set_draft(driver, source, text):
    driver.script("""
        const field = document.querySelector(arguments[0]);
        field.value = arguments[1];
        field.dispatchEvent(new Event('input', { bubbles: true }));
    """, source, text)


def copy_translation(driver, clipboard_reader, expected):
    driver.click("[data-testid=copy-translation]")
    if clipboard_reader:
        wait_for_clipboard(clipboard_reader, expected)


def wait_for_clipboard(clipboard_reader, expected):
    command = [clipboard_reader, "-n"] if Path(clipboard_reader).name == "wl-paste" else [
        clipboard_reader, "-selection", "clipboard", "-out",
    ]

    def clipboard_has_result():
        try:
            contents = subprocess.check_output(command, text=True, timeout=3, stderr=subprocess.DEVNULL)
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
            return False
        return contents == expected

    wait_for(clipboard_has_result, "native clipboard to contain the translated result")
