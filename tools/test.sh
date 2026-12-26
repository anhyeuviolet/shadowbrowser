#!/usr/bin/env bash
# Builds once, then runs the test programs side by side. SHOTS=<folder> also writes pictures.
cd "$(dirname "$0")/.." || exit 1
cargo test --no-run 2>&1 | grep -E '^(error|warning)' -A12
[ "${PIPESTATUS[0]}" -eq 0 ] || exit 1
mkdir -p target/out
cargo test --lib >target/out/lib.txt 2>&1 &
lib=$!
cargo test --test export >target/out/export.txt 2>&1 &
exp=$!
wait $lib; a=$?
wait $exp; b=$?
for f in lib export; do
    if [ "$1" = -v ] || ! grep -q '^test result: ok' target/out/$f.txt; then
        tail -80 target/out/$f.txt
    else
        grep '^test result' target/out/$f.txt
    fi
done
exit $((a | b))
