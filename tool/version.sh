set -eu
cd "$1"
cat Cargo.lock $(find crates/fm1-core crates/fm1-isa crates/fm1-soc crates/smk37-live isa -type f | LC_ALL=C sort) | sha256sum | cut -c1-20
