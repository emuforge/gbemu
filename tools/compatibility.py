#!/usr/bin/env python3
"""Makes the Game Boy Color's hand-off table of gbemu's boot program from what the console's own boot
ROM is seen to leave at its hand-off: the colours that it gives each game made for the monochrome
models, and when it hands over (docs/hw/boot.md).

    tools/compatibility.py cases FOLDER [--hold --game ZIP [--game ZIP]] > CASES.json
    tools/compatibility.py make OUT... --holds HOLDS

`cases` lists the retail games in a folder of No-Intro zips, for forge's `tools/firmware.py run`;
with --hold, each --game 256 times, with each set of buttons held during the boot. Two games whose
own colours differ tell a choice from a game's own colours. Then, with a
dump of your own Color's boot ROM (docs/development.md, "Watching the original"):

    python3 FORGE/tools/firmware.py run target/release/gbemu-dev CASES.json OUT \\
        --firmware DUMP --jobs 8

runs `gbemu-dev compare GAME --firmware DUMP` for each, and each report has a line of JSON with the
original's hand-off. OUT names games and holds what the original leaves, so it stays outside the
repository (firmware.py refuses a folder inside one).

`make` reads the reports of every OUT (the games of both folders, monochrome and Color), finds the
rule by which the original chooses, says how well it fits, and writes:

- crates/gbemu-core/src/boot/compatibility.inc: for cgb.asm, the palettes and the table that it
  looks the header up in;
- crates/gbemu-core/src/choices.rs: the 12 colour sets that a player can choose, from HOLDS, the
  reports of a run of `cases --hold`.

Only what was observed goes in: the palette memory, the divider and the screen's position at the
hand-off. Games are only read.
"""

import argparse
import json
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
INCLUDE = ROOT / "crates/gbemu-core/src/boot/compatibility.inc"
CHOICES = ROOT / "crates/gbemu-core/src/choices.rs"

# What is not a retail game, by No-Intro's names: prototypes, betas, demos, programs, unlicensed
# games, later re-releases and collections.
NOT_RETAIL = re.compile(
    r"\((Unl|Aftermarket|Beta[^)]*|Proto[^)]*|Possible Proto|Demo[^)]*|Sample[^)]*|Pirate|Kiosk[^)]*"
    r"|Program|Test Program|Unknown|Spaceworld[^)]*|[^)]*Collection[^)]*|Limited Run Games"
    r"|Disney Classic Games|Virtual Console|Switch Online|Switch|Batteryless|NP)\)|\[BIOS\]|\[b\]"
)

BUTTONS = ["right", "left", "up", "down", "a", "b", "select", "start"]

# The colour sets that a player can choose, by the buttons held: our names for them, by what the
# console shows (the background's colours first).
NAMES = {
    "up": "Brown",
    "up+a": "Red",
    "up+b": "Dark brown",
    "left": "Blue",
    "left+a": "Dark blue",
    "left+b": "Grey",
    "down": "Pastel",
    "down+a": "Yellow and red",
    "down+b": "Yellow and brown",
    "right": "Green and orange",
    "right+a": "Green and blue",
    "right+b": "Inverted",
}

# A frame is 154 lines of 114 M-cycles; a line, 912 of the units that the reports count time in
# (8,388,608 a second).
FRAME = 154 * 114
LINE_UNITS = 912


def cases(options):
    """Prints the cases for firmware.py."""
    folder = Path(options.folder)
    games = sorted(p for p in folder.iterdir() if p.suffix == ".zip" and not NOT_RETAIL.search(p.name))
    if options.hold:
        out = []
        for game in [folder / g for g in options.game] or games[:1]:
            for held in range(256):
                names = [n for i, n in enumerate(BUTTONS) if held >> i & 1]
                args = [str(game)] + (["--hold", "+".join(names)] if names else [])
                out.append({"name": f"{game.stem} hold {held:02x}", "args": args})
    else:
        out = [{"name": p.stem, "args": [str(p)]} for p in games]
    print(json.dumps(out))
    return 0


