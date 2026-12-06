; gbemu's own boot program for the Game Boy Color, 2304 bytes: $0000-$00FF and $0200-$08FF
; (the cartridge's header shows through at $0100-$01FF).
; Copyright (c) 2026 the gbemu authors. MPL-2.0.
;
; It is not Nintendo's, and was not made from it. It puts the console into the state in which the
; Color's own boot ROM is seen to hand over at $0100, and hands over to the game, with no logo, no
; sound and no checks: a game starts at once. docs/hw/boot.md says what each value rests on, the
; command that shows it, in how many games it agrees, and what is not matched.
;
; Its values: Pan Docs, "Power-Up Sequence" (CC0), and Mooneye's boot_regs-cgb and boot_hwio-C
; tests (MIT), which run on the consoles; and what the original leaves at its hand-off, watched
; from a dump of a developer's own console with `gbemu-dev compare GAME --firmware DUMP` over the
; retail games of No-Intro's Game Boy and Game Boy Color sets ("in every game watched": 1,725 for
; the monochrome models and 1,390 for the Color). The table of colours and times,
; compatibility.inc, is made from those observations by tools/compatibility.py.

INCLUDE "registers.inc"
INCLUDE "compatibility.inc"

; The timing of the hand-off (Timed, below), in M-cycles. Found by running this program in gbemu and
; comparing its hand-off with the original's (`gbemu-dev compare`): DIV_OFFSET is what the divider
; has counted at the hand-off beyond the wait after it is written, and PPU_OFFSET what the screen
; has beyond the waits after it is turned on. FRAMES is how many frames pass before the timed part:
; enough for channel 1's envelope (registers.inc), and as many as leave the sound's frame sequencer
; at the original's step. Assemble other values with rgbasm -D to look again.
    IF !DEF(DIV_OFFSET)
DEF DIV_OFFSET EQU 68
    ENDC
    IF !DEF(PPU_OFFSET)
DEF PPU_OFFSET EQU 1269
    ENDC
    IF !DEF(FRAMES)
DEF FRAMES EQU 39
    ENDC

; A frame is 154 lines of 114 M-cycles.
DEF FRAME EQU 154 * 114

SECTION "cgb start", ROM0[$0000]
    ld sp, $FFFE
    jp Setup

