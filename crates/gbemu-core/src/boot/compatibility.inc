; Made by tools/compatibility.py from what the Color's own boot ROM was seen to leave at its
; hand-off in 3115 games (docs/hw/boot.md). Not to be changed by hand: run it again.

; Times are in M-cycles. DIV_*: the divider's counter / 4 at the hand-off. PPU_*: where the
; screen is then, after the start of line 144.
DEF COLOR_DIV_33 EQU 1959
DEF COLOR_PPU_33 EQU 43
DEF COLOR_DIV_33_0 EQU 1968
DEF COLOR_PPU_33_0 EQU 43
DEF MONO_DIV_33 EQU 2462
DEF MONO_PPU_33 EQU 546
DEF MONO_DIV_33_0 EQU 2471
DEF MONO_PPU_33_0 EQU 546
DEF MONO_DIV_OTHER EQU 2463
DEF MONO_PPU_OTHER EQU 546
; Nintendo's games: a header that is not in the table, with licensee $01.
DEF MONO_DIV_NOT_FOUND EQU 3553
DEF MONO_PPU_NOT_FOUND EQU 546
DEF COLOR_DIV_NOT_FOUND EQU 3050
; What licensee $33 with "01" adds to the divider of Nintendo's games.
DEF NINTENDO_33_LATER EQU 8
; The colours of a game whose header is not in the table, as indices into Palettes.
DEF DEFAULT_BG EQU 0
DEF DEFAULT_OBJ0 EQU 1
DEF DEFAULT_OBJ1 EQU 1
DEF MONO_KEYS EQU 93
DEF COLOR_KEYS EQU 20
; An entry for any fourth letter has this bit in its first index.
DEF ANY_LETTER EQU $80

; Each palette: 4 colours, RGB555.
MACRO compatibility_palettes
    dw $7FFF, $1BEF, $6180, $0000
    dw $7FFF, $421F, $1CF2, $0000
    dw $7FFF, $32BF, $00D0, $0000
    dw $7FFF, $7E8C, $7C00, $0000
    dw $7FFF, $1BEF, $0200, $0000
    dw $7FFF, $6E31, $454A, $0000
    dw $231F, $035F, $00F2, $0009
    dw $7FFF, $03FF, $001F, $0000
    dw $7FFF, $7EEB, $001F, $7C00
    dw $7FFF, $027F, $001F, $0000
    dw $7E74, $03FF, $0180, $0000
    dw $299F, $001A, $000C, $0000
    dw $7C00, $7FFF, $3FFF, $7E00
    dw $0000, $4200, $037F, $7FFF
    dw $7FFF, $03EF, $01D6, $0000
    dw $036A, $021F, $03FF, $7FFF
    dw $7FFF, $7FFF, $7E8C, $7C00
    dw $7FFF, $03EA, $011F, $0000
    dw $7ED6, $4BFF, $2175, $0000
    dw $0000, $7FFF, $421F, $1CF2
    dw $03FF, $001F, $000C, $0000
    dw $7FFF, $3FFF, $7E00, $001F
    dw $7FFF, $5294, $294A, $0000
    dw $7FFF, $42B5, $3DC8, $0000
    dw $7FFF, $01DF, $0112, $0000
    dw $7FFF, $033F, $0193, $0000
    dw $7FFF, $03E0, $0206, $0120
    dw $4FFF, $7ED2, $3A4C, $1CE0
    dw $03ED, $7FFF, $255F, $0000
    dw $67FF, $77AC, $1A13, $2D6B
ENDM

