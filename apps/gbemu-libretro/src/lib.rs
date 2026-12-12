//! gbemu as a libretro and emuforge core: exports both the libretro API and the zero-overhead
//! `emuforge_*` C ABI with embedded Game Boy controller assets and ROM identification.

use std::path::Path;

use forge_c::forge_app::files;

fn clean(bytes: &[u8]) -> Option<String> {
    let text: String = bytes
        .iter()
        .take_while(|&&b| b != 0 && b < 0x80)
        .map(|&b| if (0x20..0x7f).contains(&b) { char::from(b) } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty()).then_some(text)
}

fn identify(path: &Path) -> Result<forge_c::Identity, String> {
    let bytes = files::read_game(path, gbemu::EMULATOR.files)?;
    let id = files::game_id(&bytes);
    let cgb = bytes.get(0x143).copied().unwrap_or(0);
    let title_end = if cgb & 0x80 != 0 { 0x13f } else { 0x143 };
    let label = bytes.get(0x134..title_end).and_then(clean);
    let serial = (cgb & 0x80 != 0).then(|| bytes.get(0x13f..0x143).and_then(clean)).flatten();
    let region = bytes.get(0x14a).and_then(|&code| match code {
        0x00 => Some("JP".into()),
        0x01 => Some("Overseas".into()),
        _ => None,
    });
    let version = bytes.get(0x14c).map(|v| format!("1.{v}"));
    Ok(forge_c::Identity { id, label, serial, region, version, header_skip: 0 })
}

const ASSETS: forge_c::Assets = forge_c::Assets {
    system_id: "gb",
    system_name: "Game Boy / Game Boy Color",
    controller_svg: Some(include_str!("../../../assets/controller/gbemu-controller.svg")),
    controller_layout: Some(include_str!("../../../assets/controller/gbemu-layout.toml")),
    icon_png: Some(include_bytes!("../../../packaging/linux/gbemu.png")),
    license: "MPL-2.0 AND MIT",
    repository: "emuforge/gbemu",
    identify: Some(identify),
};

forge_libretro::export!(gbemu::CORE);
forge_c::export!(gbemu::CORE, ASSETS);