SECTION "cgb routines", ROM0[$0006]
; HL = W and DE = V for a hand-off with the divider's counter at HL × 4 and the screen DE M-cycles
; after the start of line 144: W = HL - DIV_OFFSET (modulo the divider's 16,384 M-cycles), and
; V = W + PPU_OFFSET - DE (modulo a frame), as the screen's time at the hand-off is PPU_OFFSET
; more than what goes by after it is turned on: two frames, less V, and W. Uses A and C.
Targets:
    ld a, l
    sub LOW(DIV_OFFSET)
    ld l, a
    ld a, h
    sbc HIGH(DIV_OFFSET)
    and $3F
    ld h, a
    ld a, LOW(FRAME + PPU_OFFSET)
    sub e
    ld e, a
    ld a, HIGH(FRAME + PPU_OFFSET)
    sbc d
    ld d, a
    ld a, e
    add l
    ld e, a
    ld a, d
    adc h
    ld d, a
.frame
    ld a, e
    sub LOW(FRAME)
    ld c, a
    ld a, d
    sbc HIGH(FRAME)
    ret c
    ld d, a
    ld e, c
    jr .frame

; Waits DE + 45 M-cycles, from the call to the return: DE / 8 passes of 8 cycles, and the rest in
; single cycles. Uses A, DE and HL.
Delay:
    ld a, e
    and 7
    xor 7
    add LOW(.rest)
    ld l, a
    ld a, 0
    adc HIGH(.rest)
    ld h, a
    srl d
    rr e
    srl d
    rr e
    srl d
    rr e
    inc de
.pass
    dec de
    ld a, d
    or e
    nop
    jr nz, .pass
    jp hl
.rest
    REPT 7
    nop
    ENDR
    ret

; Halts until the next vertical blank. Uses A.
WaitVBlank:
    xor a
    ldh [rIF], a
    halt
    ret

; A = the licensee's class: 0 for another licensee than $33 and $01, 1 for $33 and a new licensee
; that does not start with "0", 2 for $33 and "0" with something else than "1", 3 for Nintendo's
; $01, and 4 for $33 and "01", also Nintendo's. Uses A.
Licensee:
    ld a, [HEADER_OLD_LICENSEE]
    cp $01
    jr z, .nintendo_01
    cp $33
    jr nz, .other
    ld a, [HEADER_NEW_LICENSEE]
    cp '0'
    jr nz, .new
    ld a, [HEADER_NEW_LICENSEE + 1]
    cp '1'
    jr nz, .new_0
    ld a, 4
    ret
.nintendo_01
    ld a, 3
    ret
.other
    xor a
    ret
.new
    ld a, 1
    ret
.new_0
    ld a, 2
    ret

; HL += NINTENDO_33_LATER when A is 4: Nintendo's licensee as $33 and "01" (docs/hw/boot.md).
Later:
    cp 4
    ret nz
    ld a, l
    add NINTENDO_33_LATER
    ld l, a
    ret nc
    inc h
    ret

; B = the sum of the title's 16 bytes, C = its fourth byte. Uses A and HL.
TitleSum:
    ld hl, HEADER_TITLE
    ld bc, $0010
.sum
    ld a, [hl+]
    add b
    ld b, a
    dec c
    jr nz, .sum
    ld a, [HEADER_TITLE + 3]
    ld c, a
    ret

; Writes palette A, an index into Palettes, to the data port at $FF00 + C. Uses A, E and HL.
WritePalette:
    add a
    add a
    add a
    add LOW(Palettes)
    ld l, a
    ld a, 0
    adc HIGH(Palettes)
    ld h, a
    ld e, 8
.byte
    ld a, [hl+]
    ldh [c], a
    dec e
    jr nz, .byte
    ret

SECTION "cgb handoff", ROM0[$00FE]
; The write that unmaps the boot program is the last instruction, and the next one that runs
; is the game's, at $0100.
Handoff:
    ldh [rBANK], a

SECTION "cgb setup", ROM0[$0200]
; What does not depend on the game takes the same time for each, up to the screen going on: so
; each vertical blank after it comes at the same time after power on in every game.
Setup:
    ld a, 1
    ldh [rVBK], a
    xor a
    ld hl, $8000
.bank1
    ld [hl+], a
    bit 5, h
    jr z, .bank1
    ldh [rVBK], a       ; bank 0, which the macro clears
    clear_vram_and_sound

    ; Object memory: all of it written, and 0 at the hand-off, in every game watched.
    xor a
    ld hl, $FE00
    ld b, $A0
.oam
    ld [hl+], a
    dec b
    jr nz, .oam

    ; Wave memory: $00 and $FF in turn at the hand-off, in every game watched (SameBoy, the base,
    ; leaves it 0 at power on on the Color, for the boot ROM to set).
    ld hl, WAVE
    ld b, 8
.wave
    ld [hl+], a         ; A is 0
    cpl
    ld [hl+], a
    cpl
    dec b
    jr nz, .wave

    ; SVBK reads $F8 in a game for the Color at the hand-off, in every game watched: written, 0.
    ldh [rSVBK], a

    screen_on
    ld a, 1
    ldh [rIE], a        ; the vertical blank wakes the CPU from halt; IME stays off

    ld a, [HEADER_CGB]
    bit 7, a
    jp z, MonochromeGame

; A game for the Color. The header's byte goes to KEY0 as it is (in every game watched).
ColorGame:
    ldh [rKEY0], a
    ; AF, BC, DE and HL at the hand-off, in every game watched: $1180, $0000, $FF56 and $000D.
    ld bc, $1180
    push bc
    ld bc, $0000
    push bc
    ld bc, $FF56
    push bc
    ld bc, $000D
    push bc
    ; When it hands over: by the licensee, and for Nintendo's games by the title's sum.
    call Licensee
    ld hl, COLOR_DIV_33
    cp 1
    jr z, .div
    ld hl, COLOR_DIV_33_0
    cp 2
    jr z, .div
    ; Another licensee than $33 and $01: no game for the Color that was watched has one. As $33:
    ; a guess.
    ld hl, COLOR_DIV_33
    jr c, .div
    push af
    call TitleSum
    ld hl, ColorKeys
    ld e, COLOR_KEYS
.key
    ld a, [hl+]
    cp b
    jr nz, .skip4
    ld a, [hl+]
    cp c
    jr z, .found
    bit 7, [hl]
    jr nz, .found
    ld a, 3
    jr .advance
.skip4
    ld a, 4
.advance
    add l
    ld l, a
    adc h
    sub l
    ld h, a
    dec e
    jr nz, .key
    ld hl, COLOR_DIV_NOT_FOUND
    jr .nintendo
.found
    inc hl
    ld a, [hl+]
    ld h, [hl]
    ld l, a
.nintendo
    pop af
    call Later
.div
    ld de, COLOR_PPU_33
    call Targets
    push hl
    push de
    ; In the first vertical blank: the background's palettes all white (Pan Docs, "Behavior"; in
    ; every game watched), and one byte, 0, at the start of the objects' (OBPI reads $C1 and that
    ; byte is 0 at the hand-off, in every game watched; the rest is as at power on).
    call WaitVBlank
    ld a, $80
    ldh [rBGPI], a
    ld b, 32
