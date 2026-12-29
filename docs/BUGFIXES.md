# Bugs of the original that are fixed

These are fixed in every setting, **Original** included. The numbers are those the code's
comments use (`BF-n`).

| BF | Where | What went wrong |
|---|---|---|
| 1 | Battles | An attack begun on the frame right after being hit was cancelled and its stamina lost. |
| 3 | Fire Elemental | A nova that caught nobody stayed armed: the next fire ball burned anyone nearby and did no harm itself. |
| 4 | Thief | Bouncing back after a stab near a wall could leave him stuck inside it for good. |
| 5 | Battles | Blood slid across the arena as the view moved. |
| 6 | Teleport Trap | With no free tile nearby the game would hang. |
| 7 | Computer | A unit seeing an enemy out of reach set off for the top left corner instead. |
| 8 | Computer | Waypoints were never struck off, so it kept the same five all game. |
| 9 | Computer | Units with moves left always thought they were stuck, and felt along walls. |
| 10 | Computer | With one enemy covered, it sent no squads after any other. |
| 11 | Computer | Frozen units and rocks were mistaken for other things. |
| 12 | Computer | Its search for a way round obstacles went wrong on the second side. |
| 13 | Computer | The first player's Seers looked for traps on their own side of the board. |
| 14 | Computer | Units whose tile was taken or impassable were lost while placing its army, and the game could hang. |
| 15 | Computer | Its Orb Keeper got none of the Orb's bonuses. |
| 16 | Board | Enemy moves were shown or hidden as a whole; now you see the part within your army's sight. |
| 17 | Board | You were not shown what a Fire Elemental's nova or a Demon's scream did to your units. |
| 18 | Board | Nor what a Wizard's spell did. |
| 19 | Board | The view went to any trap sprung anywhere, revealing who was caught. |
| 20 | Orders | A unit under orders could walk over an unseen enemy and wipe it off the board. |
| 21 | Orders | Giving an insane unit a new order left it insane for good. |
| 22 | Sound | Water and wind stayed silent after a fight. |
| 23 | Sound | The Phantom's attack played the wrong sound. |
| 24 | Wizard | With a foe at hand, the shot started beyond them and locked the Wizard out of casting. |
| 25 | Computer | With exactly the price of an attack, a caster flickered between attacking and retreating. |
| 26 | Fire Elemental | A walking one stopped dead about once a second. |
| 28 | Walking | Paths round water zigzagged where two straight runs would do. |
| 29 | Illusionist | An illusion appeared beyond a foe at hand and missed. |
| 30 | Computer | It aimed straight at invisible Phantoms. |
| 31 | Conjurer | What he called up passed through a foe at hand. |
| 32 | Computer | It counted unseen Phantoms when deciding to turn to stone or go nova. |
| 33 | Computer | It shot, charged and sent waves into trees and rocks. |
| 34 | Battles | Fast shots could jump over a foe, mostly on diagonals. |
| 35 | Battles | Only six of each terrain's ten arenas were ever used. |
| 36 | Music | One of the four board pieces was never played; another played twice in its place. |
| 37 | Conjurer, Illusionist | Calling a creature onto an enemy's trap did nothing, which gave the trap away. Now it goes off under the creature. |
| 38 | Computer | It never called a creature onto a trap, not even one it could not know of. |
| 39 | Vampire | Killed while frozen, it left its zombies standing. |
| 40 | Illusionist | When he could not keep up one illusion, the next creature cost nothing that turn. |
| 41 | Vampire | Losing a zombie was sometimes not counted, which left it healing too much, or a conjured one free to keep. |
| 42 | Board | A frozen unit that was poisoned never thawed. |
| 43 | Orders | A unit that could get no closer to its goal paced to and fro and wasted its moves. |
| 44 | Insanity trap | Its victim could be sent somewhere it could never reach, and so stay insane for good. |
| 45 | Saving | A game saved without a name went into a slot still called empty, and could not be loaded. Armies looked lost the same way. |
| 46 | Battles | When both struck on the same frame and the attacker's blow landed, the defender's landed too, from any distance. |
| 47 | Wraith | A one-handed blow showed it standing for a moment between reaching out and drawing back. |
| 48 | Computer's Orc | It never thrust as long as it could pay for a swing. |
| 49 | Maps | The first tree or rock of every map was missing, and one could walk through where it should be. |
| 50 | Moves per turn | With none left one could still teleport, and after that move without limit until the turn ended. |
