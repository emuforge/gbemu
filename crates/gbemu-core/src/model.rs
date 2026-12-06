//! The consoles that the core emulates, and the bits of their model numbers.
//!
//! Ported from SameBoy's `Core/model.h` (MIT). The Super Game Boy models are
//! left out, and with them the bits that only they use (`GB_MODEL_PAL_BIT`,
//! `GB_MODEL_NO_SFC_BIT`).

// Ported from SameBoy (https://github.com/LIJI32/SameBoy) v1.0.5, Core/model.h. Copyright (c) 2015-2026 Lior Halphon, MIT (Expat) license; see ATTRIBUTION.md.

/// `GB_MODEL_FAMILY_MASK`.
pub(crate) const MODEL_FAMILY_MASK: u16 = 0xF00;
/// `GB_MODEL_DMG_FAMILY`.
pub(crate) const MODEL_DMG_FAMILY: u16 = 0x000;
/// `GB_MODEL_MGB_FAMILY`.
pub(crate) const MODEL_MGB_FAMILY: u16 = 0x100;
/// `GB_MODEL_CGB_FAMILY`.
pub(crate) const MODEL_CGB_FAMILY: u16 = 0x200;
/// `GB_MODEL_GBP_BIT`: an AGB inside a Game Boy Player.
pub(crate) const MODEL_GBP_BIT: u16 = 0x20;

/// `GB_model_t`. The values are SameBoy's, and the variants are declared in
/// ascending order, so the derived ordering is SameBoy's `<`, `<=` and `>` on
/// models (`gb->model <= GB_MODEL_CGB_C`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u16)]
pub(crate) enum Model {
    /// `GB_MODEL_DMG_B`.
    #[default]
    DmgB = 0x002,
    /// `GB_MODEL_MGB`.
    Mgb = 0x100,
    /// `GB_MODEL_CGB_0`.
    Cgb0 = 0x200,
    /// `GB_MODEL_CGB_A`.
    CgbA = 0x201,
    /// `GB_MODEL_CGB_B`.
    CgbB = 0x202,
    /// `GB_MODEL_CGB_C`.
    CgbC = 0x203,
    /// `GB_MODEL_CGB_D`.
    CgbD = 0x204,
    /// `GB_MODEL_CGB_E`.
    CgbE = 0x205,
    /// `GB_MODEL_AGB_A` (also `GB_MODEL_AGB`).
    AgbA = 0x207,
    /// `GB_MODEL_GBP_A` (also `GB_MODEL_GBP`): `GB_MODEL_AGB_A | GB_MODEL_GBP_BIT`.
    GbpA = 0x227,
}

impl Model {
    /// The model's number, for SameBoy's bit tests (`gb->model & GB_MODEL_GBP_BIT`,
    /// `(gb->model & GB_MODEL_FAMILY_MASK) == GB_MODEL_DMG_FAMILY`).
    pub(crate) const fn bits(self) -> u16 {
        self as u16
    }
}
