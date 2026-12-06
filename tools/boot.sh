#!/usr/bin/env bash
# Assembles gbemu's own boot programs (crates/gbemu-core/src/boot/*.asm) to dmg.bin (256 bytes)
# and cgb.bin (2304 bytes). It needs rgbds (https://github.com/gbdev/rgbds). Building gbemu does
# not: the .bin files are committed, and are made again with this whenever the sources change.
set -euo pipefail
cd "$(dirname "$0")/../crates/gbemu-core/src/boot"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
for name in dmg cgb; do
    rgbasm -o "$work/$name.o" "$name.asm"
    rgblink -p 0xFF -o "$work/$name.gb" "$work/$name.o"
    case $name in
        dmg) size=256 ;;
        cgb) size=2304 ;;
    esac
    head -c "$size" "$work/$name.gb" > "$name.bin"
    chmod 644 "$name.bin"
done
