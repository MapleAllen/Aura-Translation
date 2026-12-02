#!/usr/bin/env python3
r"""Verify a packaged Linux application with a local Ollama-compatible test server.

Use a guest-disabled build, a disposable desktop session, and the executable
from the .deb. The runner creates a clean profile and uses no provider keys.

  GDK_BACKEND=x11 XDG_SESSION_TYPE=x11 dbus-run-session -- xvfb-run -a \
    python3 scripts/release/smoke-personal-desktop.py --binary /path/to/aura-translation \
    --artifacts /tmp/aura-personal-smoke --clipboard-reader xclip

In a disposable Wayland session, use --clipboard-reader wl-paste. This requires
wtype on PATH and a compositor that supports the virtual keyboard protocol.
"""

from __future__ import annotations

import argparse
import contextlib
import json
import shutil
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from desktop_smoke import application, set_draft, wait_for, wait_for_clipboard


PROVIDER = ".provider-fields select"
MODEL_FIELD = '.provider-fields input[list="provider-models"]'
ADDRESS_FIELD = '.provider-fields input[type="url"]'
TRIAL_BUTTON = "[data-testid=onboarding-trial-button]"
TRIAL_SUCCESS = "[data-testid=onboarding-success]"
SOURCE_FIELD = "[data-testid=translation-source-input]"
OUTPUT = "[data-testid=translation-output]"
COPY = "[data-testid=copy-translation]"
MODEL = "fixture-installed:7b"
SAMPLE_SOURCE = "Hello, world!"
SAMPLE_RESULT = "你好，世界！"
SOURCE = "The first train leaves just after sunrise."
RESULT = "第一班列车在日出后不久发车。"
REPLIES = {SAMPLE_SOURCE: SAMPLE_RESULT, SOURCE: RESULT}
COMPLETIONS_PATH = "/v1/chat/completions"


@contextlib.contextmanager
def mock_provider():
    received = []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_args):
            pass

        def do_POST(self):  # noqa: N802 - stdlib callback
            payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            source, = (item["content"] for item in payload["messages"] if item["role"] == "user")
            record = {
                "path": self.path, "source": source, "model": payload["model"],
                "stream": payload.get("stream"), "authorization": "Authorization" in self.headers,
            }
            received.append(record)
            if record != expected_request(source) or source not in REPLIES:
                self.send_error(400, "Unexpected fixture request")
                return

            frames = [
                {"choices": [{"delta": {"content": REPLIES[source]}}]},
                {"choices": [{"delta": {}, "finish_reason": "stop"}]},
            ]
            body = ("".join(f"data: {json.dumps(frame, ensure_ascii=False)}\n\n" for frame in frames)
                    + "data: [DONE]\n\n").encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield f"http://127.0.0.1:{server.server_port}/v1", received
    finally:
        server.shutdown()
        server.server_close()
        thread.join()


def expected_request(source):
    return {"path": COMPLETIONS_PATH, "source": source, "model": MODEL,
            "stream": True, "authorization": False}


def text_at(driver, selector):
    return driver.script("return document.querySelector(arguments[0])?.textContent.trim();", selector)


def read_json(path):
    try:
        return json.loads(path.read_text())
    except FileNotFoundError:
        return None


def capture(driver, destination):
    driver.settled_viewport()
    driver.screenshot(destination)


def check_settings(config_dir, address):
    config = wait_for(lambda: read_json(config_dir / "config.json"), "saved provider settings")
    profiles = wait_for(lambda: read_json(config_dir / "profiles.json"), "saved provider profiles")
    assert config["setup_completed"] is True, "Successful sample did not complete setup"
    profile_id = config["active_profile_id"]
    assert profiles["active_profile_id"] == profile_id, "Saved profile and config disagree"
    active, = (profile for profile in profiles["profiles"] if profile["id"] == profile_id)
    for stored in (config, active):
        assert (stored["provider"], stored["model"], stored["api_base_url"]) == ("ollama", MODEL, address)
        assert not stored.get("api_key"), "A credential was present in the clean profile"
    return profile_id