def reports(folder):
    """The original's hand-off in each report of a folder."""
    found = []
    for path in sorted(Path(folder).glob("*.txt")):
        for line in path.read_text(encoding="utf-8").splitlines():
            if line.startswith('{"boot":"original"'):
                found.append(json.loads(line))
    return found


def words(text):
    """RGB555 colours from palette memory's bytes as hex, low byte first."""
    return [int(text[i + 2 : i + 4] + text[i : i + 2], 16) for i in range(0, len(text), 4)]


def nintendo(header):
    """Whether the header names Nintendo as its licensee: $01, or $33 and then "01"."""
    return header["old_licensee"] == 0x01 or (header["old_licensee"] == 0x33 and header["new_licensee"] == "3031")


def licensee_class(header):
    """How the licensee's bytes are: another licensee than $33, $33 and a new one that does not
    start with "0", or $33 and "0" with something else than "1"."""
    if header["old_licensee"] != 0x33:
        return "other"
    return "33_0" if header["new_licensee"].startswith("30") else "33"


def letter(header):
    """The title's fourth byte."""
    return bytes.fromhex(header["title"])[3]


def div_target(fields):
    """The divider's counter at the hand-off, in M-cycles (its value / 4)."""
    assert fields["div_counter"] % 4 == 0, fields["div_counter"]
    return fields["div_counter"] // 4


def ppu_target(fields):
    """Where the screen is at the hand-off: M-cycles since the start of line 144. Only in the
    vertical blank, where each line is one wait of the screen's state machine."""
    line, state, cycles = fields["line"], fields["display_state"], fields["display_cycles"]
    if state != 13 or not 144 <= line <= 152:
        raise ValueError(f"the screen is not in the vertical blank: line {line}, state {state}")
    units = (line - 143) * LINE_UNITS + cycles
    assert units % 8 == 0, units
    return units // 8


def palettes(fields):
    """The background's palette 0 and the objects' palettes 0 and 1, as colours."""
    bg, obj = words(fields["bg_palettes"]), words(fields["obj_palettes"])
    return (tuple(bg[0:4]), tuple(obj[0:4]), tuple(obj[4:8]))


def most(values):
    """The most common value, and how many had another."""
    counted = Counter(values)
    value, n = counted.most_common(1)[0]
    return value, len(values) - n


