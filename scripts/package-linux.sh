#!/bin/sh
# Builds dendra-linux-x86_64.tar.gz inside a Linux container. Called by `scripts/package.ps1 -Linux`.
#
#   docker run --rm -v <repo>:/src:ro -v <out>:/out rust:1.100.1 sh /src/scripts/package-linux.sh
#
# /src is the repository (read-only), /out receives the tarball. The build folder stays inside the container
# (/tmp/target), so nothing is written to the repository. The tarball holds `dndr` (mode 755), LICENSE and
# THIRD-PARTY-NOTICES.md at the top level, which is what scripts/install.sh unpacks. It does not upload anything.
# The last lines report which glibc the binary needs (the newest GLIBC_x.y symbol version it imports).
set -eu

src=/src
out=/out
asset=dendra-linux-x86_64.tar.gz
export CARGO_TARGET_DIR=/tmp/target

host="$(rustc -vV | sed -n 's/^host: //p')"
[ "$host" = x86_64-unknown-linux-gnu ] || { echo "unexpected rustc host: $host" >&2; exit 1; }

cd "$src"
cargo build --release --locked -p dndr --bin dndr

stage="$(mktemp -d)"
cp "$CARGO_TARGET_DIR/release/dndr" "$stage/dndr"
cp "$src/LICENSE" "$stage/LICENSE"
cp "$src/THIRD-PARTY-NOTICES.md" "$stage/THIRD-PARTY-NOTICES.md"
chmod 755 "$stage/dndr"
chmod 644 "$stage/LICENSE" "$stage/THIRD-PARTY-NOTICES.md"
rm -f "$out/$asset"
tar -czf "$out/$asset" --owner=0 --group=0 --numeric-owner -C "$stage" dndr LICENSE THIRD-PARTY-NOTICES.md

size="$(wc -c < "$stage/dndr" | tr -d ' ')"
build_glibc="$(ldd --version | head -n 1)"
need_glibc="$(objdump -T "$stage/dndr" | grep -o 'GLIBC_[0-9][0-9.]*' | sort -u -V | tail -n 1)"
libs="$(ldd "$stage/dndr" | awk '{print $1}' | tr '\n' ' ')"
rm -rf "$stage"

echo "linux dndr: $size bytes"
echo "build glibc: $build_glibc"
echo "needs: $need_glibc"
echo "links: $libs"
