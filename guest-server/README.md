# Guest translation service

Aura sends each guest translation to this relay. The relay keeps the upstream API key on the server and asks a configured OpenAI-compatible chat completions model for the translation. It uses Node.js 22 or newer and has no package dependencies.

## Run locally

From the repository root, copy the example environment file and set an upstream URL, credential, model, and daily request limit. Use the full chat completions URL. HTTPS is required for a remote provider. A loopback URL can use HTTP for development.

```sh
cp guest-server/.env.example guest-server/.env
node --env-file=guest-server/.env guest-server/server.mjs
```

Send a request to the loopback service.

```sh
curl --json '{"text":"I will send the draft tomorrow.","source_lang":"auto","target_lang":"Chinese"}' \
  http://127.0.0.1:8788/v1/trial
```

Use `node --test guest-server/server.test.mjs` to test the contract with a local upstream fixture.

## HTTP contract

`POST /v1/trial` accepts JSON containing `text`, `source_lang`, and `target_lang`. Set `source_lang` to `auto` for detection or to a language name from the app. The target needs a language name. The service also accepts the corresponding two-letter codes and `zh-Hans`. `Chinese` maps to Simplified Chinese.

The service trims text and accepts up to **500 Unicode code points** in an **8 KiB** JSON body. A successful response contains `translated_text`. Errors contain `code` and `message`.

| HTTP status | Error code |
| --- | --- |
| 400 | `invalid_request`, `unsupported_language` |
| 404 | `not_found` |
| 405 | `method_not_allowed` |
| 413 | `text_too_long` |
| 429 | `rate_limited`, `daily_limit` |
| 502 | `provider_error` |
| 503 | `service_busy` |
| 504 | `provider_timeout` |

429 and 503 responses carry `Retry-After` in seconds. Upstream responses have a 64 KiB read limit and request at most 1536 output tokens. The gateway starts one upstream call per admitted request.

## Deploy behind HTTPS

Run one supervised Node process per persistent quota file on the same host as the HTTPS reverse proxy. The server listens on `127.0.0.1:8788` by default. Give the service account a writable private state directory and set `AURA_TRIAL_QUOTA_FILE` to the file inside it. The UTC daily counter survives process restarts. It reserves a slot before dispatch and counts upstream attempts even when the client cancels or the provider fails. A provider-side spending limit can also cap monetary exposure.

On the server, set `AURA_TRIAL_TRUST_LOCAL_PROXY=1` only when the reverse proxy overwrites the client IP header. On an nginx HTTPS virtual host, use a route equivalent to the following.

```nginx
location = /v1/trial {
    client_max_body_size 16k;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_http_version 1.1;
    proxy_read_timeout 20s;
    proxy_pass http://127.0.0.1:8788;
}
```

The relay uses the socket address by default. With the setting enabled, it accepts a single IP in `X-Real-IP` from the loopback proxy. Hourly IP limits use UTC hours and are held in memory. The defaults are eight trial requests per IP per hour, eight requests being processed at a time, and a 12-second upstream deadline. Configure the desktop release with the public HTTPS `/v1/trial` URL.

The relay sends trial text to the selected translation provider. Its own request logs contain HTTP status and elapsed time. Keep proxy and monitoring configuration consistent with that policy. Store the upstream credential through the service manager or in a private environment file.

## Verify a guest-enabled release

Set `AURA_GUEST_TRIAL_URL` to the full public HTTPS `/v1/trial` URL before building the installers.
For a GitHub Actions build, set the repository variable with the same name. The build rejects a
malformed URL. Confirm that a clean profile opens the guest editor and that a synthetic example
returns a translation before publishing the installers.

The **Linux Desktop Checks** workflow has a manual `guest_release_candidate` option. It builds
a release `.deb`, checks it with a real request to the bundled endpoint, and uploads the
verified package, its SHA-256 checksum, and smoke evidence as a workflow artifact.

The **macOS Adaptation Gate** offers the same manual option. It archives the `.app`, launches an
extracted copy from a fresh profile on the runner, and checks for the guest window and WebView
startup markers before uploading the ZIP, its checksum, and the startup trace. For public release,
use the [macOS guest trial checklist](../docs/macOS-Adaptation-Checklist.md#guest-trial-release-check).

On Linux, use the packaged executable with the native desktop smoke check. This mode starts with
a clean profile and sends one synthetic translation request to the endpoint compiled into the app.

```sh
dbus-run-session -- xvfb-run -a python3 scripts/release/smoke-guest-desktop.py \
  --bundled-trial --binary /path/to/aura-translation --artifacts /tmp/aura-guest-release-check
```

`tauri-driver` and `WebKitWebDriver` must be available on `PATH`. The check saves screenshots
and records the time to display the translated result.
