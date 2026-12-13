---
doc_id: gameplay-guide
doc_revision: 2026-12-13.1
language: en
counterpart: gameplay.zh.md
---
# Player guide

English · [简体中文](gameplay.zh.md)

See the [README](../../README.md) to start the game and the [compatibility matrix](compatibility.md) for save and client versions.

## Controls

| Input | Action |
| --- | --- |
| `W`, `A`, `S`, `D` | Move |
| Double-tap `W` | Sprint forward |
| Hold Left Shift | Sneak |
| Space | Jump. Hold to swim up. |
| Move the mouse | Look |
| Hold left mouse button | Mine, attack in melee, or draw a bow. Release to shoot. |
| Right mouse button | Use the target or held item. Hold to eat. |
| `1` to `9` | Select a hotbar slot |
| `E` | Open inventory or close the current crafting or container panel |
| `Q` | Drop one item from the selected hotbar slot |
| Enter | Open chat or send the message |
| Backspace | Delete a character in chat |
| Tab | Release or recapture the mouse in play |
| `F5` | Cycle first person, third person from behind, and third person from the front |
| Esc | Close the current panel or cancel chat. Otherwise open or close the pause menu. |
| `F3` | Toggle the debug panel with `--dev` |

## Inventory and crafting

Open your inventory for a 2×2 crafting grid. Place a workbench and right-click it for a 3×3 grid. Move materials into the shown shape, then click the output to craft one batch.

To move a whole stack, drag it or left-click the source and destination in order. After selecting the source, right-click the destination to move half or Shift-right-click to move one item. Shift-left-click a slot to quick-move its stack.

| Output | Shape |
| --- | --- |
| 4 oak planks | 1 oak log |
| 4 sticks | 2 oak planks in a column |
| 1 workbench | 2×2 square of oak planks |
| 1 stone or iron pickaxe | Top row of 3 stone or 3 iron ingots, with 2 sticks down the center |
| 1 stone or iron hoe | 2 stone or 2 iron ingots in the left column, 2 sticks in the right column |
| 1 wood, stone, or iron sword | 2 oak planks, 2 stone, or 2 iron ingots above 1 stick in a column |
| 4 torches | 1 coal above 1 stick |
| 1 furnace | 3×3 ring of stone with the center empty |
| 1 chest | 3×3 ring of oak planks with the center empty |
| 3 wood doors | 2 columns of 3 oak planks each |
| 1 loaf of bread | 3 wheat in a row |
| 1 bed | Top row of 3 wheat, empty middle row, bottom row of 3 oak planks |
| 1 bucket | 2 iron ingots in the top corners and 1 centered below them |
| 2 arrows | 1 gravel above 1 stick |

## Materials and shelter

When you create a world, the server looks for dry land in the Overworld. The origin can be in the ocean. Look for oak logs in forests. Trees are scarce on snowy plains, and snow can settle on oak crowns in cold forests.

New players start with an empty inventory. With an empty hand, mine oak logs and stone. Make planks, sticks, and a workbench, then craft a stone pickaxe to collect coal and raw iron from ore.

Right-click a furnace to open it. Use coal as fuel to smelt raw iron into ingots, sand into glass, clay into bricks, or raw beef into cooked beef. Use iron ingots for tools, armor, and buckets. Right-click a chest for 27 shared storage slots. Hold Left Shift to place blocks against a workbench, chest, or furnace.

Doors need two clear vertical spaces. Beds need two clear spaces side by side, each with solid support. See [known limitations](limitations.md) for desktop interactions.

## Food, combat, and respawn

Clear short grass for a chance to find wheat seeds. Right-click dirt or a grass block with a hoe to till it. Plant wheat seeds, potatoes, or carrots on farmland. Keep farmland near water with open sky above the crop so it can grow. Use bone meal to advance growth or break a mature crop to harvest it.

Hold right-click with food selected when your hunger bar is below full. Craft bread from wheat or cook beef from cattle in a furnace. Watch your oxygen underwater.

Nightwalkers close in for melee attacks. Bone throwers attack at range and can drop a bow. Keep arrows in your inventory to shoot. Right-click with an iron armor piece selected to equip it.

If you die, you drop carried items and equipped armor. If there is no room for more drops, leftover items stay with you. You respawn with full health and hunger at the world spawn or at an available bed respawn point.

## Companions

If the server has companions configured, open chat and enter `@伙伴名 指令`. Replace `伙伴名` with the companion's exact, case-sensitive name and `指令` with a request to go somewhere, follow, mine, or place blocks. Tasks run one at a time per companion. Use `@伙伴名 停止` to end an ongoing follow task. Task updates appear in chat. [Companion configuration in Chinese](configuration.md).

## Pausing and saving

Esc pauses a local world. On a LAN server, the world keeps running while the pause menu is open. Return to the main menu or close the game normally to save and exit a local world. The default local save directory is `worlds/default`. [LAN server setup and difficulty options](lan-server.md).
