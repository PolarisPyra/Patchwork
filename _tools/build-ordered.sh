#!/bin/zsh
# Optional Linux release layout. See _shared/startup.md for the profiling step.
set -eu
cd "${0:A:h:h}"
[[ -s target/startup.order ]] || {
    echo 'Generate target/startup.order with _tools/measure-startup.py --record-order first.' >&2
    exit 1
}
command -v clang >/dev/null
command -v ld.lld >/dev/null

# Feed both linkers the exact same release objects. A fresh wrapper path makes
# Cargo relink when the profile changes, without rebuilding the dependencies.
mkdir -p target/ordered
work=$(mktemp -d "$PWD/target/ordered/link.XXXXXX")
trap 'rm -f "$work/clang" "$work/patchwork"; rmdir "$work"' EXIT
cat >"$work/clang" <<'LINK'
#!/bin/zsh
set -eu
work=${0:A:h}
clang "$@" --ld-path="$(command -v ld.lld)" \
    -Xlinker --no-warn-symbol-ordering \
    -Xlinker "--symbol-ordering-file=$work/../../startup.order" \
    -o "$work/patchwork"
exec clang "$@"
LINK
chmod 700 "$work/clang"
cargo rustc --release --locked -p patchwork --bin patchwork -- \
    -C linker-flavor=gcc -C "linker=$work/clang"
mv -f "$work/patchwork" target/ordered/patchwork
