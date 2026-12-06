; The Game Boy's I/O registers that gbemu's boot programs write, by their addresses
; (Pan Docs, "Hardware Registers", CC0), each written with ldh.
DEF rJOYP EQU $FF00
DEF rDIV  EQU $FF04
DEF rIF   EQU $FF0F
DEF rNR11 EQU $FF11
DEF rNR12 EQU $FF12
DEF rNR13 EQU $FF13
DEF rNR14 EQU $FF14
DEF rNR50 EQU $FF24
DEF rNR51 EQU $FF25
DEF rNR52 EQU $FF26
DEF WAVE  EQU $FF30
DEF rLCDC EQU $FF40
DEF rLY   EQU $FF44
DEF rBGP  EQU $FF47
DEF rKEY0 EQU $FF4C
DEF rVBK  EQU $FF4F
DEF rBANK EQU $FF50
DEF rBGPI EQU $FF68
DEF rBGPD EQU $FF69
DEF rOBPI EQU $FF6A
DEF rOBPD EQU $FF6B
DEF rOPRI EQU $FF6C
DEF rSVBK EQU $FF70
DEF rIE   EQU $FFFF

; The cartridge's header (Pan Docs, "The Cartridge Header").
DEF HEADER_TITLE        EQU $0134
DEF HEADER_CGB          EQU $0143
DEF HEADER_NEW_LICENSEE EQU $0144
DEF HEADER_OLD_LICENSEE EQU $014B
DEF HEADER_CHECKSUM     EQU $014D

; What both programs do first, the same way: clear video memory from $8000 to $9FFF,
; and turn on the sound as it is at hand-off. Pan Docs, "Hardware registers" (values at
; PC = $0100, from Mooneye's boot_hwio tests on the consoles): NR52 reads $F1, so channel 1
; is on; NR11 reads $BF (duty 2), NR12 $F3, NR14 $BF, NR50 $77, NR51 $F3. Channel 1 is
; started at period $7FF, which is 131 kHz and not heard: we have no start-up sound. Its volume
; is 0 at the hand-off (PCM12 reads $00 on the Color, Mooneye's boot_hwio-C; and in every game
; watched on both consoles): NR12's envelope takes it from 15 to 0 in steps of 3/64 s, and both
; programs wait for that. (Writing NR12 while the channel runs changes the volume differently on
; each model, so it is not done.)
MACRO clear_vram_and_sound
    xor a
    ld hl, $8000
.clear\@
    ld [hl+], a
    bit 5, h            ; until HL reaches $A000
    jr z, .clear\@
    ld a, $80
    ldh [rNR52], a      ; sound on
    ldh [rNR11], a
    ld a, $F3
    ldh [rNR12], a
    ldh [rNR51], a
    ld a, $77
    ldh [rNR50], a
    ld a, $FF
    ldh [rNR13], a
    ld a, $87
    ldh [rNR14], a      ; start channel 1
ENDM

; The screen goes on last: the colour palettes cannot be written while it draws. LCDC reads
; $91 and BGP $FC at hand-off (the same table).
MACRO screen_on
    ld a, $FC
    ldh [rBGP], a
    ld a, $91
    ldh [rLCDC], a      ; screen on, background on, tiles at $8000
ENDM

; Waits until LY reads \1.
MACRO wait_line
.line\@
    ldh a, [rLY]
    cp \1
    jr nz, .line\@
ENDM

; Waits \1 frames, so that channel 1's envelope has gone down to 0.
MACRO wait_frames
    ld d, \1
.frame\@
    wait_line 143
    wait_line 144
    dec d
    jr nz, .frame\@
ENDM

; The monochrome model's hand-off timing, with the screen on. At $0100 the original has been
; drawing for a long time: IF has VBlank's flag ($E1), and LY reads $00 with STAT $85 (the end of
; line 153). So: TIMING_FRAMES frames, a VBlank, then a fixed time from the start of line 57, when
; DIV is cleared, to the hand-off (dmg.asm). TIMING_PRE and TIMING_PAD are in M-cycles.
MACRO timed_handoff
    wait_frames TIMING_FRAMES
    wait_line 144
    wait_line 57
    REPT TIMING_PRE
    nop
    ENDR
    ldh [rDIV], a
    ld bc, TIMING_LOOPS
.wait\@
    dec bc              ; 2 cycles
    ld a, b             ; 1
    or c                ; 1
    jr nz, .wait\@      ; 3 when taken
    REPT TIMING_PAD
    nop
    ENDR
ENDM
