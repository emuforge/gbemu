//! The colours that a player can choose for a game made for the monochrome models, as the Color
//! offers them by buttons held at power on (`docs/hw/boot.md`). Made by `tools/compatibility.py`
//! from what the Color's own boot ROM was seen to leave in palette memory: not to be changed by
//! hand.

/// A set of colours: the background's 4 and each object palette's 4, RGB555, lightest first as
/// the console has them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colours {
    /// What it is called.
    pub name: &'static str,
    /// The buttons that choose it on the console, while its boot ROM runs.
    pub buttons: &'static str,
    /// The background's palette.
    pub background: [u16; 4],
    /// The two object palettes.
    pub objects: [[u16; 4]; 2],
}

/// The 12 choices, in the order of their buttons: up, left, down and right, each alone,
/// then with A, then with B.
pub static CHOICES: [Colours; 12] = [
    Colours {
        name: "Brown",
        buttons: "up",
        background: [0x7FFF, 0x32BF, 0x00D0, 0x0000],
        objects: [[0x7FFF, 0x32BF, 0x00D0, 0x0000], [0x7FFF, 0x32BF, 0x00D0, 0x0000]],
    },
    Colours {
        name: "Red",
        buttons: "up+a",
        background: [0x7FFF, 0x421F, 0x1CF2, 0x0000],
        objects: [[0x7FFF, 0x1BEF, 0x0200, 0x0000], [0x7FFF, 0x7E8C, 0x7C00, 0x0000]],
    },
    Colours {
        name: "Dark brown",
        buttons: "up+b",
        background: [0x639F, 0x4279, 0x15B0, 0x04CB],
        objects: [[0x7FFF, 0x32BF, 0x00D0, 0x0000], [0x7FFF, 0x32BF, 0x00D0, 0x0000]],
    },
    Colours {
        name: "Blue",
        buttons: "left",
        background: [0x7FFF, 0x7E8C, 0x7C00, 0x0000],
        objects: [[0x7FFF, 0x421F, 0x1CF2, 0x0000], [0x7FFF, 0x1BEF, 0x0200, 0x0000]],
    },
    Colours {
        name: "Dark blue",
        buttons: "left+a",
        background: [0x7FFF, 0x6E31, 0x454A, 0x0000],
        objects: [[0x7FFF, 0x421F, 0x1CF2, 0x0000], [0x7FFF, 0x32BF, 0x00D0, 0x0000]],
    },
    Colours {
        name: "Grey",
        buttons: "left+b",
        background: [0x7FFF, 0x5294, 0x294A, 0x0000],
        objects: [[0x7FFF, 0x5294, 0x294A, 0x0000], [0x7FFF, 0x5294, 0x294A, 0x0000]],
    },
    Colours {
        name: "Pastel",
        buttons: "down",
        background: [0x53FF, 0x4A5F, 0x7E52, 0x0000],
        objects: [[0x53FF, 0x4A5F, 0x7E52, 0x0000], [0x53FF, 0x4A5F, 0x7E52, 0x0000]],
    },
    Colours {
        name: "Yellow and red",
        buttons: "down+a",
        background: [0x7FFF, 0x03FF, 0x001F, 0x0000],
        objects: [[0x7FFF, 0x03FF, 0x001F, 0x0000], [0x7FFF, 0x03FF, 0x001F, 0x0000]],
    },
    Colours {
        name: "Yellow and brown",
        buttons: "down+b",
        background: [0x7FFF, 0x03FF, 0x012F, 0x0000],
        objects: [[0x7FFF, 0x7E8C, 0x7C00, 0x0000], [0x7FFF, 0x1BEF, 0x0200, 0x0000]],
    },
    Colours {
        name: "Green and orange",
        buttons: "right",
        background: [0x7FFF, 0x03EA, 0x011F, 0x0000],
        objects: [[0x7FFF, 0x03EA, 0x011F, 0x0000], [0x7FFF, 0x03EA, 0x011F, 0x0000]],
    },
    Colours {
        name: "Green and blue",
        buttons: "right+a",
        background: [0x7FFF, 0x1BEF, 0x6180, 0x0000],
        objects: [[0x7FFF, 0x421F, 0x1CF2, 0x0000], [0x7FFF, 0x421F, 0x1CF2, 0x0000]],
    },
    Colours {
        name: "Inverted",
        buttons: "right+b",
        background: [0x0000, 0x4200, 0x037F, 0x7FFF],
        objects: [[0x0000, 0x4200, 0x037F, 0x7FFF], [0x0000, 0x4200, 0x037F, 0x7FFF]],
    },
];

/// The choices' names, in the same order.
pub const NAMES: [&str; 12] = [
    "Brown",
    "Red",
    "Dark brown",
    "Blue",
    "Dark blue",
    "Grey",
    "Pastel",
    "Yellow and red",
    "Yellow and brown",
    "Green and orange",
    "Green and blue",
    "Inverted",
];