.white
    ld a, $FF
    ldh [rBGPD], a
    ld a, $7F
    ldh [rBGPD], a
    dec b
    jr nz, .white
    ld a, $80
    ldh [rOBPI], a
    xor a
    ldh [rOBPD], a
    ; JOYP reads $CF at the hand-off, both rows selected, in every game watched.
    ldh [rJOYP], a
    jp Timed

; A game for the monochrome Game Boy: KEY0 = $04 (its compatibility mode) and OPRI = $01 (objects
; drawn by their X, as on the monochrome model): Pan Docs, "Behavior", and in every game watched.
MonochromeGame:
    ld a, $04
    ldh [rKEY0], a
    ld a, $01
    ldh [rOPRI], a
    ; JOYP reads $FF at the hand-off, with neither row selected (Mooneye's boot_hwio-C; in every
    ; game watched).
    ld a, $30
    ldh [rJOYP], a
    ld bc, $1180        ; AF at the hand-off
    push bc
    call Licensee
    cp 3
    jr nc, .nintendo
    ; Another licensee than Nintendo: the same colours for every one (in every game watched), and
    ; a time by the licensee's bytes. BC = $0000, DE = $0008, HL = $007C.
    ld hl, MONO_DIV_OTHER
    and a
    jr z, .other
    ld hl, MONO_DIV_33
    dec a
    jr z, .other
    ld hl, MONO_DIV_33_0
.other
    ld bc, $0000
    push bc
    ld bc, $0008
    push bc
    ld bc, $007C
    push bc
    ld de, MONO_PPU_OTHER
    call Targets
    push hl
    push de
    ld b, DEFAULT_BG
    ld c, DEFAULT_OBJ0
    ld d, DEFAULT_OBJ1
    jr Colours

; Nintendo's games (licensee $01, or $33 and "01"): B is the sum of the title's 16 bytes (Pan Docs,
; "CPU registers"; in every game watched), and HL is $991A when that sum is $43 or $58 and $007C
; otherwise (the same). The colours and the time are those of the title's sum in the table, and
; where games of one sum differ, of the title's fourth byte too (docs/hw/boot.md).
.nintendo
    ld d, a             ; the licensee's class
    call TitleSum       ; B: the sum, C: the fourth byte
    ld e, c
    ld c, 0
    push bc             ; BC at the hand-off
    ld c, e
    ld e, d
    ld hl, $0008
    push hl             ; DE at the hand-off
    ld hl, $007C
    ld a, b
    cp $43
    jr z, .logo_map
    cp $58
    jr nz, .registers