def run_flow(driver, args, profile, address, received):
    config_dir = profile / "config" / "aura-translation"
    wait_for(lambda: driver.shows(PROVIDER), "the clean-provider Settings window")
    assert received == [], "Startup submitted text to the provider"
    driver.click(f'{PROVIDER} option[value="ollama"]')
    wait_for(lambda: driver.script("""
        const model = document.querySelector(arguments[0]);
        const address = document.querySelector(arguments[1]);
        return model && !model.disabled && address && !address.disabled &&
            address.value === 'http://localhost:11434/v1';
    """, MODEL_FIELD, ADDRESS_FIELD), "editable Ollama fields with the default local endpoint")
    set_draft(driver, MODEL_FIELD, MODEL)
    set_draft(driver, ADDRESS_FIELD, address)
    wait_for(lambda: driver.script("""
        const [model, address, trial, expectedModel, expectedAddress] = arguments;
        return document.querySelector(model)?.value === expectedModel &&
            document.querySelector(address)?.value === expectedAddress &&
            document.querySelector(trial)?.disabled === false;
    """, MODEL_FIELD, ADDRESS_FIELD, TRIAL_BUTTON, MODEL, address), "fixture settings ready to save and translate")
    assert received == [], "Changing provider settings submitted text"

    trial_at = time.monotonic()
    driver.click(TRIAL_BUTTON)
    wait_for(lambda: SAMPLE_RESULT in (text_at(driver, TRIAL_SUCCESS) or ""), "successful sample in Settings")
    trial_ms = round((time.monotonic() - trial_at) * 1000, 1)
    assert received == [expected_request(SAMPLE_SOURCE)], received
    profile_id = check_settings(config_dir, address)
    assert not read_json(config_dir / "history.json"), "The onboarding sample entered recent history"
    capture(driver, args.artifacts / "personal-provider-sample.png")

    settings = driver.call("GET", "/window")
    driver.click("//button[normalize-space(.)='开始翻译']", using="xpath")
    editor = wait_for(lambda: next((item for item in driver.call("GET", "/window/handles")
                                   if item != settings), None), "the native translation window")
    driver.call("POST", "/window", {"handle": editor})
    wait_for(lambda: driver.script("""
        const field = document.querySelector(arguments[0]);
        return field && field.value === '' && document.activeElement === field;
    """, SOURCE_FIELD), "a focused blank editor from Settings")
    driver.type_text(SOURCE_FIELD, SOURCE)
    assert driver.script("return document.activeElement.value === arguments[0];", SOURCE)
    assert len(received) == 1, "Opening or editing the blank source sent a request"
    submit_at = time.monotonic()
    if args.wayland_keyboard:
        subprocess.run([args.wayland_keyboard, "-M", "ctrl", "-k", "Return", "-m", "ctrl", "-s", "100"],
                       check=True, timeout=5)
    else:
        driver.ctrl_enter()
    wait_for(lambda: text_at(driver, OUTPUT) == RESULT and driver.shows(COPY), "completed manual translation")
    manual_ms = round((time.monotonic() - submit_at) * 1000, 1)
    assert not driver.shows(SOURCE_FIELD), "The source editor stayed open after translation"
    capture(driver, args.artifacts / "personal-provider-result.png")

    if args.wayland_keyboard:
        driver.script("document.querySelector(arguments[0]).focus();", COPY)
        subprocess.run([args.wayland_keyboard, "-k", "Return", "-s", "100"], check=True, timeout=5)
    else:
        driver.click(COPY)
    wait_for(lambda: text_at(driver, COPY) == "已复制", "the copy confirmation")
    wait_for_clipboard(args.clipboard_reader, RESULT)

    entries = wait_for(lambda: read_json(config_dir / "history.json"), "persisted translation history")
    assert len(entries) == 1, "Expected only the manually submitted translation in history"
    item = entries[0]
    fields = ("status", "source_text", "translated_text", "profile_id", "model", "api_base_url")
    assert tuple(item[key] for key in fields) == ("success", SOURCE, RESULT, profile_id, MODEL, address)
    assert received == [expected_request(SAMPLE_SOURCE), expected_request(SOURCE)], received
    evidence = {
        "sample_result_ms": trial_ms, "manual_result_ms": manual_ms,
        "app_binary_bytes": args.binary.stat().st_size, "requests": received,
        "clipboard": Path(args.clipboard_reader).name,
        "history": {key: item[key] for key in fields},
    }
    (args.artifacts / "personal-provider-evidence.json").write_text(
        json.dumps(evidence, ensure_ascii=False, indent=2) + "\n"
    )
    print(json.dumps(evidence, ensure_ascii=False), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--artifacts", type=Path, required=True)
    parser.add_argument("--tauri-driver", default="tauri-driver")
    parser.add_argument("--native-driver", default="WebKitWebDriver")
    parser.add_argument("--clipboard-reader", required=True, help="xclip (X11) or wl-paste (Wayland)")
    args = parser.parse_args()
    if not args.binary.is_file():
        parser.error("pass the executable from a packaged build with --binary")
    for field in ("tauri_driver", "native_driver", "clipboard_reader"):
        tool = getattr(args, field)
        found = shutil.which(tool)
        if not found:
            parser.error(f"cannot find {tool!r}")
        setattr(args, field, str(Path(found).absolute()))
    args.wayland_keyboard = None
    if Path(args.clipboard_reader).name == "wl-paste":
        args.wayland_keyboard = shutil.which("wtype")
        if not args.wayland_keyboard:
            parser.error("wl-paste requires wtype for native keyboard input on Wayland")

    args.artifacts.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="aura-personal-desktop-") as temporary, mock_provider() as fixture:
        profile = Path(temporary)
        with application(args, profile, None, args.artifacts / "desktop.log",
                         env_overrides={"NO_PROXY": "127.0.0.1,localhost", "no_proxy": "127.0.0.1,localhost"}) as driver:
            try:
                run_flow(driver, args, profile, *fixture)
            except Exception:
                with contextlib.suppress(OSError, RuntimeError):
                    driver.screenshot(args.artifacts / "personal-provider-failure.png")
                raise
    print(f"Personal provider desktop smoke passed. See {args.artifacts} for screenshots and logs.")


if __name__ == "__main__":
    main()
