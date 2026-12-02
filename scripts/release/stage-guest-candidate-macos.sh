#!/usr/bin/env bash

set -euo pipefail

if [[ $# -ne 2 ]]; then
  echo 'Usage: stage-guest-candidate-macos.sh "/path/to/Aura Translation.app" /path/to/artifacts' >&2
  exit 2
fi

app_bundle="${1%/}"
output_dir="$2"
app_name="$(basename "$app_bundle")"
if [[ ! -d "$app_bundle/Contents/MacOS" ]]; then
  echo "The macOS bundle was not found: $app_bundle" >&2
  exit 1
fi

scratch="$(mktemp -d "${TMPDIR:-/tmp}/aura-guest-macos.XXXXXXXX")"
app_pid=''
cleanup() {
  if [[ -n "$app_pid" ]]; then
    kill "$app_pid" 2>/dev/null || true
    for ((attempt = 0; attempt < 10; attempt++)); do
      if ! kill -0 "$app_pid" 2>/dev/null; then
        break
      fi
      sleep 0.1
    done
    if kill -0 "$app_pid" 2>/dev/null; then
      kill -KILL "$app_pid" 2>/dev/null || true
    fi
    wait "$app_pid" 2>/dev/null || true
  fi
  rm -rf "$scratch"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

archive_name='Aura.Translation_macos.zip'
ditto -c -k --sequesterRsrc --keepParent "$app_bundle" "$scratch/$archive_name"
ditto -x -k "$scratch/$archive_name" "$scratch/extracted"
contents="$scratch/extracted/$app_name/Contents"
executable="$(plutil -extract CFBundleExecutable raw -o - "$contents/Info.plist")"
binary="$contents/MacOS/$executable"
if [[ -z "$executable" || "$executable" == */* || ! -f "$binary" || ! -x "$binary" ]]; then
  echo 'The archived app has no executable matching its bundle metadata.' >&2
  exit 1
fi
architecture="$(uname -m)"
architectures="$(lipo -archs "$binary")"
if [[ " $architectures " != *" $architecture "* ]]; then
  echo "The archived app does not support the runner's $architecture architecture." >&2
  exit 1
fi

test_home="$scratch/home"
log="$scratch/startup.log"
mkdir -p "$test_home"
(
  export HOME="$test_home" CFFIXED_USER_HOME="$test_home" AURA_TRACE=1
  unset AURA_GUEST_TRIAL_URL AURA_GUEST_TRIAL_URL_OVERRIDE
  cd "$scratch"
  exec "$binary"
) >"$log" 2>&1 &
app_pid=$!

ready=false
for ((attempt = 0; attempt < 300; attempt++)); do
  if ! kill -0 "$app_pid" 2>/dev/null || grep -Fq '"event":"ui-ready:settings"' "$log"; then
    break
  fi
  if grep -Fq '"event":"tray-ready"' "$log" &&
     grep -Fq '"event":"window-show:guest-trial"' "$log" &&
     grep -Fq '"event":"ui-ready:translation"' "$log"; then
    ready=true
    break
  fi
  sleep 0.1
done

if [[ "$ready" != true ]]; then
  cat "$log" >&2
  echo 'The extracted bundle did not reach guest startup on a clean profile.' >&2
  exit 1
fi

(cd "$scratch" && shasum -a 256 "$archive_name" > SHA256SUMS.txt)
mkdir -p "$output_dir"
cp "$scratch/$archive_name" "$scratch/SHA256SUMS.txt" "$log" "$output_dir/"