.logo_map
    ld hl, $991A
.registers
    push hl             ; HL at the hand-off
    push de             ; E: the licensee's class
    ld hl, MonoKeys
    ld d, MONO_KEYS
.key
    ld a, [hl+]
    cp b
    jr nz, .skip8
    ld a, [hl+]
    cp c
    jr z, .found
    bit 7, [hl]
    jr nz, .found
    ld a, 7
    jr .advance
.skip8
    ld a, 8
.advance
    add l
    ld l, a
    adc h
    sub l
    ld h, a
    dec d
    jr nz, .key
    pop de
    ld a, e
    ld hl, MONO_DIV_NOT_FOUND
    call Later
    ld de, MONO_PPU_NOT_FOUND
    call Targets
    push hl
    push de
    ld b, DEFAULT_BG
    ld c, DEFAULT_OBJ0
    ld d, DEFAULT_OBJ1
    jr Colours
.found
    pop de              ; E: the licensee's class
    ld a, [hl+]
    and $7F
    ld b, a
    ld a, [hl+]
    ld c, a
    push bc             ; the first two palettes
    ld a, [hl+]
    push af             ; the third
    ld a, [hl+]
    ld c, a
    ld a, [hl+]
    ld b, a             ; BC: the divider
    ld a, [hl+]
    ld h, [hl]
    ld l, a
    push hl             ; the screen
    ld h, b
    ld l, c
    ld a, e
    call Later
    pop de
    call Targets
    pop af
    pop bc
    push hl
    push de
    ld d, a
    ; Falls through.

; Writes the colours B (the background's palette 0), C and D (the objects' palettes 0 and 1),
; indices into Palettes, in the first vertical blank, and the other background palettes white:
; BGPI and OBPI are then where the original leaves them ($C8 and $D0), and the objects' palettes 2
; to 7 as at power on, in every game watched.
Colours:
    call WaitVBlank
    ld a, $88
    ldh [rBGPI], a
    ld e, 28
.white
    ld a, $FF
    ldh [rBGPD], a
    ld a, $7F
    ldh [rBGPD], a
    dec e
    jr nz, .white
    push bc
    ld a, b
    ld c, LOW(rBGPD)
    call WritePalette
    ld a, $80
    ldh [rOBPI], a
    pop bc
    ld a, c
    ld c, LOW(rOBPD)
    call WritePalette
    ld a, d
    call WritePalette
    ; Falls through.

; The hand-off, at the time the original's is: the divider and the screen where its are, which is
; one time for the divider and another for the screen in each game (docs/hw/boot.md). From the
; start of a vertical blank that comes at the same time after power on in every game: the screen
; off, a wait of V, the screen on, a wait of two frames less V, the divider written (at the same
; time after power on in every game, so that the sound's frame sequencer has counted as far), a
; wait of W, and the registers. The stack has AF, BC, DE and HL for the hand-off, then W, then V.
Timed:
    ld b, FRAMES
.frames
    call WaitVBlank
    dec b
    jr nz, .frames
    xor a
    ldh [rIE], a        ; IE reads $00 at the hand-off
    ldh [rLCDC], a
    pop de              ; V
    push de
    call Delay
    ld a, $91
    ldh [rLCDC], a
    pop hl
    ld a, LOW(2 * FRAME)
    sub l
    ld e, a
    ld a, HIGH(2 * FRAME)
    sbc h
    ld d, a
    call Delay
    ldh [rDIV], a
    pop de              ; W
    call Delay
    pop hl
    pop de
    pop bc
    pop af
    jp Handoff

; The table that tools/compatibility.py makes (compatibility.inc).
Palettes:
    compatibility_palettes
MonoKeys:
    compatibility_mono_keys
ColorKeys:
    compatibility_color_keys
    ASSERT @ <= $0900, "the program is larger than $0200-$08FF"
