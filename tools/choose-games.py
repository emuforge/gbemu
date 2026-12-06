#!/usr/bin/env python3
# Makes apps/gbemu-lab/games.tsv from what `gbemu-lab identify FOLDER` prints for a No-Intro set of
# the Game Boy and one of the Game Boy Color, by No-Intro's tags in the files' names (the harness's
# guides/rules.md, "Games"). It reads only that text, and never a game.
#
#   target/release/gbemu-lab identify "GAME BOY FOLDER" > gb.txt
#   target/release/gbemu-lab identify "GAME BOY COLOR FOLDER" > gbc.txt
#   tools/choose-games.py gb.txt gbc.txt apps/gbemu-lab/games.tsv kept-names.txt
#
# kept-names.txt has each release with its file's name, and the files left out with the reason, to
# look over. It prints how many there are of each. A title's id and its releases never change once
# they are published: run this only for a new list, and add a release to the list by hand after.
import re
import sys
import unicodedata

HEADER = """\
# The releases that the lab runs (forge-sweep's games.rs has the format), of the Game Boy and the
# Game Boy Color in one list. What identifies a game is the SHA-1 of its whole file: these
# cartridges have no header that a dumper added (`gbemu-lab identify FILE`).
# Retail games only (the harness's guides/rules.md): those that Nintendo licensed, sold while the
# consoles were, those that Nintendo wrote to cartridges in shops in Japan ("NP") among them.
# Prototypes, betas, demos, samples, kiosk and debug cartridges, unlicensed, aftermarket and pirate
# games, later re-releases (collections, Switch, Limited Run Games and other later publishers),
# programs (the Nintendo Power menu, test programs) and bad dumps are not here. Files with the same
# data are one release. Where both sets have a title's name, the Color's is another title: its id
# ends with `-gbc`, and its name with "(Game Boy Color)". Made from the owner's No-Intro files by
# tools/choose-games.py, with No-Intro's names and an article put first. It has no game data.
"""

# A tag, or a part of one between commas, that leaves the file out.
OUT = re.compile(
    r"^(beta.*|proto.*|possible proto|prototype|demo.*|sample|kiosk|debug|unl|pirate|aftermarket"
    r"|homebrew|test program|not for resale|unknown|switch|limited run games|retro-bit"
    r"|piko interactive|qubyte classics|.*virtual console|.*collection.*|disney classic games"
    r"|\d{4}-\d\d-[\dx]{2}|(january|february|march|april|may|june|july|august|september|october"
    r"|november|december), \d{4})$",
    re.I,
)
# Titles that are programs and not games: the Nintendo Power menu, test cartridges, organizers,
# translators, the Mobile Adapter's set-up, a fishing sonar and a cheat cartridge.
NOT_GAMES = re.compile(
    r"^(GB Memory Multi Menu|GB-Memory Multi Menu|Game Boy Aging Cartridge|InfoGenius .*"
    r"|Game Boy Controller Kensa Cartridge|Action Replay Pro"
    r"|Mary-Kate and Ashley - Pocket Planner|Mobile Trainer|Pocket Sonar)$",
    re.I,
)
REGIONS = {
    "USA", "Europe", "Japan", "Germany", "France", "Australia", "Spain", "Italy", "Brazil",
    "Korea", "World", "Canada", "Netherlands", "Sweden", "UK", "United Kingdom", "China", "Asia",
    "Taiwan", "Hong Kong",
}
LANGUAGES = re.compile(r"^([A-Z][a-z](-[A-Z]{2,3})?)(,[A-Z][a-z](-[A-Z]{2,3})?)*$")
# What the cartridge does, and not which release it is.
FEATURES = {"SGB Enhanced", "GB Compatible", "CGB+SGB Enhanced", "SGB Enhanced, GB Compatible"}


def slug(s):
    s = unicodedata.normalize("NFKD", s).encode("ascii", "ignore").decode().replace("'", "")
    return re.sub(r"[^a-z0-9]+", "-", s.lower()).strip("-")


def fit(name, most=120):
    """A name of at most `most` letters, as the database takes them: a longer one ends before the
    last " + " or " - " that fits (a multicart's list of games), or else the last space."""
    if len(name) <= most:
        return name
    cuts = [name[: most + 1].rsplit(sep, 1)[0] for sep in (" + ", " - ") if sep in name[: most + 1]]
    if not cuts and " " in name[: most + 1]:
        cuts = [name[: most + 1].rsplit(" ", 1)[0]]
    return max(cuts, key=len).rstrip() if cuts else name[:most]


def display(t):
    # "Legend of Zelda, The - Link's Awakening" -> "The Legend of Zelda - Link's Awakening"
    parts = t.split(" - ")
    m = re.match(r"^(.*), (The|A|An|Les|La|Le|Die|Der|Das|El|Il)$", parts[0])
    if m:
        parts[0] = f"{m.group(2)} {m.group(1)}"
    return fit(" - ".join(parts))