def make(options):
    """Writes the table and the choices. True when the observations fit the rule."""
    rows = [r for folder in options.out for r in reports(folder)]
    mono = [r for r in rows if not r["header"]["cgb"] & 0x80]
    color = [r for r in rows if r["header"]["cgb"] & 0x80]
    say = print
    say(f"games: {len(rows)} ({len(mono)} for the monochrome models, {len(color)} for the Color)")
    fits = True

    # What does not depend on the header, in each mode.
    for name, group, mode in (("monochrome", mono, "04"), ("Color", color, None)):
        keys = Counter(r["fields"]["key0"] for r in group)
        say(f"{name}: KEY0 {dict(keys)}")
        if mode and set(keys) != {mode}:
            fits = False

    # 1. Licensees other than Nintendo's: one set of colours, and a time for each class.
    others = [r for r in mono if not nintendo(r["header"])]
    default, odd = most([palettes(r["fields"]) for r in others])
    say(f"monochrome, licensee not Nintendo: {len(others)} games, {odd} with other colours than the most common")
    fits &= odd == 0
    times = {}
    for mode, group in (("mono", mono), ("color", color)):
        for cls in ("other", "33", "33_0"):
            these = [r for r in group if not nintendo(r["header"]) and licensee_class(r["header"]) == cls]
            if not these:
                continue
            div, odd_div = most([div_target(r["fields"]) for r in these])
            ppu, odd_ppu = most([ppu_target(r["fields"]) for r in these])
            times[(mode, cls)] = (div, ppu)
            say(f"{mode}, licensee {cls}: {len(these)} games, divider {div} ({odd_div} other), screen {ppu} ({odd_ppu} other)")
            for r in these:
                if (div_target(r["fields"]), ppu_target(r["fields"])) != (div, ppu):
                    say(f"    not matched: {r['game']}: divider {div_target(r['fields'])}, screen {ppu_target(r['fields'])}")

    # 2. Nintendo's games: the sum of the title's 16 bytes, and its fourth byte where games of one
    # sum differ. The divider of a header with $33 and "01" is a constant later than one with $01.
    nin = [r for r in rows if nintendo(r["header"])]
    by_key = defaultdict(set)
    for r in nin:
        h = r["header"]
        by_key[(h["title_sum"], letter(h), h["old_licensee"] == 0x33, bool(h["cgb"] & 0x80))].add(div_target(r["fields"]))
    late = {min(by_key[(s, l, True, c)]) - min(by_key[(s, l, False, c)]) for (s, l, t, c) in by_key if t and (s, l, False, c) in by_key}
    say(f"Nintendo's, $33 and \"01\" against $01: the divider later by {sorted(late)} M-cycles")
    if len(late) != 1:
        say("    no key was seen with both: cannot tell")
        return False
    (late,) = late
    b_ok = all(int(r["fields"]["b"], 16) == r["header"]["title_sum"] for r in nin if not r["header"]["cgb"] & 0x80)
    say(f"B is the title's sum in each of Nintendo's monochrome games: {b_ok}")

    def outcome(r, colours):
        f, h = r["fields"], r["header"]
        div = div_target(f) - (late if h["old_licensee"] == 0x33 else 0)
        return (palettes(f), div, ppu_target(f)) if colours else (div,)

    tables = {}
    for mode, group in (("mono", [r for r in mono if nintendo(r["header"])]), ("color", [r for r in color if nintendo(r["header"])])):
        colours = mode == "mono"
        found = defaultdict(lambda: defaultdict(set))
        for r in group:
            found[r["header"]["title_sum"]][letter(r["header"])].add(outcome(r, colours))
        for s, letters in found.items():
            for l, seen in letters.items():
                if len(seen) > 1:
                    say(f"{mode}: sum {s} letter {l:02X} has {len(seen)} outcomes: the rule does not fit")
                    fits = False
        # "Not found": the outcome of most sums that were seen with one letter.
        flat = Counter(next(iter(v)) for letters in found.values() for v in letters.values())
        not_found = flat.most_common(1)[0][0]
        entries = []
        letter_sums = 0
        for s in sorted(found):
            outcomes = {l: next(iter(v)) for l, v in found[s].items()}
            distinct = set(outcomes.values())
            if distinct == {not_found}:
                continue
            single = len(distinct) == 1
            plain = not colours or next(iter(distinct))[0] != default
            if single and (len(outcomes) > 1 or plain):
                entries.append((s, None, next(iter(distinct))))
            else:
                letter_sums += 1
                for l in sorted(outcomes):
                    if outcomes[l] != not_found:
                        entries.append((s, l, outcomes[l]))
        tables[mode] = (entries, not_found)
        say(f"{mode}: {len(group)} of Nintendo's games, {len(found)} sums; {len(entries)} entries, "
            f"{letter_sums} sums told apart by the fourth letter; not found: divider {not_found[-2 if colours else 0]}")

    # Which bytes of the title tell games of one sum apart: the fourth, by the observations.
    sums = defaultdict(dict)
    for r in mono:
        if nintendo(r["header"]):
            sums[r["header"]["title_sum"]][r["header"]["title"]] = palettes(r["fields"])
    telling = set(range(16))
    for titles in sums.values():
        if len(set(titles.values())) > 1:
            for at in list(telling):
                seen = defaultdict(set)
                for title, p in titles.items():
                    seen[bytes.fromhex(title)[at]].add(p)
                if any(len(v) > 1 for v in seen.values()) or len(seen) < len(set(titles.values())):
                    telling.discard(at)
    say(f"title bytes that tell apart Nintendo's games of one sum with other colours: {sorted(telling)}")

    # The palettes: each different set of 4 colours once.
    mono_entries, mono_not_found = tables["mono"]
    color_entries, color_not_found = tables["color"]
    sets = [default[0], default[1], default[2]] + [p for _, _, o in mono_entries for p in o[0]]
    distinct = list(dict.fromkeys(sets))
    index = {p: i for i, p in enumerate(distinct)}
    combos = {o[0] for _, _, o in mono_entries} | {default}
    say(f"colours: {len(distinct)} palettes of 4 colours, in {len(combos)} combinations")

    choices = holds(options.holds, say) if options.holds else None
    if choices is None:
        return False
    write_include(distinct, index, default, times, late, mono_entries, mono_not_found, color_entries, color_not_found, len(rows))
    write_choices(choices)
    say(f"wrote {INCLUDE.relative_to(ROOT)} and {CHOICES.relative_to(ROOT)}")
    return fits


