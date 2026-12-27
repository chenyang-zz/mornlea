# Gameplay

See the [README](../README.md) to build and launch Mornlea, and [compatibility.md](compatibility.md) for wire and save rules.

## Controls

| Input | Action |
| --- | --- |
| `W`, `A`, `S`, `D` | Move |
| Double-tap `W` | Sprint forward |
| Hold Left Shift | Sneak |
| Space | Jump, or hold to swim up |
| Move mouse | Look |
| Hold left mouse button | Mine, attack in melee, or draw a bow (release to shoot) |
| Right mouse button | Use target or held item, or hold to eat |
| `1` to `9` | Select a hotbar slot |
| `E` | Open inventory or close the active crafting or container panel |
| `Q` | Drop one item from the selected hotbar slot |
| Enter | Open chat or send a message |
| Backspace | Delete a character in chat |
| Tab | Release or recapture the mouse during play |
| `F5` | Cycle first person, third person behind, and third person front |
| Esc | Close the active panel, cancel chat, or toggle the pause menu |
| `F3` | Toggle the debug panel when launched with `--dev` |

## Inventory and crafting

Open your inventory for a 2x2 crafting grid. Place a workbench and right-click it for a 3x3 grid. Arrange materials in the pattern below, then click the output slot to craft one batch.

To move a full stack, drag it or left-click the source and destination slots in order. After selecting a source stack, right-click the destination to move half, or Shift-right-click to move one item. Shift-left-click a slot to quick-move its stack. The server validates every inventory move.

| Output | Pattern |
| --- | --- |
| 4 oak planks | 1 oak log |
| 4 sticks | 2 oak planks in a vertical column |
| 1 workbench | 2x2 square of oak planks |
| 1 stone or iron pickaxe | Top row of 3 stone or 3 iron ingots with 2 sticks down the center |
| 1 stone or iron hoe | 2 stone or 2 iron ingots in the left column with 2 sticks in the right column |
| 1 wood, stone, or iron sword | 2 oak planks, 2 stone, or 2 iron ingots above 1 stick in a column |
| 4 torches | 1 coal above 1 stick |
| 1 furnace | 3x3 ring of stone with an empty center |
| 1 chest | 3x3 ring of oak planks with an empty center |
| 3 wood doors | 2 columns of 3 oak planks each |
| 1 loaf of bread | 3 wheat in a horizontal row |
| 1 bed | Top row of 3 wheat, empty middle row, bottom row of 3 oak planks |
| 1 bucket | 2 iron ingots in the top corners and 1 centered below them |
| 2 arrows | 1 gravel above 1 stick |

## Materials, smelting, and shelter

When a new world is created, the server searches for dry land in the Overworld because the origin may lie in ocean water. Oak logs grow in forests. Trees are sparse on snowy plains, and snow can settle on oak canopies in cold forests.

New players start with an empty inventory. Mine oak logs and stone by hand, craft planks, sticks, and a workbench, and make a stone pickaxe to mine coal and raw iron ore.

Right-click a furnace to open it. Burn coal to smelt raw iron into ingots, sand into glass, clay into bricks, or raw beef into cooked beef. Craft iron ingots into tools, armor, and buckets. Right-click a chest for 27 shared storage slots. Hold Left Shift while placing blocks against a workbench, chest, or furnace.

Doors require two clear vertical cells. Beds require two clear side-by-side cells with solid blocks underneath. See [status.md](status.md) for current desktop input coverage.

## Farming, food, combat, and respawn

Break short grass for a chance to collect wheat seeds. Right-click dirt or grass with a hoe to till farmland. Plant wheat seeds, potatoes, or carrots on farmland near water with open sky overhead. Use bone meal to advance crop growth, or break mature crops to harvest them.

Hold right-click with food selected when your hunger bar is below full. Eat bread from wheat or cooked beef from cattle. Monitor your oxygen bar underwater.

Nightwalkers close in for melee attacks. Bone throwers attack at range and can drop bows. Keep arrows in your inventory to shoot a bow. Right-click an iron armor piece to equip it.

On death, you drop carried items and equipped armor. Any items that do not fit as world drops stay in your inventory. You respawn with full health and hunger at the world spawn or an intact bed respawn point.

## Companions

When companions are configured on the server, open chat and type `@name command`. Use the companion's exact case-sensitive name followed by a request to go to a location, follow, mine, or place blocks (`go_to`, `follow`, `mine`, and `place`). Each companion executes one task at a time and posts status updates in chat. Send `@name stop` to end an active follow task. See [configuration.md](configuration.md) to configure companions.

## Pausing, difficulty, and saving

Worlds run in `peaceful`, `normal`, or `hard` difficulty. Esc pauses a local world. On a TCP server, the world keeps ticking while the pause menu is open. Stop the server cleanly or exit play normally to flush saves. See [server.md](server.md) for server setup and backup workflows.