; Nintendo's games for the monochrome models: the title's sum, its fourth byte, the
; background's and the two objects' palettes (indices), the divider and the screen.
MACRO compatibility_mono_keys
    db $01, $00, ANY_LETTER | 2, 3, 4
    dw 3619, 442
    db $0C, $00, ANY_LETTER | 2, 2, 2
    dw 3469, 466
    db $0D, $45, 5, 6, 6
    dw 3450, 418
    db $0D, $52, 7, 7, 8
    dw 4017, 378
    db $10, $00, ANY_LETTER | 2, 3, 4
    dw 3379, 442
    db $14, $00, ANY_LETTER | 1, 4, 1
    dw 2961, 450
    db $15, $00, ANY_LETTER | 7, 7, 7
    dw 3153, 378
    db $16, $00, ANY_LETTER | 2, 2, 2
    dw 2917, 466
    db $17, $00, ANY_LETTER | 4, 1, 3
    dw 3359, 434
    db $18, $49, 0, 1, 1
    dw 3530, 546
    db $18, $4B, 5, 6, 8
    dw 3829, 418
    db $19, $00, ANY_LETTER | 9, 1, 1
    dw 2665, 370
    db $1D, $00, ANY_LETTER | 10, 11, 11
    dw 2645, 386
    db $27, $42, 10, 11, 12
    dw 3773, 386
    db $27, $4E, 4, 1, 3
    dw 3844, 434
    db $28, $41, 13, 13, 13
    dw 3746, 474
    db $28, $46, 4, 1, 1
    dw 3323, 434
    db $29, $00, ANY_LETTER | 2, 3, 4
    dw 3547, 442
    db $34, $00, ANY_LETTER | 14, 1, 1
    dw 2745, 354
    db $35, $00, ANY_LETTER | 2, 2, 2
    dw 3133, 466
    db $36, $00, ANY_LETTER | 15, 16, 1
    dw 2899, 346
    db $39, $00, ANY_LETTER | 2, 3, 3
    dw 2941, 442
    db $3C, $00, ANY_LETTER | 3, 3, 1
    dw 2741, 410
    db $3D, $00, ANY_LETTER | 17, 1, 1
    dw 2549, 362
    db $3E, $00, ANY_LETTER | 9, 9, 8
    dw 3235, 370
    db $3F, $52, 0, 1, 1
    dw 3369, 546
    db $43, $00, ANY_LETTER | 2, 3, 3
    dw 3373, 802
    db $46, $45, 18, 19, 19
    dw 3279, 402
    db $46, $52, 3, 20, 4
    dw 3832, 482
    db $49, $00, ANY_LETTER | 10, 11, 12
    dw 3383, 386
    db $4B, $00, ANY_LETTER | 4, 1, 1
    dw 2885, 434
    db $4E, $00, ANY_LETTER | 3, 1, 21
    dw 3419, 410
    db $52, $00, ANY_LETTER | 2, 3, 4
    dw 3607, 442
    db $58, $00, ANY_LETTER | 22, 22, 22
    dw 3419, 848
    db $59, $00, ANY_LETTER | 23, 24, 8
    dw 3043, 322
    db $5C, $00, ANY_LETTER | 10, 11, 12
    dw 3035, 386
    db $5D, $00, ANY_LETTER | 2, 3, 4
    dw 3679, 442
    db $61, $41, 4, 1, 3
    dw 3856, 434
    db $61, $45, 3, 1, 3
    dw 3539, 410
    db $66, $45, 14, 1, 1
    dw 3327, 354
    db $66, $4C, 0, 1, 1
    dw 3542, 546
    db $67, $00, ANY_LETTER | 2, 2, 2
    dw 3637, 466
    db $68, $00, ANY_LETTER | 2, 3, 4
    dw 3475, 442
    db $69, $00, ANY_LETTER | 7, 7, 8
    dw 3291, 378
    db $6A, $49, 17, 1, 1
    dw 3370, 362
    db $6A, $4B, 5, 6, 8
    dw 3853, 418
    db $6B, $00, ANY_LETTER | 5, 6, 8
    dw 3703, 418
    db $6D, $00, ANY_LETTER | 2, 3, 4
    dw 3691, 442
    db $6F, $00, ANY_LETTER | 25, 25, 25
    dw 3301, 538
    db $70, $00, ANY_LETTER | 1, 26, 3
    dw 3155, 458
    db $71, $00, ANY_LETTER | 9, 9, 9
    dw 3481, 370
    db $75, $00, ANY_LETTER | 2, 2, 2
    dw 3181, 466
    db $86, $00, ANY_LETTER | 27, 6, 1
    dw 3471, 330
    db $88, $00, ANY_LETTER | 10, 10, 10
    dw 2825, 386
    db $8B, $00, ANY_LETTER | 4, 1, 3
    dw 3491, 434
    db $8C, $00, ANY_LETTER | 23, 24, 23
    dw 2665, 322
    db $90, $00, ANY_LETTER | 4, 1, 1
    dw 2897, 434
    db $92, $00, ANY_LETTER | 2, 2, 2
    dw 3001, 466
    db $95, $00, ANY_LETTER | 17, 17, 8
    dw 3359, 362
    db $97, $00, ANY_LETTER | 2, 3, 3
    dw 2881, 442
    db $99, $00, ANY_LETTER | 2, 2, 2
    dw 3205, 466
    db $9A, $00, ANY_LETTER | 4, 1, 1
    dw 3137, 434
    db $9C, $00, ANY_LETTER | 5, 5, 6
    dw 3361, 418
    db $9D, $00, ANY_LETTER | 5, 1, 2
    dw 3615, 426
    db $A2, $00, ANY_LETTER | 2, 4, 3
    dw 3451, 466
    db $A5, $41, 13, 13, 13
    dw 3735, 474
    db $A5, $52, 2, 4, 4
    dw 3390, 466
    db $A8, $00, ANY_LETTER | 27, 6, 1
    dw 3099, 330
    db $AA, $00, ANY_LETTER | 0, 1, 0
    dw 3069, 546
    db $B3, $42, 10, 11, 12
    dw 3701, 386
    db $B3, $52, 17, 17, 8
    dw 3903, 362
    db $B3, $55, 23, 24, 24
    dw 3210, 322
    db $B7, $00, ANY_LETTER | 2, 2, 2
    dw 3505, 466
    db $BD, $00, ANY_LETTER | 4, 1, 1
    dw 3209, 434
    db $BF, $20, 5, 1, 1
    dw 3423, 426
    db $BF, $43, 28, 16, 2
    dw 3808, 338
    db $C6, $20, 0, 1, 1
    dw 3482, 546
    db $C6, $41, 23, 24, 8
    dw 3685, 322
    db $C9, $00, ANY_LETTER | 29, 24, 3
    dw 3067, 394
    db $CE, $00, ANY_LETTER | 28, 16, 2
    dw 3419, 338
    db $D1, $00, ANY_LETTER | 28, 16, 2
    dw 2903, 338
    db $D3, $49, 23, 2, 3
    dw 3888, 490
    db $D3, $52, 5, 1, 5
    dw 3531, 426
    db $DB, $00, ANY_LETTER | 7, 7, 7
    dw 2865, 378
    db $E0, $00, ANY_LETTER | 9, 9, 8
    dw 3595, 370
    db $E8, $00, ANY_LETTER | 13, 13, 13
    dw 3501, 474
    db $F0, $00, ANY_LETTER | 28, 16, 2
    dw 3407, 338
    db $F2, $00, ANY_LETTER | 7, 7, 8
    dw 3147, 378
    db $F4, $20, 14, 1, 1
    dw 3398, 354
    db $F4, $2D, 0, 1, 3
    dw 4017, 546
    db $F6, $00, ANY_LETTER | 2, 3, 4
    dw 3415, 442
    db $F7, $00, ANY_LETTER | 2, 4, 3
    dw 3427, 466
    db $FF, $00, ANY_LETTER | 9, 9, 9
    dw 3157, 370
