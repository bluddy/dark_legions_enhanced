# What is different from the original

## Options

The launcher's **Options** screen has three settings. **Original** turns all of these off,
**Enhanced** turns them on, and changing any one gives **Custom**, which is kept while you
try the other two. A new installation is Original.

| Option | What it does | In Enhanced |
|---|---|---|
| Battle new balance (DD-7) | See below | on |
| Board view: wide (DD-10) | 14x14 tiles instead of 7x7; the mouse wheel zooms | on |
| Far battle view: sharp (DD-9) | Fighters far apart are shown at full detail, not halved | on |
| Stamina colours (DD-12) | The stamina bar shows which attacks can be afforded | on |
| Hit blood | Every shot that does harm draws blood (the original: only the Thief's knife) | on |
| Shadows | Figures and trees on the board cast a shadow like the one painted on the rocks | on |
| Board speed | Walks, powers and traps on the board at 1x, 1.5x, 2x or 3x | 3x |
| Drawn hitboxes (DD-5) | Blows land where the pictures touch, not in fixed boxes | off |

**Drawn hitboxes** still need adjusting, and the computer player does not yet judge its
distances by them.

In a network game the host's rules (balance and hitboxes) apply to both.

### Battle new balance

- **Volleys:** you can fire again as soon as your attack is over, without waiting for the
  last shot to land.
- **Vampire:** his beam has a cooldown of about a second. Over a tree, rock or water he
  loses the stamina he would have gained.
- **Stun and freeze:** they never last less than about 3.6 seconds; strength above 6 no
  longer shortens them.
- **Teleport:** the Illusionist always lands far from both his start and his foe.
- **Turning while walking** keeps your stride.
- **Seer:** swings twice as fast; her spell also blinds for a few seconds, and scrambles the
  directions in opposite pairs; her staff does far more damage.
- **Thief:** the somersault is taken apart into a knife (button 1), a quick double stab
  (button 2) and a back-flip that goes over rocks and most foes (both).
- **Costs:** Wizard's freeze 13 (was 15), Seer's blinding 10 (20), Vampire's beam 12 (5),
  his tongue 2 a round (4), Demon's breath 12 (9). The tongue takes 5 life a round (10) and
  gives 4.
- **Power:** Illusionist's bolt 4 (1), Conjurer's greater attack 7 (5), Templar's Destroy
  8 (5).
- **Timing:** the Templar's swing and Destroy and the Thief's knife wind up in half the
  time; several other blows are quicker, and the Seer, Templar and Thief set off sooner.
  The Conjurer's greater attack and Destroy are not stopped by blows.

## Always there

These are not switches.

- **All the arenas:** ten for each terrain, where the original's bug allows six (see
  [bug 35](BUGFIXES.md)). 24 arenas are seen for the first time.
- **Fast buy** on the setup screen buys your army directly on the board (DD-13), with
  prices, your gold and an army list. **Buy** is the original's buying screen.
- **Placing:** large pictures of everything; click a character to see its rings, and add or
  take them off; a looking glass to examine your characters; your traps always show.
- The **looking glass stays in hand** on the board until you put it down.
- **A status line** for what happens often, such as an enemy coming into sight or an order being
  confirmed. The original stops for a box each time (DD-15).
- **Coloured names** in the army list: Orb keeper cyan, illusion violet, conjured green,
  wearing a ring white (DD-11).
- **The fight goes on** while the view zooms; the original stops it (DD-16).
- **Network play** over TCP instead of modem or serial cable, with rollback in battles
  (DD-2, DD-4).
- **Map editor:** paint your own maps, or change copies of the original ones, from the launcher.
  In a network game the host's map is sent to the other player.
- **All the music:** the longest piece, which the original never plays, is in the board's
  rotation (see [bug 36](BUGFIXES.md)).
- **Gamepads** in battles, one for each player: d-pad or left stick to move, `A` and `B` to
  attack, `X` both at once, `Y` and the right bumper the added attacks, `Start` to pause.
- **Screenshots:** `Ctrl+S` on any screen.
- **Launcher** with key bindings, a choice of soundfont or FM music, and, with `--debug`,
  a debug fight between any two characters and a jukebox.
