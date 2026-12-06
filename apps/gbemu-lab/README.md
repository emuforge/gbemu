# gbemu-lab (the compatibility lab)

Runs games without a window and with nobody looking, to find out what they do.
What it finds is published through
[gbemu-compatibility](https://github.com/emuforge/gbemu-compatibility) and shown
on [emuforge.org](https://emuforge.org/emulators/gbemu/compatibility/). The
[harness](https://github.com/emuforge/harness) runs it:

```
./harness library gb GAME-BOY-FOLDER GAME-BOY-COLOR-FOLDER
./harness sweep gbemu --jobs 8
./harness summary gbemu
./harness pack gbemu
```

```
cargo run --release -p gbemu-lab -- help
cargo test -p gbemu-lab
```

It is [forge](https://github.com/emuforge/forge)'s lab of stepped consoles
(`forge-sweep`), with what that needs to know of the Game Boy and the Game Boy Color: how a game is
read and which model starts it, the buttons, and what the header says of a cartridge. Every command
is forge's. It has no `unsafe`.

## Which games

`games.tsv` has the releases that it runs, of both consoles in one list. **A game is known by what is
in it, and not by its file's name:** by the SHA-1 of its data, in lower case. These cartridges have
no header that a dumper added, so it is the SHA-1 of the whole file (`gbemu-lab identify FILE`). So
everyone's results are about the same releases, and nothing that the
[rules](https://github.com/emuforge/harness/blob/main/guides/rules.md#games) leave out is run or
published. It has hashes and names, and no game data. The names are as in No-Intro's sets, with an
article put first ("The Legend of Zelda").

- **Games that Nintendo licensed, sold while the consoles were,** in every region, those that
  Nintendo wrote to cartridges in shops in Japan (Nintendo Power, "NP") among them.
- **Where both sets have a title's name, the Color's is a title of its own:** its id ends with `-gbc`
  and its name with "(Game Boy Color)", as nearly all of them are another game (Aladdin, Frogger,
  Paperboy).
- Not there: prototypes, betas, demos, samples, kiosk and debug cartridges, unlicensed, aftermarket
  and pirate games, later re-releases (collections, Switch and 3DS Virtual Console releases, Limited
  Run Games and other later publishers), programs (the Nintendo Power menu, test cartridges,
  organizers, translators, the Mobile Adapter's set-up, a fishing sonar, a cheat cartridge) and
  bad dumps.
- A title has one line for each release. Files with the same data are one release.
- An id has at most 64 letters, and with its release fewer than 90, as forge's list asks: a longer
  title's id ends at the last whole word that fits.
- To add a release, add its line: `gbemu-lab identify FILE` says what identifies it. Check that it
  was licensed and sold at retail when it was new. A title's id and its releases never change once
  they are published.

`tools/choose-games.py` made the list from what `identify` prints of the two No-Intro folders, by the
tags in the files' names, and says what it left out and why. It reads only that text, and never a
game:

```
target/release/gbemu-lab identify "GAME-BOY-FOLDER" > gb.txt
target/release/gbemu-lab identify "GAME-BOY-COLOR-FOLDER" > gbc.txt
tools/choose-games.py gb.txt gbc.txt games.tsv kept-names.txt
```

**Which model** is chosen as the app's Auto chooses it (`gbemu::auto_model`): the Game Boy Color for a
game whose header has bit 7 at $0143, as one made for the Color has, and the Game Boy (DMG) for the
others, each with gbemu's own boot program. A cartridge's battery RAM starts empty.

## What a run is

Each game runs in a process of its own for 60 of the console's seconds, without saves. Nothing is
pressed until four seconds after the first picture. Then Start and button 1 are pressed in turn. In
the second half it holds right and presses 1 and 2. **Start is the console's Start,** a button that
games read: it goes on through menus, and pauses only the games that make it. Button 1 is A, and
button 2 is B. Select is never pressed. The same build does the same each time, however many jobs
there are, except that a run can end early when the machine is far too slow.

| Outcome | What happened |
|---|---|
| `running` | it still ran at the end. The game can still be wrong in many ways, or stay on its first screen |
| `boot-error` | it could not be started: the file is larger than any cartridge |
| `crashed`, `hung` | the emulator failed |

The processor never stops the console, as one that locks up still shows frames, so there is no
`fatal`. A game that waits for something that never comes is `running`, even when it does nothing
more.

It measures no speed. **How far a game got is a stage, and each one has its evidence:**

| Stage | What shows it |
|---|---|
| `picture` | it showed a picture. That can be wrong, or only a message |
| `responds` | **the controls change the picture.** Every five seconds, the lab goes on from the same state for one second without buttons, and with each of two. The console always does the same, so whatever differs is what the buttons did. It tries left and right first, then up and down, and then A and Start. Only the dots that are not the same in all runs are compared, and forge decides whether that is a proof. Then the run goes on from that state, as if nothing was measured. It can be in a menu |
| `in-game` | the same **with directions**, and an agent or a person saw that it was measured in the game. The lab keeps that picture as `control.jpg` |
| `playable` | **it was run to its end by a movie, and an agent or a person saw that ending.** The lab does not play movies back yet |

What was seen is noted with `./harness vouch gbemu FILE --by agent`, before `pack`.

A folder of `--out` (`local/lab`) has a run's record and its pictures, and nothing of the file that
the game was in. `pack` writes what is to be published: the results, at most two small pictures of
each release, and `titles.json` with the titles that the database does not have yet. **Results need
no pictures.**

## What the core found, and whether it runs the same

Each run also leaves forge's `notes.json` in its folder. It is not published, and `pack` leaves it
out:

- `game`: what identifies the game;
- `states`: a hash (FNV-1a, 64 bits) of the console's whole savestate after every second, of the run
  itself and not of the runs that measure the controls. Two sweeps of the same build give the same;
- `loaded` and `found`: the model, and what the header says: the cartridge's type at $0147 (its
  mapper, and whether it has RAM, a battery, a clock or a rumble motor), the byte at $0143 for the
  Color, whether it uses the Super Game Boy, the size of the battery save, whether the header's
  checksum at $014D is right, and whether the file is as large as $0148 says. A run whose checksum is
  wrong, which the console's own boot program would refuse and gbemu's does not, or whose file is not
  that size, is one to look at (`look`).

```
gbemu-lab notes --out DIR           # the runs to look at: game, run, outcome, notes, name
gbemu-lab notes --out DIR --all     # every run
gbemu-lab steady GAME... --seconds 30
```

`steady` runs each game in the list twice from power on with the same buttons, and once more from a
state saved halfway that is loaded into a console that was just turned on, and compares the hash of
the state at every second, and that the loaded state saves back the same. It says the first second
that differs, and fails when one does.
