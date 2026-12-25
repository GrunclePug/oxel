#!/bin/sh
# Get only the generator's core (4 MB of a repository of 1.25 GB), MIT.
set -e
cd "$(dirname "$0")"
git clone -q --filter=blob:none --no-checkout https://github.com/DanielKillenberger/telperion
cd telperion
git sparse-checkout set --no-cone /LICENSE /Cargo.toml /crates/telperion-core
git checkout -q 1d088f3c665ccc97e6bf5c0c69bc52faae7cf7fc
