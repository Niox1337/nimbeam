#!/bin/sh
# Writes the page for phones and puts it and the relay on Cloudflare.
set -eu
cd "$(dirname "$0")"
cargo test --manifest-path ../Cargo.toml -p nimbeam --lib relay_page -- --ignored
wrangler deploy
