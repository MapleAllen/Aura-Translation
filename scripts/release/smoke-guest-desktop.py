#!/usr/bin/env python3
r"""Exercise the guest flow in a built Linux application through native WebDriver.

This example runs in a disposable X11 desktop session.
  xvfb-run -a dbus-run-session -- python3 scripts/release/smoke-guest-desktop.py \
    --binary /path/to/aura-translation --artifacts /tmp/aura-guest-smoke

tauri-driver and WebKitWebDriver can be on PATH or selected by arguments. For a
real clipboard assertion, pass an installed xclip or wl-paste executable with
--clipboard-reader on a disposable display.

The default flow uses a local mock gateway. With --bundled-trial, the app
submits one synthetic sentence to the guest URL embedded in the package.
"""

from __future__ import annotations

import argparse
import base64
import contextlib
import json
import os
import re
import shutil
import socket
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


SOURCE = "After lunch, please leave the blue notebook by the window."
EDITED_SOURCE = "After lunch, please leave the blue notebook on the second shelf."
BUNDLED_SOURCE = "A small green lamp is on the desk."
RESULT = (
    "午饭后，请把蓝色笔记本放在窗边。这个句子是用于验证桌面结果区滚动和复制的测试数据。"
    "记录中的时间和地点应该保持清楚，普通文字应该易读。\n"
) * 12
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
def mock_gateway():
    received = []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            return

        def do_POST(self):  # noqa: N802 - stdlib callback
            if self.path != "/v1/trial":
                self.send_error(404)
                return
            received.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
            if len(received) == 1:
                status = 429
                response = {"code": "rate_limited", "message": "Please try again shortly."}
            else:
                status = 200
                response = {"translated_text": RESULT.strip()}
            body = json.dumps(response, ensure_ascii=False).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            if status == 429:
                self.send_header("Retry-After", "1")
            self.end_headers()
            self.wfile.write(body)

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"http://127.0.0.1:{server.server_port}/v1/trial", received
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


@contextlib.contextmanager
def application(args, profile, endpoint, log_path):
    env = dict(os.environ, AURA_TRACE="1")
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


def result_geometry(driver, scroll=False):
    return driver.script("""
        const result = document.querySelector('[data-testid=translation-output]');
        const copy = document.querySelector('[data-testid=copy-translation]');
        if (!result || !copy) return null;
        let scrollPane = result;
        while (scrollPane && (scrollPane.scrollHeight <= scrollPane.clientHeight ||
                !['auto', 'scroll'].includes(getComputedStyle(scrollPane).overflowY))) {
            scrollPane = scrollPane.parentElement;
        }
        if (scrollPane && arguments[0]) scrollPane.scrollTop = scrollPane.scrollHeight;
        const copyBox = copy.getBoundingClientRect();
        const copyHit = document.elementFromPoint(copyBox.x + copyBox.width / 2, copyBox.y + copyBox.height / 2);
        return {
            width: innerWidth,
            height: innerHeight,
            overflowX: document.documentElement.scrollWidth > innerWidth,
            resultScrolls: !!scrollPane,
            scrollTop: scrollPane?.scrollTop ?? 0,
            copyVisible: copyBox.height > 0 && copyBox.left >= 0 && copyBox.right <= innerWidth &&
                copyBox.top >= 0 && copyBox.bottom <= innerHeight && copy.contains(copyHit),
        };
    """, scroll)


def comparison_geometry(driver):
    return driver.script("""
        const comparison = document.querySelector('[data-testid=translation-comparison]');
        const [source, result] = [...comparison.children].map(pane => pane.getBoundingClientRect());
        return {
            width: innerWidth,
            height: innerHeight,
            sideBySide: source.left < result.left && source.right <= result.left + 0.5 &&
                Math.abs(source.top - result.top) < 2,
            sourceWidth: source.width,
            resultWidth: result.width,
            sourceText: comparison.querySelector('[data-testid=popup-source-panel]')?.textContent.trim(),
            resultText: comparison.querySelector('[data-testid=translation-output]')?.textContent.trim(),
        };
    """)


def set_draft(driver, source, text):
    driver.script("""
        const field = document.querySelector(arguments[0]);
        field.value = arguments[1];
        field.dispatchEvent(new Event('input', { bubbles: true }));
    """, source, text)


def copy_translation(driver, clipboard_reader, expected):
    driver.click("[data-testid=copy-translation]")
    if clipboard_reader:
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


