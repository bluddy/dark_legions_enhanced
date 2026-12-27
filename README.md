# Dark Legions Enhanced

A remake in Rust of **Dark Legions** (Silicon Knights / SSI, 1994), the strategy game where
every attack on the board is fought out in real time. It reads the original game's art,
sounds and maps, and follows its rules, with its bugs fixed and a set of optional
improvements.

This is an unofficial fan project, not connected with the game's authors or publisher.
**You need your own copy of the original game.** None of its data files are included. It is
sold on [GOG](https://www.gog.com/en/game/dark_legions) and
[Steam](https://store.steampowered.com/app/2414360).

## Highlights

- **Four times the battlefields.** The original ships ten arenas for each of its six kinds of
  terrain but, by a bug, only ever uses six of them. All 60 are now fought on: 24 of them have
  never been seen in the game before.
- **A piece of music restored.** The longest track in the game, over seven minutes, was never
  played. It now takes its turn with the others on the board.
- **A map editor:** paint your own maps, or change copies of the original ones, and play them.
- **Gamepads** for the battles, one for each player.
- **The original's bugs fixed**, from walking into walls for good to computer players that
  got stuck: [the full list](docs/BUGFIXES.md).
- **Optional enhancements:** a wide, sharp board, sharp battles, shadows on the board, Fast
  Buy, network play over TCP and [more](docs/ENHANCEMENTS.md).

## Screenshots

### Sharp battles

With the fighters far apart, the whole arena is in view. The original shrinks it to half size;
Enhanced shows every pixel of it.

![The whole arena: a Wizard and an Orc far apart](docs/screenshots/battle-whole-arena.png)

Up close the view zooms in, as it always did. New are the colours in the stamina bars, which
show the best attack each fighter can afford: blue for the first, purple for the second, white
for the third.

![Close up: the Wizard and the Orc, with coloured stamina bars](docs/screenshots/battle-close-up.png)

### Fast Buy

Buy your army right on the board: pick a character from the bar and click where it goes. The
original buying screen is still there too.

![Buying and placing on the board in one screen](docs/screenshots/fast-buy.png)

### The wide board

More of the battlefield at once, drawn sharp, here with the grid on.

![The wide board view with several units](docs/screenshots/wide-board.png)

## Playing

1. Download the package for your system from the [releases page](../../releases) and unpack it.
2. Put the original game's data folder next to the program and name it `game`, or choose it
   with **Game Data Dir** in the launcher.
3. Run `dark-legions`.

`PLAY.txt` in the package has notes for each system.

The launcher's **Options** screen chooses between **Original** (as in 1994, bugs fixed),
**Enhanced**, and your own **Custom** mix. See [what is enhanced](docs/ENHANCEMENTS.md) and
[which bugs are fixed](docs/BUGFIXES.md).

## Two players

On one computer, set both players to Human on the setup screen. Over a network, one player
chooses **Link** on the main menu and hosts, and the other joins with the host's address
(TCP port 7777 by default; over the internet the host has to forward it). Both need the same
version. Network play is young: it has been tried between two copies on one computer.

## Controls

The mouse works the menus and the board. These are the default keys; the launcher's
**Key Bindings** screen changes any of them.

**In battle**

| | Move | Attacks | |
|---|---|---|---|
| Player 1 | `W` `A` `S` `D` or arrows | `Z` `X` `C` `V` `B` | `Esc` pauses |
| Player 2 (same computer) | `I` `U` `N` `O` | `P` `[` `]` `\` | |

Attack 3 is what the original did with both buttons at once. Attacks 4 and 5 are moves the
original had but never offered: two more Conjurer attacks, and a parry for the Orc and the
Berserker.

**With gamepads** (in battle only, so far): the first pad is player 1's and the second player
2's; playing alone, either will do. The d-pad or left stick moves, `A` and `B` are the two
attacks, `X` is both at once, `Y` and the right bumper are the added attacks, and `Start`
pauses. (Button names as on an Xbox pad.)

`Ctrl+S` saves a screenshot on any screen, into a `screenshots` folder.

**On the board:** arrows or `W` `A` `S` `D` look around, `Tab` next unit, `Space` end turn,
`C` special power, `T` disarm a trap, `G` `H` `J` `M` `X` standing orders, `F1` overhead
view, `F2` original view, `F5` save, `Esc` game menu. The right button shows a character.

**While placing your army:** click to put down; click your own character to select it and
again to take it back. With one selected, click a ring in the bar to give it, and right-click
to take it off. Right-click elsewhere for the looking glass. `R` starts again.

## Building

Needs [Rust](https://rustup.rs). On Linux also `libasound2-dev`, `libudev-dev` and
`pkg-config`.

```sh
cargo run --release
```

Run it from the repository's folder, with the game's files in `game/` there. `--help` lists
the command line options, and `--debug` adds the debug fight and jukebox to the launcher.

```sh
cargo test
```

Most tests read the original game's files from `../game`, next to this repository, and
fail without them. `cargo test -p dl-ai -p dl-net` needs none.

| Crate | What it holds |
|---|---|
| `dl-assets` | Readers for the original's file formats |
| `dl-sim` | The rules: board, units, movement, powers, traps, battles |
| `dl-ai` | The computer player |
| `dl-net` | The network protocol |
| `dl-app` | Window, drawing, sound, menus and launcher |

Comments in the code cite addresses in the original program, and notes named `DD-n` and
`BF-n`, which are in the two documents above.

## Releasing

Pushing a tag such as `v1.0.0` builds packages for Windows, Linux and macOS (Apple Silicon) and attaches
them to a release of that name.

## Licence

The code is under either of the [MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE)
licences, as you choose. The soundfont has [its own terms](soundfont/README.md). Dark
Legions and its contents belong to their owners.
