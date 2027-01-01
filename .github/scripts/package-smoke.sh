#!/usr/bin/env bash
# Exercise the native test harness separately from the installed GUI binary.
set -euo pipefail
executable=$1
tests=$(dirname "$0")/tem-tests
chmod +x "$tests"
"$tests" --exact --test-threads=1 \
    pty::tests::configured_shell_starts_in_selected_directory \
    ssh::auth_tests::shell_round_trip_resize_disconnect_and_fresh_login \
    ssh::auth_tests::sftp::transfers::batch_round_trip_reports_progress_and_keeps_the_shell_interactive |
    tee "$2/test-results"
grep -Fq 'test result: ok. 3 passed;' "$2/test-results"

if [[ $(uname) == Darwin ]]; then
    metal=$(swift -e 'import Metal; print(MTLCreateSystemDefaultDevice() == nil ? "absent" : "present")')
    if [[ $metal == absent ]]; then
        echo '::warning::This host has no Metal device. Desktop launch still needs a Mac with Metal.'
        exit 0
    fi
    test "$metal" = present
fi

profile=$2/profile
mkdir -p "$profile/.tem"
cat >"$profile/probe" <<'EOF'
#!/bin/sh
set -e
test -t 0
test -t 1
test "$TERM" = xterm-256color
echo ready > "$(dirname "$0")/pty-ready"
exec /bin/sh -i
EOF
chmod +x "$profile/probe"
printf '{"startup":"terminal","shell":"custom","custom_shell":"%s/probe"}\n' "$profile" > "$profile/.tem/settings.json"
"$executable" --profile-dir "$profile" > "$profile/tem.log" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true' EXIT
for ((attempt = 0; attempt < 30; attempt++)); do
    if ! kill -0 "$pid" 2>/dev/null; then break; fi
    if grep -Eq '^(Unable to start TEM|Failed to open TEM):' "$profile/tem.log"; then break; fi
    if [[ -s $profile/pty-ready ]]; then
        sleep 2
        if ! kill -0 "$pid" 2>/dev/null; then break; fi
        if [[ $(uname) == Linux ]]; then
            xwininfo -name TEM | grep -F 'Map State: IsViewable' || continue
        fi
        echo "TEM launched a local shell in a PTY from $executable"
        exit 0
    fi
    sleep 1
done
cat "$profile/tem.log"
exit 1