def holds(folder, say):
    """The 12 choices: for each set of buttons held, the colours, the same in each game run."""
    rows = reports(folder)
    by_game = defaultdict(dict)
    for r in rows:
        by_game[r["game"]][r["held"]] = palettes(r["fields"])
    games = list(by_game.values())
    if not games:
        say(f"{folder}: no reports")
        return None
    auto = [g[0] for g in games]
    found = {}
    for held in sorted(games[0], key=lambda h: (bin(h).count("1"), h)):
        results = {g.get(held) for g in games}
        if len(results) != 1 or all(g[held] == a for g, a in zip(games, auto)):
            continue
        result = next(iter(results))
        found.setdefault(result, held)
    say(f"choices: {len(found)} sets of colours that held buttons give in each of {len(games)} games")
    named = []
    for result, held in sorted(found.items(), key=lambda item: order(item[1])):
        combo = "+".join(n for i, n in enumerate(BUTTONS) if held >> i & 1)
        if combo not in NAMES:
            say(f"    no name for {combo}")
            return None
        named.append((NAMES[combo], combo, result))
    return named


def order(held):
    """Up, left, down and right, each alone, then with A, then with B."""
    pad = [b for b in (2, 1, 3, 0) if held >> b & 1][0]
    face = 1 if held & 0x10 else 2 if held & 0x20 else 0
    return ([2, 1, 3, 0].index(pad), face)


def write_include(distinct, index, default, times, late, mono_entries, mono_nf, color_entries, color_nf, games):
    """compatibility.inc, for cgb.asm."""
    out = [
        "; Made by tools/compatibility.py from what the Color's own boot ROM was seen to leave at its",
        f"; hand-off in {games} games (docs/hw/boot.md). Not to be changed by hand: run it again.",
        "",
        "; Times are in M-cycles. DIV_*: the divider's counter / 4 at the hand-off. PPU_*: where the",
        "; screen is then, after the start of line 144.",
    ]
    for (mode, cls), (div, ppu) in sorted(times.items()):
        out.append(f"DEF {mode.upper()}_DIV_{cls.upper()} EQU {div}")
        out.append(f"DEF {mode.upper()}_PPU_{cls.upper()} EQU {ppu}")
    out += [
        "; Nintendo's games: a header that is not in the table, with licensee $01.",
        f"DEF MONO_DIV_NOT_FOUND EQU {mono_nf[1]}",
        f"DEF MONO_PPU_NOT_FOUND EQU {mono_nf[2]}",
        f"DEF COLOR_DIV_NOT_FOUND EQU {color_nf[0]}",
        "; What licensee $33 with \"01\" adds to the divider of Nintendo's games.",
        f"DEF NINTENDO_33_LATER EQU {late}",
        "; The colours of a game whose header is not in the table, as indices into Palettes.",
        f"DEF DEFAULT_BG EQU {index[default[0]]}",
        f"DEF DEFAULT_OBJ0 EQU {index[default[1]]}",
        f"DEF DEFAULT_OBJ1 EQU {index[default[2]]}",
        f"DEF MONO_KEYS EQU {len(mono_entries)}",
        f"DEF COLOR_KEYS EQU {len(color_entries)}",
        "; An entry for any fourth letter has this bit in its first index.",
        "DEF ANY_LETTER EQU $80",
        "",
        "; Each palette: 4 colours, RGB555.",
        "MACRO compatibility_palettes",
    ]
    for p in distinct:
        out.append("    dw " + ", ".join(f"${w:04X}" for w in p))
    out += [
        "ENDM",
        "",
        "; Nintendo's games for the monochrome models: the title's sum, its fourth byte, the",
        "; background's and the two objects' palettes (indices), the divider and the screen.",
        "MACRO compatibility_mono_keys",
    ]
    for s, l, (p, div, ppu) in mono_entries:
        any_bit = "ANY_LETTER | " if l is None else ""
        out.append(f"    db ${s:02X}, ${0 if l is None else l:02X}, {any_bit}{index[p[0]]}, {index[p[1]]}, {index[p[2]]}")
        out.append(f"    dw {div}, {ppu}")
    out += [
        "ENDM",
        "",
        "; Nintendo's games for the Color: the title's sum, its fourth byte (or ANY_LETTER) and the",
        "; divider.",
        "MACRO compatibility_color_keys",
    ]
    for s, l, (div,) in color_entries:
        out.append(f"    db ${s:02X}, ${0 if l is None else l:02X}, {'ANY_LETTER' if l is None else 0}")
        out.append(f"    dw {div}")
    out += ["ENDM", ""]
    INCLUDE.write_text("\n".join(out), encoding="utf-8")