def run_bundled_trial(driver, args):
    source = "[data-testid=translation-source-input]"
    title = "[data-testid=guest-trial-title]"
    submit = "[data-testid=guest-trial-submit]"
    wait_for(lambda: driver.shows(title) and driver.shows(source) and driver.shows(submit),
             "the bundled guest first-run screen")
    driver.settled_viewport()
    driver.screenshot(args.artifacts / "bundled-guest-first-run.png")

    set_draft(driver, source, BUNDLED_SOURCE)
    wait_for(lambda: driver.script("return document.querySelector(arguments[0])?.disabled === false;", submit),
             "the guest submit button to be enabled")
    submit_at = time.monotonic()
    driver.click(submit)

    def outcome():
        return driver.script("""
            const error = document.querySelector('[data-testid=guest-trial-error]')?.textContent.trim();
            const result = document.querySelector('[data-testid=translation-output]');
            const text = result?.getClientRects().length && result.textContent.trim();
            return error ? {error} : text ? {text} : null;
        """)

    result = wait_for(outcome, "a bundled guest response", timeout=32)
    result_ms = (time.monotonic() - submit_at) * 1000
    driver.settled_viewport()
    driver.screenshot(args.artifacts / "bundled-guest-result.png")
    if "error" in result:
        raise AssertionError(f"Bundled guest trial failed: {result['error']}")
    text = result["text"]
    if len(re.findall(r"[\u3400-\u4dbf\u4e00-\u9fff]", text)) < 2:
        raise AssertionError("Expected a Chinese translation")
    if driver.shows(source):
        raise AssertionError("The source editor should collapse after translation")
    geometry = result_geometry(driver)
    if not geometry or geometry["overflowX"] or not geometry["copyVisible"]:
        raise AssertionError(f"Copy is outside the compact result viewport: {geometry}")
    copy_translation(driver, args.clipboard_reader, text)
    if not args.clipboard_reader:
        wait_for(lambda: driver.script("""
            return document.querySelector('[data-testid=copy-translation]')?.textContent.trim() === '已复制';
        """), "confirmation that the result was copied")
    print(json.dumps({"bundled_trial_submit_to_result_ms": round(result_ms, 1),
                      "app_binary_bytes": args.binary.stat().st_size, **geometry}), flush=True)


