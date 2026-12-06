//! `--firmware`, only in a build with the `firmware` feature: a dump of the developer's own
//! console's boot ROM, run in place of ours (the harness's `guides/firmware.md`;
//! `docs/development.md`, "Watching the original"). Only the hashes of the known dumps are here,
//! which are facts about the files: nothing of what is in them.

use std::path::Path;

use forge_firmware::Known;
use gbemu_core::Model;

/// The dumps that this is known to work with.
pub const KNOWN: [Known; 2] = [
    Known { sha1: "4ed31ec6b0b175bb109c0eb5fd3d193da823339f", name: "Game Boy boot ROM (DMG)" },
    Known {
        sha1: "1293d68bf9643bc4f36954c1e80e38f39864528d",
        name: "Game Boy Color boot ROM (CGB)",
    },
];

/// Reads the dump, says which it is, and gives it with the model that runs it: the Color for one
/// of 2,304 bytes, the Game Boy for one of 256, unless `model` says which.
pub fn load(path: &Path, model: Option<Model>) -> Result<(Vec<u8>, Model), String> {
    let dump = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    match forge_firmware::identify(&dump, &KNOWN) {
        Ok(name) => eprintln!("firmware: {name}"),
        Err(sha1) => eprintln!("firmware: not a known dump (SHA-1 {sha1}); going on"),
    }
    let model = model.unwrap_or(if dump.len() == 0x100 { Model::DmgB } else { Model::CgbE });
    if dump.len() != model.boot_rom_size() {
        return Err(format!(
            "the dump is {} bytes, and {model:?} runs one of {}",
            dump.len(),
            model.boot_rom_size()
        ));
    }
    Ok((dump, model))
}
