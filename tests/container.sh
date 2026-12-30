#!/bin/sh
# Run after building the baskrel-storefront image. Never contact an existing preview.
set -eu
engine=${1:-podman}
id=$("$engine" run --pull=never -d -p 127.0.0.1::4317 baskrel-storefront)
trap '"$engine" rm -fv "$id" >/dev/null' EXIT
url=http://$("$engine" port "$id" 4317/tcp)
for attempt in 1 2 3 4 5; do
    if "$engine" logs "$id" | grep -q 'Open http://127.0.0.1:4317/'; then
        curl -fsS -H 'Host: 127.0.0.1:4317' "$url/stock?sku=woo-beanie" | grep -q '"online":2'
        test "$(curl -sS -o /dev/null -w '%{http_code}' -H 'Host: example.org' "$url/")" = 403
        exit 0
    fi
    sleep 1
done
"$engine" logs "$id"
exit 1
