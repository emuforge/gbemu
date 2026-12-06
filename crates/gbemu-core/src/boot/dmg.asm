; gbemu's own boot program for the monochrome Game Boy, 256 bytes at $0000-$00FF.
; Copyright (c) 2026 the gbemu authors. MPL-2.0.
;
; It is not Nintendo's, and was not made from it. It puts the console into the state that
; documentation says the original leaves at $0100, and hands over to the game, with no
; logo, no sound and no checks: a game starts at once. docs/hw/boot.md says what each value
; rests on, and what is not matched yet.
;
; Its values: Pan Docs, "Power-Up Sequence" (CC0), "Console state after boot ROM hand-off",
; whose tables were confirmed with Mooneye's boot_regs-dmgABC and boot_hwio-dmgABCmgb tests
; (MIT), which run on the consoles.

INCLUDE "registers.inc"

SECTION "dmg", ROM0[$0000]
Start:
    ld sp, $FFFE
    clear_vram_and_sound
    screen_on

    ; Found with Mooneye's boot_div-dmgABCmgb and boot_hwio-dmgABCmgb tests, run in SameBoy with this
    ; program: DIV's phase passes at exactly 1565 loops and 2 cycles from the write, and the
    ; registers from 3 to at least 25 cycles before it, of which 12 is the middle. tools/boot.sh
    ; can assemble other values (-D) to look again.
    IF !DEF(TIMING_LOOPS)
DEF TIMING_LOOPS EQU 1565
    ENDC
    IF !DEF(TIMING_PAD)
DEF TIMING_PAD EQU 2
    ENDC
    IF !DEF(TIMING_PRE)
DEF TIMING_PRE EQU 12
    ENDC
    timed_handoff

    ; F at hand-off: Z is set, and H and C are set when the header's checksum byte is not 0.
    ld a, [HEADER_CHECKSUM]
    and a
    ld bc, $0180
    jr z, .flags
    ld c, $B0
.flags
    push bc
    pop af              ; A = $01
    ld bc, $0013
    ld de, $00D8
    ld hl, $014D
    jp Handoff

SECTION "dmg handoff", ROM0[$00FE]
; The write that unmaps the boot program is the last instruction, and the next one that runs
; is the game's, at $0100.
Handoff:
    ldh [rBANK], a
