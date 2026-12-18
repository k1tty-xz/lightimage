#!/usr/bin/env bash
# Downloads the test fixtures that may not be redistributed into
# crates/formats/tests/fixtures/downloaded/ and checks their SHA-256 hashes.
set -euo pipefail

cd "$(dirname "$0")/../crates/formats/tests/fixtures"
mkdir -p downloaded

while read -r hash path; do
    if [ -f "$path" ] && echo "$hash  $path" | sha256sum -c --status -; then
        continue
    fi
    name="$(basename "$path")"
    case "$name" in
        # Pinned to the commit that last touched the file, so the hash cannot drift with main.
        *.avif) url="https://raw.githubusercontent.com/AOMediaCodec/libavif/80977381fac2c69d38cf9699b7018982f73e1de8/tests/data/$name" ;;
        *) url="https://heic.digital/download-sample/$name" ;;
    esac
    curl -fsSL --retry 3 -o "$path" "$url"
done < downloaded.sha256

sha256sum -c downloaded.sha256
