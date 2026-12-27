#!/bin/sh
# Runs a test without the internet: only this computer can be reached. What is started with
# `cargo run` keeps it, and so do the packaged app's tests, which need UNCUT_TESTS_ONLINE.
case "$1" in
*/debug/build/* | */release/build/*) [ -z "$UNCUT_TESTS_ONLINE" ] || exec "$@" ;;
*) exec "$@" ;;
esac
exec /usr/bin/sandbox-exec -p '(version 1)
(allow default)
(deny network-outbound (remote ip))
(allow network-outbound (remote ip "localhost:*"))
(allow process-exec* (with no-sandbox) (literal "/bin/ps") (literal "/usr/bin/osascript"))' "$@"
