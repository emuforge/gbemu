; gbemu's own boot program for the Game Boy Color, 2304 bytes: $0000-$00FF and $0200-$08FF
; (the cartridge's header shows through at $0100-$01FF).
; Copyright (c) 2026 the gbemu authors. MPL-2.0.
;
; It is not Nintendo's, and was not made from it. It puts the console into the state that
; documentation says the original leaves at $0100, and hands over to the game, with no
; logo, no sound and no checks: a game starts at once. docs/hw/boot.md says what each value
; rests on, and what is not matched yet.
;
; Its values: Pan Docs, "Power-Up Sequence" (CC0): "Behavior" for the colour models, and
; "Console state after boot ROM hand-off", whose tables were confirmed with Mooneye's
; boot_regs-cgb and boot_hwio-C tests (MIT), which run on the consoles.

INCLUDE "registers.inc"

SECTION "cgb start", ROM0[$0000]
    ld sp, $FFFE
    jp Setup

SECTION "cgb handoff", ROM0[$00FE]
; The write that unmaps the boot program is the last instruction, and the next one that runs
; is the game's, at $0100.
Handoff:
    ldh [rBANK], a

SECTION "cgb setup", ROM0[$0200]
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

    ld a, [HEADER_CGB]
    bit 7, a
    jr z, MonochromeGame

; A game for the Color: the header's byte goes to KEY0 as it is, and the background's
; palettes are all white (Pan Docs, "Behavior": the original fades them to white).
    ldh [rKEY0], a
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
    ld bc, $1180
    push bc
    pop af              ; A = $11, F = Z
    ld bc, $0000
    ld de, $FF56
    ld hl, $000D
    jp ScreenOn

; A game for the monochrome Game Boy: KEY0 = $04 (its compatibility mode), OPRI = $01
; (objects drawn by their X, as on the monochrome model), and the compatibility palettes
; (Pan Docs, "Behavior").
MonochromeGame:
    ld a, $04
    ldh [rKEY0], a
    ld a, $01
    ldh [rOPRI], a
    ; PLACEHOLDER until the console's colours are observed (docs/hw/boot.md): the same four
    ; greys in the background's palette 0 and both objects' palettes 0 and 1.
    ld a, $80
    ldh [rBGPI], a
    ld hl, Greys
    ld b, 8
.bg
    ld a, [hl+]
    ldh [rBGPD], a
    dec b
    jr nz, .bg
    ld a, $80
    ldh [rOBPI], a
    ld c, 2
.objects
    ld hl, Greys
    ld b, 8
.object
    ld a, [hl+]
    ldh [rOBPD], a
    dec b
    jr nz, .object
    dec c
    jr nz, .objects

    ; B is the sum of the title's 16 bytes when the game is Nintendo's (old licensee $01, or
    ; $33 with new licensee "01"), and 0 otherwise. HL is $991A when B is $43 or $58, and
    ; $007C otherwise. (Pan Docs, "CPU registers".)
    ld b, 0
    ld a, [HEADER_OLD_LICENSEE]
    cp $01
    jr z, .nintendo
    cp $33
    jr nz, .sum_done
    ld a, [HEADER_NEW_LICENSEE]
    cp '0'
    jr nz, .sum_done
    ld a, [HEADER_NEW_LICENSEE + 1]
    cp '1'
    jr nz, .sum_done
.nintendo
    ld hl, HEADER_TITLE
    ld c, 16
.sum
    ld a, [hl+]
    add b
    ld b, a
    dec c
    jr nz, .sum
.sum_done
    ld hl, $007C
    ld a, b
    cp $43
    jr z, .logo_map
    cp $58
    jr nz, .registers
.logo_map
    ld hl, $991A
.registers
    ld c, b             ; keep B
    push bc
    ld b, $11
    ld c, $80
    push bc
    pop af              ; A = $11, F = Z
    pop bc
    ld b, c
    ld c, $00
    ld de, $0008
    ; Falls through.

; Turns the screen on and waits for a VBlank (IF reads $E1 at hand-off) and the end of the frame,
; without touching a register that is handed over: A and F are kept on the stack. JOYP reads $FF
; at hand-off, with neither row selected (Mooneye's boot_hwio-C). How long the original takes on
; the Color depends on the header and the player's buttons (Pan Docs), so DIV's value is not
; matched: it is found by watching the original (docs/hw/boot.md).
ScreenOn:
    push af
    ld a, $30
    ldh [rJOYP], a
    screen_on
    wait_frames 45
    wait_line 144
    wait_line 153
    pop af
    jp Handoff

; White, light grey, dark grey and black, as RGB555, low byte first.
Greys:
    dw $7FFF, $56B5, $294A, $0000