def run_guest_flow(driver, args, received):
    source = "[data-testid=translation-source-input]"
    title = "[data-testid=guest-trial-title]"
    submit = "[data-testid=guest-trial-submit]"
    error = "[data-testid=guest-trial-error]"
    wait_for(lambda: driver.shows(title) and driver.shows(source), "editable guest trial")
    def editor_focused():
        return driver.script(
            "return document.activeElement === document.querySelector(arguments[0]);", source
        )

    def draft():
        return driver.script("return document.querySelector(arguments[0]).value;", source)

    wait_for(editor_focused, "editor focus")
    assert draft().strip(), "The first guest window should offer a sample"
    assert driver.script("""
        const field = document.querySelector(arguments[0]);
        return document.getElementById(field.getAttribute('aria-describedby'))?.textContent.includes('发送');
    """, source), "The editor should explain where its text is sent"
    driver.settled_viewport()
    assert received == [], "The trial sent text before any explicit user action"
    driver.screenshot(args.artifacts / "guest-first-run.png")
    provider_action = driver.script("""
        const button = [...document.querySelectorAll('button')]
            .find(candidate => candidate.textContent.trim() === '使用自己的翻译服务');
        if (!button) return null;
        const {left, right, top, bottom, width, height} = button.getBoundingClientRect();
        const hit = document.elementFromPoint(left + width / 2, top + height / 2);
        return {left, right, top, bottom, viewport: [innerWidth, innerHeight],
            visible: width > 0 && height > 0 && left >= 0 && top >= 0 &&
                right <= innerWidth && bottom <= innerHeight && button.contains(hit)};
    """)
    assert provider_action and provider_action["visible"], provider_action

    set_draft(driver, source, "😀" * 501)
    wait_for(lambda: driver.script("return document.querySelector(arguments[0]).disabled;", submit),
             "an over-limit trial to disable submission")
    driver.ctrl_enter()
    set_draft(driver, source, SOURCE)
    assert received == [], "Editing the draft unexpectedly sent text"
    driver.click(submit)
    wait_for(lambda: driver.shows(error), "rate-limit feedback")
    assert draft() == SOURCE, "The failed submission lost the source text"
    assert len(received) == 1, "The gateway request retried without a user action"
    driver.settled_viewport()
    driver.screenshot(args.artifacts / "guest-retry.png")

    wait_for(lambda: not driver.script(
        "return document.querySelector(arguments[0]).disabled;", submit
    ), "submit to become available again")
    driver.click(source)
    submit_at = time.monotonic()
    driver.ctrl_enter()
    wait_for(lambda: driver.shows("[data-testid=translation-output]"), "successful result")
    result_ms = (time.monotonic() - submit_at) * 1000
    assert received == [{"text": SOURCE, "source_lang": "auto", "target_lang": "Chinese"}] * 2, received
    assert not driver.shows(source), "The source editor should collapse after translation"
    assert driver.script(
        "return document.querySelector('[data-testid=translation-output]').textContent.trim();"
    ) == RESULT.strip()

    driver.settled_viewport()
    geometry = result_geometry(driver)
    assert geometry and not geometry["overflowX"] and geometry["copyVisible"], geometry
    assert geometry["resultScrolls"], "A long result should have an independent scroll area"
    driver.screenshot(args.artifacts / "guest-compact-result.png")
    wait_for(lambda: driver.script("""
        return document.activeElement?.hasAttribute('data-translation-result-focus');
    """), "keyboard focus to move to the compact translation")
    driver.page_down()
    wait_for(lambda: result_geometry(driver)["scrollTop"] > 0, "Page Down to scroll the compact translation")
    assert result_geometry(driver)["copyVisible"], "Keyboard scrolling hid the copy action"

    copy_translation(driver, args.clipboard_reader, RESULT.strip())

    toggle = "[data-testid=source-toggle-button]"
    comparison = "[data-testid=translation-comparison]"

    def comparison_control(state, label):
        return driver.script("""
            const button = document.querySelector(arguments[0]);
            return button?.getAttribute('aria-expanded') === arguments[1] &&
                button.textContent.trim() === arguments[2];
        """, toggle, state, label)

    def open_comparison():
        assert comparison_control("false", "展开对照"), "The compact result should offer comparison"
        driver.click(toggle)
        wait_for(lambda: driver.shows(comparison) and driver.script("return innerWidth;") > geometry["width"],
                 "the native comparison window to widen")
        driver.settled_viewport()
        assert comparison_control("true", "收起对照"), "The wide view should offer collapse"

    open_comparison()
    wide = comparison_geometry(driver)
    assert wide["sideBySide"] and wide["sourceText"] == SOURCE and wide["resultText"] == RESULT.strip(), wide
    assert result_geometry(driver)["copyVisible"], "Copy is outside the wide result footer"
    driver.screenshot(args.artifacts / "guest-comparison.png")
    scrolled_wide = result_geometry(driver, scroll=True)
    assert scrolled_wide["scrollTop"] > 0 and scrolled_wide["copyVisible"], scrolled_wide

    edit_source = "//section[@aria-label='原文']//button[normalize-space(.)='编辑原文']"
    driver.click(edit_source, using="xpath")
    wait_for(lambda: driver.shows(source) and editor_focused(), "source editor in the comparison to gain focus")
    assert draft() == SOURCE, "The source pane did not open the submitted text"
    set_draft(driver, source, EDITED_SOURCE)
    assert result_geometry(driver)["copyVisible"], "Source editing displaced the copy action"
    driver.screenshot(args.artifacts / "guest-comparison-editing.png")

    driver.click(toggle)
    wait_for(lambda: not driver.shows(comparison) and driver.script("return innerWidth;") == geometry["width"],
             "the native window to return to its compact width")
    driver.settled_viewport()
    assert not driver.shows(source) and result_geometry(driver)["copyVisible"]
    driver.screenshot(args.artifacts / "guest-recollapsed.png")

    open_comparison()
    if not driver.shows(source):
        driver.click(edit_source, using="xpath")
    wait_for(lambda: driver.shows(source), "the comparison source editor to reopen")
    assert (draft() == EDITED_SOURCE and comparison_geometry(driver)["resultText"] == RESULT.strip()), (
        "Collapsing the comparison lost the unsent source edit or translated result"
    )
    assert len(received) == 2, "Comparison or source editing automatically sent text"

    print(json.dumps({"sampled_guest_retry_to_result_ms": round(result_ms, 1),
                      "first_run_provider_action": provider_action,
                      "comparison_viewport": [wide["width"], wide["height"]],
                      "app_binary_bytes": args.binary.stat().st_size, **geometry}), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--artifacts", type=Path, required=True)
    parser.add_argument("--tauri-driver", default="tauri-driver")
    parser.add_argument("--native-driver", default="WebKitWebDriver")
    parser.add_argument("--clipboard-reader")
    parser.add_argument("--bundled-trial", action="store_true", help=(
        "send one synthetic English sentence to the guest URL embedded in the package "
        "and verify the Chinese result"
    ))
    args = parser.parse_args()
    if not args.binary.is_file():
        parser.error("pass the executable from a packaged build with --binary")
    native_driver = shutil.which(args.native_driver)
    if native_driver is None:
        parser.error(f"cannot find native WebDriver executable {args.native_driver!r}")
    args.native_driver = str(Path(native_driver).absolute())
    args.artifacts.mkdir(parents=True, exist_ok=True)
    app_log = args.artifacts / "desktop.log"
    gateway = contextlib.nullcontext((None, None)) if args.bundled_trial else mock_gateway()
    with tempfile.TemporaryDirectory(prefix="aura-guest-desktop-") as profile, gateway as fixture:
        endpoint, received = fixture
        with application(args, Path(profile), endpoint, app_log) as driver:
            if args.bundled_trial:
                run_bundled_trial(driver, args)
            else:
                run_guest_flow(driver, args, received)
    for line in app_log.read_text().splitlines():
        if "[aura][trace] " in line:
            print(line)
    print(f"Guest desktop smoke passed. See {args.artifacts} for screenshots and logs.")


if __name__ == "__main__":
    main()