ENDM

; Nintendo's games for the Color: the title's sum, its fourth byte (or ANY_LETTER) and the
; divider.
MACRO compatibility_color_keys
    db $00, $00, ANY_LETTER
    dw 2110
    db $01, $00, ANY_LETTER
    dw 3220
    db $0C, $00, ANY_LETTER
    dw 3046
    db $0D, $00, ANY_LETTER
    dw 3075
    db $10, $00, ANY_LETTER
    dw 2980
    db $16, $00, ANY_LETTER
    dw 2494
    db $17, $00, ANY_LETTER
    dw 2968
    db $19, $00, ANY_LETTER
    dw 2338
    db $1D, $00, ANY_LETTER
    dw 2302
    db $28, $00, ANY_LETTER
    dw 3315
    db $46, $00, ANY_LETTER
    dw 2956
    db $52, $00, ANY_LETTER
    dw 3208
    db $86, $00, ANY_LETTER
    dw 3184
    db $95, $00, ANY_LETTER
    dw 3040
    db $A5, $00, ANY_LETTER
    dw 2980
    db $AA, $00, ANY_LETTER
    dw 2566
    db $DB, $00, ANY_LETTER
    dw 2530
    db $F0, $00, ANY_LETTER
    dw 3112
    db $F7, $00, ANY_LETTER
    dw 3004
    db $FF, $00, ANY_LETTER
    dw 2830
ENDM