def write_choices(choices):
    """choices.rs, for the core."""
    out = [
        "//! The colours that a player can choose for a game made for the monochrome models, as the Color",
        "//! offers them by buttons held at power on (`docs/hw/boot.md`). Made by `tools/compatibility.py`",
        "//! from what the Color's own boot ROM was seen to leave in palette memory: not to be changed by",
        "//! hand.",
        "",
        "/// A set of colours: the background's 4 and each object palette's 4, RGB555, lightest first as",
        "/// the console has them.",
        "#[derive(Clone, Copy, Debug, PartialEq, Eq)]",
        "pub struct Colours {",
        "    /// What it is called.",
        "    pub name: &'static str,",
        "    /// The buttons that choose it on the console, while its boot ROM runs.",
        "    pub buttons: &'static str,",
        "    /// The background's palette.",
        "    pub background: [u16; 4],",
        "    /// The two object palettes.",
        "    pub objects: [[u16; 4]; 2],",
        "}",
        "",
        f"/// The {len(choices)} choices, in the order of their buttons: up, left, down and right, each alone,",
        "/// then with A, then with B.",
        f"pub static CHOICES: [Colours; {len(choices)}] = [",
    ]
    for name, combo, (bg, o0, o1) in choices:
        fmt = lambda p: "[" + ", ".join(f"0x{w:04X}" for w in p) + "]"
        out += [
            "    Colours {",
            f'        name: "{name}",',
            f'        buttons: "{combo}",',
            f"        background: {fmt(bg)},",
            f"        objects: [{fmt(o0)}, {fmt(o1)}],",
            "    },",
        ]
    out += [
        "];",
        "",
        "/// The choices' names, in the same order.",
        f"pub const NAMES: [&str; {len(choices)}] = [",
        *[f'    "{name}",' for name, _, _ in choices],
        "];",
        "",
    ]
    CHOICES.write_text("\n".join(out), encoding="utf-8")


def main(arguments):
    """Runs a command. Its status is 0 only when nothing is wrong."""
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    listing = commands.add_parser("cases")
    listing.add_argument("folder")
    listing.add_argument("--hold", action="store_true")
    listing.add_argument("--game", action="append", default=[], help="for --hold: a zip of the folder; more than one can be given (the first zip)")
    writing = commands.add_parser("make")
    writing.add_argument("out", nargs="+")
    writing.add_argument("--holds", required=True)
    options = parser.parse_args(arguments)
    if options.command == "cases":
        return cases(options)
    return 0 if make(options) else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
