; gbemu's own boot program for the monochrome Game Boy, 256 bytes at $0000-$00FF.
; Copyright (c) 2026 the gbemu authors. MPL-2.0.
;
; It is not Nintendo's, and was not made from it. It puts the console into the state in which the
; original is seen to hand over at $0100, and hands over to the game, with no logo, no sound and no
; checks: a game starts at once. docs/hw/boot.md says what each value rests on, and what is not
; matched.
;
; Its values: Pan Docs, "Power-Up Sequence" (CC0), "Console state after boot ROM hand-off",
; whose tables were confirmed with Mooneye's boot_regs-dmgABC and boot_hwio-dmgABCmgb tests
; (MIT), which run on the consoles; and what the original leaves at its hand-off, watched from a
; dump of a developer's own console with `gbemu-dev compare GAME --firmware DUMP` over the 1,730
; retail games of No-Intro's Game Boy set ("in every game watched").

INCLUDE "registers.inc"

SECTION "dmg", ROM0[$0000]
Start:
    ld sp, $FFFE
    clear_vram_and_sound
    screen_on

    ; The hand-off's time: the divider's counter, the screen's line and its place in it, and the
    ; sound's frame sequencer step are the original's in every game watched (Mooneye's
    ; boot_div-dmgABCmgb and boot_hwio-dmgABCmgb tests pass). Found by comparing: TIMING_LOOPS and
    ; TIMING_PAD set the divider, TIMING_PRE the screen (it moves the divider's write and the
    ; hand-off together), and TIMING_FRAMES the sound's step, after channel 1's envelope has gone
    ; to 0. Assemble other values with rgbasm -D to look again.
    IF !DEF(TIMING_LOOPS)
DEF TIMING_LOOPS EQU 1565
    ENDC
    IF !DEF(TIMING_PAD)
DEF TIMING_PAD EQU 11
    ENDC
    IF !DEF(TIMING_PRE)
DEF TIMING_PRE EQU 38
    ENDC
    IF !DEF(TIMING_FRAMES)
DEF TIMING_FRAMES EQU 43
    ENDC
    timed_handoff

    ; F at the hand-off: Z set; C set when the header's checksum byte is not 0, and H when its low
    ; four bits are not 0 (in every game watched; docs/hw/boot.md). These are the flags of adding
    ; the byte to its negative, which is done here in the same time for every game. A = $01.
    ld a, [HEADER_CHECKSUM]
    ld b, a
    xor a
    sub b
    add b
    ld a, $01
    ld bc, $0013
    ld de, $00D8
    ld hl, $014D
    jp Handoff

SECTION "dmg handoff", ROM0[$00FE]
; The write that unmaps the boot program is the last instruction, and the next one that runs
; is the game's, at $0100.
Handoff:
    ldh [rBANK], a
