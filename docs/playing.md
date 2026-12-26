# Playing Virtua Fighter 4 Evolution

Virtua Fighter 4 Evolution runs its own high-level Rust fight rules (`game/src/rules`) on desktop,
Android and in the browser. Select it as MAIN GAME and convert its own disc; no Tekken disc is needed.
The frontend includes animated menus, character selection, Arcade courses, Versus with personal records,
Free Training and Command Training. On the keyboard, use the arrows to move, J to guard, K to punch,
L to kick and Enter to start or pause. On desktop, Android and web, use the stick or D-pad to move.

| Action | PlayStation | Xbox |
| --- | --- | --- |
| Confirm in menus | Cross or Circle | A or B |
| Go back in menus | Triangle or Square | Y or X |
| Guard | Square | X |
| Punch | Cross or Triangle | A or Y |
| Kick | Circle | B |
| Punch + guard | L1 | LB |
| Punch + kick | R1 | RB |
| Kick + guard | R2 | RT |
| Punch + kick + guard | L2 | LT |

Use Start to pause. In a Command Training demonstration, L2/LT and R2/RT select the previous and
next exercises. In Versus, each controller picks its own fighter. Press a guard, punch or kick button
to lock in. Select/Back cancels your choice if locked in, otherwise it opens your profile menu.
On the keyboard, Backspace opens the P1 profile menu and V opens P2's.

## Four players and online

In the main menu choose VS and press right. **4 PLAYERS / ONLINE** plays 2 vs 2 or a free-for-all at this
computer, and 1 vs 1, 2 vs 2 or a free-for-all online. The original game has none of these.

- **At this computer**: each controller takes a seat with any button; the computer plays the empty seats at
  the level chosen. The keyboard serves two players.
- **Online**: one player hosts a room and gives its code to the others, who choose JOIN A ROOM and type it.
  All need the same version of the game, a pak of the same disc and the same server. Each computer has one player.
  There is no public server: someone runs [`matchbox_server`](https://github.com/johanhelsing/matchbox) and all
  put its address (`ws://ADDRESS:3536`) in SERVER, or in OpenKumite's settings.
- At the table the directions choose a fighter, Kick moves to the next seat (in 2 vs 2 the first two seats are a
  team), Punch or Start says ready. When all are ready the match starts.
- After a match the host chooses REMATCH or CHARACTER SELECT. If a player leaves, the match ends and the others
  are back at the table.

From a command line: `--online host|join --room CODE [--name NAME] [--mode duel|teams|free] [--signal wss://SERVER]`.

## Controllers in a browser

In a browser, press a button with the game page active. If the browser reports an unmapped
controller, **Set Start** appears. Click it, release all buttons, then press and release the
button you want to use for Start. The browser remembers the choice for that controller model.
Click the prompt again to cancel. Unmapped pads use HID button order and support directional hats.

Android and the browser also have on-screen controls. On Android, using a gamepad hides
the touch buttons until the next tap. VF4 loads fighter and stage models in the background.
`--player`, `--opponent`, `--stage`, `--cpu`, `--vs` and `--training` select a direct fight.
It remains **alpha**: Quest, other training activities, original replay behavior and full audiovisual parity
are unfinished. Stage effects, facial gaze and some camera/lighting behavior still differ from the PS2 game.
In standalone VF4 and Cross-fight, Castle has falling snow, persistent tracks
and sprays of powder when fighters disturb the surface.
See [the VF4 audit](vf4_completion.md) for the implemented behavior and remaining work.