def read(path, color):
    for line in open(path, encoding="utf-8"):
        key, name = line.rstrip("\n").split("\t", 1)
        yield key, name, color


kept, left, seen = [], [], {}
for key, name, color in [*read(sys.argv[1], False), *read(sys.argv[2], True)]:
    stem = name[:-4] if name.lower().endswith(".zip") else name
    tags = re.findall(r"\(([^)]*)\)", stem)
    title = re.split(r" \(", stem, maxsplit=1)[0].strip()
    why = [t for t in tags if OUT.match(t) or any(OUT.match(p) for p in t.split(", "))]
    if "[" in stem:
        why.append("bad dump")
    if NOT_GAMES.match(title):
        why.append("not a game")
    if "[BIOS]" in stem.upper():
        why.append("bios")
    if why:
        left.append((name, why[0]))
        continue
    if key in seen:
        # Files with the same data are one release
        left.append((name, "same data as " + seen[key]))
        continue
    seen[key] = name
    kept.append((key, title, tags, name, color))

# A name that both sets have is two titles: the Color's is nearly always another game, such as a
# new Aladdin or Frogger. Its id ends with `-gbc`, and its name with "(Game Boy Color)".
both = {}
for key, title, tags, name, color in kept:
    both.setdefault(slug(display(title)), set()).add(color)

rows = []
for key, title, tags, name, color in kept:
    region = next((t for t in tags if all(r in REGIONS for r in t.split(", "))), "")
    extra = [t for t in tags if t != region and not LANGUAGES.match(t) and t not in FEATURES]
    tid, disp = slug(display(title)), display(title)
    if color and len(both[tid]) == 2:
        tid, disp = f"{tid}-gbc", f"{disp} (Game Boy Color)"
    rel = "-".join(filter(None, [slug(region)] + [slug(t) for t in extra] + [key[:8]]))
    rows.append((key, tid, rel, disp, name, color))
# An id has at most 64 letters, and with a release under 90 (forge-sweep's games.rs): a longer one
# ends at the last whole word that fits.
longest = {}
for key, tid, rel, disp, name, color in rows:
    longest[tid] = max(longest.get(tid, 0), len(rel))
short = {}
for tid, rel in longest.items():
    fit = min(64, 89 - 1 - rel)
    cut = tid if len(tid) <= fit else tid[: fit + 1].rsplit("-", 1)[0]
    if cut in short.values():
        sys.exit(f"{tid} and another title are both {cut} when shortened")
    short[tid] = cut
rows = [(key, short[tid], rel, disp, name, color) for key, tid, rel, disp, name, color in rows]
rows.sort(key=lambda r: (r[1], r[2]))

# One name for each title: the USA release's, else the first by region, and the others as aliases.
ORDER = ["usa", "world", "europe", "japan"]
names = {}
for key, tid, rel, disp, name, color in rows:
    rank = next((n for n, r in enumerate(ORDER) if rel.startswith(r)), len(ORDER))
    names.setdefault(tid, []).append((rank, disp))
chosen = {tid: min(all_)[1] for tid, all_ in names.items()}
aliases = {tid: "|".join(sorted({d for _, d in all_} - {chosen[tid]})) for tid, all_ in names.items()}

with open(sys.argv[3], "w", encoding="utf-8") as f:
    f.write(HEADER)
    for key, tid, rel, disp, name, color in rows:
        f.write(f"{key}\t{tid}\t{rel}\t{chosen[tid]}\t\t{aliases[tid]}\t\n")
with open(sys.argv[4], "w", encoding="utf-8") as f:
    for key, tid, rel, disp, name, color in rows:
        f.write(f"{'gbc' if color else 'gb'}\t{rel}\t{name}\n")
    for name, why in sorted(left):
        f.write(f"left out\t{why}\t{name}\n")

gb = sum(1 for r in rows if not r[5])
print(f"kept {len(rows)} releases ({gb} from the Game Boy's set, {len(rows) - gb} from the Color's)"
      f" of {len(names)} titles ({sum(1 for s in both.values() if len(s) == 2)} names in both sets); left out {len(left)}")
reasons = {}
for _, why in left:
    why = "same data" if why.startswith("same data") else why.lower()
    why = "dated" if why[0].isdigit() else why
    reasons[why] = reasons.get(why, 0) + 1
print("left out by reason:", sorted(reasons.items(), key=lambda x: -x[1]))
other = {}
for key, title, tags, name, color in kept:
    for t in tags:
        other[t] = other.get(t, 0) + 1
print("tags kept:", sorted(other.items(), key=lambda x: -x[1]))
