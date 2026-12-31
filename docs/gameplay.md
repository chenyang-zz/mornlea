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
| `Q` | Drop one item from the selected hotbar slot (or hovered container slot; `Ctrl+Q` drops a full stack) |
| `Enter` or `T` | Open chat or send a message |
| Backspace | Delete a character in chat |
| Tab | Release or recapture the mouse during play |
| `F1` | Toggle HUD visibility |
| `F5` | Cycle first person, third person behind, and third person front |
| Esc | Close the active panel, cancel chat, or toggle the pause menu |
| `F3` | Toggle the debug panel when launched with `--dev` |

## Inventory and crafting

Open your inventory for a 2x2 crafting grid. Place a workbench and right-click it for a 3x3 grid. Arrange materials in the pattern below, then click the output slot to craft one batch.

To move a full stack, left-click the source and destination slots in order. Right-click a slot to pick up half or place one item. Shift-left-click a slot to quick-move its stack, double-click to collect matching stacks, or press `1` to `9` over a slot to swap with that hotbar slot. The server validates every inventory move.

| Output | Pattern |
| --- | --- |
| 4 wood planks | 1 oak, birch, spruce, jungle, or acacia log |
| 4 sticks | 2 wood planks of any species in a vertical column |
| 1 workbench | 2x2 square of wood planks of any species |
| 1 wooden, stone, iron, gold, or diamond pickaxe | Top row of 3 oak planks (wooden), cobblestone, cobbled deepslate, stone, iron ingots, gold ingots, or diamonds with 2 sticks down the center |
| 1 wooden, stone, iron, gold, or diamond hoe | 2 oak planks (wooden), cobblestone, cobbled deepslate, stone, iron ingots, gold ingots, or diamonds in the top row with 2 sticks down the right column |
| 1 wooden, stone, iron, gold, or diamond sword | 2 wood planks of any species (wooden), cobblestone, cobbled deepslate, stone, iron ingots, gold ingots, or diamonds above 1 stick in a column |
| 1 wooden, stone, iron, gold, or diamond shovel | 1 oak plank (wooden), cobblestone, cobbled deepslate, stone, iron ingot, gold ingot, or diamond above 2 sticks in a column in a 3x3 workbench grid |
| 1 wooden, stone, iron, gold, or diamond axe | 2 oak planks (wooden), cobblestone, cobbled deepslate, stone, iron ingots, gold ingots, or diamonds on the top row plus 1 on the middle-left above 2 sticks in the center column |
| 1 shears | 2 iron ingots placed diagonally |
| 1 flint and steel | 1 iron ingot and 1 flint in any arrangement |
| 4 torches | 1 coal above 1 stick |
| 1 furnace | 3x3 ring of cobblestone, cobbled deepslate, or stone with an empty center |
| 1 chest | 3x3 ring of wood planks of any species with an empty center |
| 3 wood doors | 2 columns of 3 wood planks of any species each |
| 1 loaf of bread | 3 wheat in a horizontal row |
| 1 melon | 3x3 grid of 9 melon slices |
| 1 bed (16 colors) | Top row of 3 matching colored wool above 3 wood planks of any species (white bed also accepts 3 wheat, empty middle row, 3 wood planks) |
| 1 or 2 dyed wool | 1 white wool beside a pigment source (`dandelion`, `poppy`, `blue_orchid`, `allium`, `azure_bluet`, `oxeye_daisy`, `cornflower`, `lapis_lazuli`, `cactus`, `coal`, or `brown_mushroom`), or 2 primary wool colors side by side for secondary colors (`orange`, `lime`, `pink`, `gray`, `cyan`, `purple`) |
| 1 sandstone | 2x2 square of sand |
| 1 mineral block / 9 items | 3x3 grid of coal, iron ingots, copper ingots, gold ingots, redstone, lapis lazuli, or diamonds to pack, or 1 block to unpack |
| 9 iron nuggets / 1 iron ingot | 1 iron ingot to unpack, or 3x3 grid of iron nuggets to pack |
| 1 lantern | 3x3 ring of 8 iron nuggets around 1 torch |
| 1 campfire | 3 sticks in a top-and-sides arch, 1 coal in the center, and 3 wood logs of any species on the bottom row |
| 1 glowstone | 2x2 square of glowstone dust |
| 3 paper | 1 horizontal row of 3 sugar cane in a 3x3 workbench grid |
| 1 book | 2x2 square of 3 paper and 1 leather |
| 1 bookshelf | Top and bottom rows of 3 wood planks of any species around 3 books in the middle row |
| 1 enchanting table | 1 book top-center, 2 diamonds flanking 1 obsidian in the middle row, and 3 obsidian across the bottom row |
| 1 anvil | 3 iron blocks across the top row, 1 iron ingot in the center, and 3 iron ingots across the bottom row |
| 1 barrel | 2 vertical columns of 3 wood planks of any species with 1 oak slab top-center and 1 oak slab bottom-center |
| 1 composter | 3x3 U-shape of 7 oak slabs |
| 3 oak signs | Top 2 rows of 3 wood planks of any species above 1 stick bottom-center |
| 1 bow | 3 sticks in a curved column beside 3 string (or 3 white wool) in a 3x3 workbench grid |
| 1 white wool | 2x2 square of 4 string |
| 1 shield | 6 oak planks and 1 iron ingot top-center (336 durability) |
| 1 bucket | 2 iron ingots in the top corners and 1 centered below them |
| 4 leather, iron, gold, or diamond armor pieces | Standard helmet (5 materials), chestplate (8), leggings (7), and boots (4) shapes (chainmail armor is intentionally uncraftable) |
| 3 bone meal | 1 bone |
| 4 arrows | 1 flint above 1 stick above 1 feather in a vertical column in a 3x3 workbench grid |
| 4 oak or cobblestone stairs | 3x3 right-triangle of 6 oak planks or cobblestone |
| 6 oak or cobblestone slabs | 1 horizontal row of 3 oak planks or cobblestone in a 3x3 workbench grid |
| 3 oak fences | 2 rows of plank, stick, plank in a 3x3 workbench grid |
| 1 oak fence gate | 2 rows of stick, plank, stick in a 3x3 workbench grid |
| 2 oak trapdoors | 2 horizontal rows of 3 oak planks in a 3x3 workbench grid |
| 3 ladders | 3x3 H-shape of 7 sticks in a workbench grid |
| 6 cobblestone walls | 2 horizontal rows of 3 cobblestone in a 3x3 workbench grid |
| 16 glass panes | 2 horizontal rows of 3 glass blocks in a 3x3 workbench grid |
| 16 iron bars | 2 horizontal rows of 3 iron ingots in a 3x3 workbench grid |
| 3 white carpets | 2 white wool side by side |
| 8 white concrete powder | 1 bone meal, 4 sand, and 4 gravel in any arrangement in a 3x3 workbench grid |
| 1 TNT | 5 gunpowder and 4 sand or red sand in a 3x3 checkerboard (gunpowder in the corners and center) |
| 1 redstone torch | 1 redstone above 1 stick |
| 1 jack o'lantern | 1 pumpkin above 1 torch |
| 4 soul torches | 1 coal above 1 stick above 1 soul soil in a 3x3 workbench grid |
| 1 soul lantern | 3x3 ring of 8 iron nuggets around 1 soul torch |
| 1 soul campfire | 3 sticks in a top-and-sides arch, 1 soul soil in the center, and 3 wood logs of any species on the bottom row |
| 1 redstone lamp | 4 redstone surrounding 1 glowstone in a plus pattern in a 3x3 workbench grid |

## Materials, smelting, and shelter

When a new world is created, the server uses the configured preset (`default` or `flat`) and seed (see [server.md](server.md)). Classic `flat` worlds generate bedrock at `y = -64`, two dirt layers at `y = -63..=-62`, grass at `y = -61`, and air above with `Plains` biomes, no water, caves, ores, or vegetation, and spawn anchored at chunk `(0, 0)`. When `--bonus-chest true` is set on world creation, the server deterministically places one chest and adjacent standing torches inside the spawn anchor chunk on top of a solid non-log, non-leaf column (leaving the spawn corner clear). The chest contains nine randomized slots: one stone pickaxe, one wooden or stone sword, three food stacks (melon slices, bread, or potatoes), and four supply stacks (sticks, oak planks, or oak, birch, spruce, jungle, or acacia logs). The `--generate-structures` flag is stored in world metadata but has no effect until world structures ship.

In `default` worlds, the server searches for dry land in the Overworld because the origin may lie in ocean water. Overworld terrain classifies twelve persisted 4x4x4 biomes (`Plains`, `Forest`, `BirchForest`, `Taiga`, `Desert`, `SnowyPlains`, `Swamp`, `Ocean`, `Beach`, `Mountains`, `Jungle`, and `Savanna`), while the Depths persists `Depths`. Each biome sets surface blocks, multi-species trees (oak, birch, spruce, jungle, and acacia), ecological ground flora (eight common flowers, short grass, fern, double-tall grass, large fern, shoreline sugar cane, desert cactus, brown and red mushrooms, pumpkin patches, and melon patches), temperature offsets, precipitation rules, and weighted mob spawn tables. Deserts and Savannas stay dry during rain and never accumulate snow or hydrate farmland from rain. Snowy Plains apply colder ambient temperatures, favor bone throwers, and spawn sparse cattle. Taiga and Mountains transition from rain to snow above their snow lines (`y = 92` and `y = 96`). Launch with `--dev` and press `F3` to see the confirmed biome at your position. Beneath the surface, Overworld chunks generate interconnected 3D noise caverns, branching worm tunnels, vertical terraced canyons, local underground water aquifers, flowing cave-wall water springs, glowing lava pools below `y = -54` and in deep pockets, a deepslate layer at `y <= 0` with a linear stone-to-deepslate transition across `y = 1..=7`, and multi-voxel 3D ore vein clusters spanning chunk boundaries for coal, iron, copper, gold, redstone, lapis lazuli, and diamond in both stone and deepslate host variants.

New players start with an empty inventory. Mine logs of any wood species and stone by hand, craft planks, sticks, and a workbench, and make a stone pickaxe to mine coal, iron, copper, lapis lazuli, and deepslate (which drops cobbled deepslate for stone-tier tools and furnaces). Upgrade to an iron pickaxe to harvest gold, redstone, and diamond ores; copper drops 2 to 5 raw copper, redstone drops 4 to 5 redstone dust, and lapis ore drops 4 to 9 lapis lazuli. All five wood logs, planks, saplings, and wooden tools or swords burn as furnace fuel (200 ticks for wooden tools and swords; shields do not burn as fuel).

Right-click a furnace to open it. Burn coal to smelt raw iron, raw copper, and raw gold into ingots, cobbled deepslate back into deepslate, cobblestone into stone, stone into smooth stone, sand into glass, clay into bricks, or raw beef into cooked beef. Craft iron ingots into tools, armor, and buckets. Mining gravel has a 10% chance to drop flint instead of gravel. Snow blocks drop only when mined with a shovel, a shovel also clears snow layers faster, and shears cut white wool faster. Right-click a chest for 27 shared storage slots. Hold Left Shift while placing blocks against a workbench, chest, or furnace.

Doors require two clear vertical cells and toggle on right-click. Beds require two clear side-by-side cells with solid blocks underneath; right-clicking an unoccupied bed at night in the Overworld sets your respawn point and sleeps through the night, while daytime, sneaking, occupied, or out-of-reach attempts reply with a chat reason. Right-clicking a bed in the Depths clears the bed and triggers a radius-5 fiery explosion without setting a respawn point.

Core architectural components support multi-box collision, raycast outlines, and sub-block rendering across ten families: oak and cobblestone stairs (bottom, inverted top, and automatic inner/outer corner shaping), oak and cobblestone slabs (bottom, top, in-place merging into double slabs that drop 2 when mined), oak fences (1.5-block collision, connecting to solid blocks, fences, and aligned gates), oak fence gates (right-click to swing open away from the player, sinking `in_wall` beside cobblestone walls), oak trapdoors (bottom/top placement, right-click toggle, climbable above a matching ladder), ladders (mounted on sturdy horizontal walls, climbable with sneak hold and fall-distance reset, popping as a drop if the supporting wall breaks), cobblestone walls (1.5-block collision, connecting across neighbors with low/tall side transitions and post raising when covered), glass panes (dropping nothing when broken), iron bars (requiring a pickaxe to drop), and white carpets (popping as a drop when the block below becomes air). Chests use a 14x14x14 non-opaque sub-box shape (extending toward a paired neighbor when joined).

Waterlogging lets non-full waterloggable blocks coexist with a water source. Supported blocks are oak and cobblestone stairs, single bottom or top oak and cobblestone slabs, oak fences, oak trapdoors, ladders, chests, cobblestone walls, glass panes, iron bars, lanterns, soul lanterns, campfires, soul campfires, oak signs, oak wall signs, pointed dripstone, and all five leaf species. Placing one of these blocks into a water source sets `waterlogged` automatically. Placing it into flowing water leaves it dry, merging a waterlogged single slab into a double slab removes the water, and waterlogging a lit campfire extinguishes the campfire. Use a water bucket on a dry waterloggable block to waterlog it in place (hold Left Shift on chests and trapdoors), or use an empty bucket on a waterlogged block to scoop the water out while keeping the block intact. Breaking a waterlogged block, including unsupported ladders, lanterns, signs, and decaying leaves, leaves a water source behind. Waterlogged blocks act as water sources for directional flow across non-sturdy faces, infinite water source conversion (including forming a source inside dry waterloggable blocks when two adjacent water sources sit above solid support or water), farmland hydration, sugar cane growth, grass decay underneath, skylight blocking and light attenuation, player and mob water submersion, and dual-pass submerged rendering. Oak fence gates and white carpets cannot be waterlogged.

Overworld deserts generate four layers of sandstone beneath their sand crust. Coal, iron, copper, gold, redstone, lapis, and diamond mineral blocks pack and unpack nine items each. Lanterns stand or hang from center-sturdy faces and emit level-15 light and warmth. Lit campfires emit level-15 light, warmth, and sneak-exempt contact damage. Waterlogging a lit campfire or right-clicking it with a shovel extinguishes the fire (right-clicking wears the shovel). Right-clicking an unlit dry campfire with flint and steel relights it and wears 1 durability. Mining a campfire drops two coal. Glowstone emits level-15 light and drops 2 to 4 glowstone dust. Additional luminous block families cover sea lanterns (level-15 light), horizontal-facing jack o'lanterns (level-15 light), shroomlights (level-15 light, hoe-preferred), redstone lamps (level-0 unlit, level-15 lit), standing and wall soul torches (level-10 light), standing and hanging waterloggable soul lanterns (level-10 light), waterloggable soul campfires (level-10 light when lit, shovel-extinguishable, flint-and-steel relightable, 2 sneak-exempt contact damage, dropping 1 soul soil), blast-resistant crying obsidian (level-10 light, diamond pickaxe required), standing and wall redstone torches (level-7 light when lit, level-0 unlit), and magma blocks (level-3 light, pickaxe required). Wool and beds span all 16 dye colors with two-half placement, counterpart removal, and night sleep. Enchanting tables emit level-7 light with 0.75-block height geometry, and bookshelves drop 3 books. Barrels place along all 6 facing directions, open 27-slot persisted storage, sync their `open` state across active viewers, and drop stored items when mined. Right-clicking a composter with a compostable item advances `level` from 0 to 7. A level-7 composter promotes to ready `level` 8 after 20 ticks and yields bone meal when harvested. Oak signs stack to 16, place as 16-way standing signs or 4-way wall signs with zero collision and waterlogging, and drop when their supporting block breaks.

Lava flows in both dimensions without forming infinite sources. In the Overworld, lava ticks every 30 ticks, drops 2 levels per horizontal step (spreading 3 blocks from a source), and searches 2 blocks for slopes. In the Depths (`fast_lava`), lava ticks every 10 ticks, drops 1 level per horizontal step (spreading 7 blocks from a source), and searches 4 blocks for slopes. Right-click a lava source with an empty bucket to collect a lava bucket, and right-click a solid face with a lava bucket to place a lava source. Lava flowing downward onto water turns the water into stone. Water touching a lava source from above or a horizontal side turns the lava into obsidian (mined with a diamond pickaxe); water touching flowing lava turns it into cobblestone. Lava over soul soil that touches blue ice from above or a horizontal side turns into basalt (3-axis placement, mined with any pickaxe; blue ice drops nothing without silk touch). Every lava state emits block light level 15, warms nearby players, deals contact damage on touch, and randomly ignites flammable blocks (logs, planks, leaves, wooden structures, wool, carpets, grass, ferns, and flowers) by placing fire (or soul fire over soul soil) in adjacent air. Craft flint and steel (64 durability) from 1 iron ingot and 1 flint to light regular fire on sturdy faces or beside flammable blocks, light soul fire on soul soil, or relight unlit dry campfires; each use costs 1 durability and breaks the tool at 0. Regular fire tracks age `0..=15` on scheduled ticks (`30..=39` ticks), spreads to nearby air beside flammable blocks, consumes adjacent dry flammable blocks without drops (skipping waterlogged blocks), extinguishes in exposed rain or once `age > 3` without flammable neighbors, and burns permanently on dimension-configured infiniburn bases (netherrack in Overworld and Depths). Soul fire burns permanently over soul soil, never spreads or burns nearby blocks, resists rain, emits level-10 light, deals 2 contact damage (versus 1 for regular fire), and disappears if soul soil below breaks. Both fire types provide warmth, extinguish immediately when punched directly or through the block face behind them with no drops or tool wear, wash away in flowing water, and are replaced with water when splashed with a water bucket.

Gravity blocks include sand, red sand, gravel, white concrete powder, dragon eggs, and three-stage anvils (`anvil`, `chipped_anvil`, and `damaged_anvil`). Placed anvils face clockwise from the player and use stepped sub-box geometry. Gravity blocks fall when the block below is air, fire, water, lava, grass, fern, or a single snow layer. Sand, red sand, gravel, white concrete powder, and anvils wait 2 ticks before falling. Dragon eggs wait 5 ticks. A falling block lands as a placed block on full solid support and replaces passable cover such as grass or a single snow layer. Landing on a non-full block breaks the falling block into an item drop and keeps the supporting block intact. Non-full landing blocks include torches, slabs, carpets, chests, beds, flowers, and stalagmite tips. White concrete powder hardens into white concrete on water contact or when it falls into water.

Pointed dripstone attaches to ceilings as stalactites or to floors as stalagmites, adjusts thickness across vertical columns, and supports waterlogging. An unsupported stalactite falls after 2 ticks, and an unsupported stalagmite breaks into an item drop after 1 tick. Falling anvils deal 2 damage per block fallen past the first block. Falling stalactite tips deal at least 6 damage per block fallen past the first block. Both impact sources cap at 40 damage, and falling through water resets fall distance to zero. A worn helmet reduces falling block impact damage by 25% and takes durability wear before remaining armor applies. An anvil that lands after falling more than 1 block can degrade from intact to chipped or from chipped to damaged. A damaged anvil shatters with no item drop.

Explosions sample a 16x16x16 outer ray grid (1,352 rays) attenuated by per-block blast resistance. Bedrock, obsidian, enchanting tables, and anvils survive blasts, and water, lava, and waterlogged blocks absorb terrain damage while still letting entity blast damage through. Entities inside `2 * radius` take exposure-weighted damage (scaled by difficulty and reduced by armor for players) and knockback, and existing item drops within fatal blast reach are destroyed before broken blocks spawn merged drops or spill container contents. Craft TNT from 5 gunpowder and 4 sand or red sand. Igniting TNT with flint and steel or adjacent fire spawns a primed TNT entity with an 80-tick fuse and radius-4 detonation. Another explosion breaking a TNT block chain-primes it with a short `10..=29`-tick fuse.

## Farming, food, combat, and respawn

Break short grass, ferns, tall grass, or large ferns for a chance to collect wheat seeds, or cut ferns, large ferns, and leaves with shears to collect them intact. Overworld trees and trees grown from saplings track 6-neighbor Manhattan leaf distance from `1` to `7` relative to nearby logs. Non-persistent leaves at distance `7` decay naturally on random ticks, while player-placed leaves stay `persistent` and never decay. Both natural leaf decay and breaking leaves without shears drop position-stable loot: matching saplings (5% for oak, birch, spruce, and acacia, and 2.5% for jungle), 1 to 2 sticks (2%), and apples (0.5% from oak leaves only). Harvest melons for 3 to 7 melon slices, or break pumpkins, flowers, mushrooms, sugar cane, and cactus directly. Sugar cane requires water adjacent to its base block (or another sugar cane below) and grows up to 3 blocks high on random ticks. Cactus grows on sand up to 3 blocks high, breaks if a solid or lava block sits beside it, and deals contact damage on touch. Nightwalkers killed by players have a rare chance to drop potatoes or carrots. Right-click dirt or grass with a hoe to till farmland. Plant wheat seeds, potatoes, or carrots on farmland near water with open sky overhead. Craft bones from bone throwers into bone meal to advance crop or sapling growth across all five tree species, or break mature crops to harvest them.

Hold right-click with food selected when your hunger bar is below full. Eat apples from oak leaves, bread from wheat, melon slices from melons, or cooked beef from cattle (which also drop 0 to 2 leather on death). Apples restore 4 hunger and 2.4 saturation and compost at a 65% fill chance. Chickens also spawn on bright Overworld grass, follow wheat seeds, fall slowly, and drop 0 to 2 feathers on death. Monitor your oxygen bar underwater. In freezing temperatures (`-10 C` or below), stand near lava, fire, soul fire, a lit campfire or soul campfire, a furnace, a lantern or soul lantern, a torch, soul torch, or lit redstone torch, a glowstone block, sea lantern, jack o'lantern, lit redstone lamp, shroomlight, magma block, crying obsidian, or a light block or wear intact armor to prevent hypothermia damage; hearts switch to the frozen style once freeze accumulation reaches 140 ticks.

Nightwalkers close in for melee attacks. Bone throwers attack at range and can drop bows and bones. Creepers spawn in Overworld biomes, do not burn in daylight, pause and swell within 3 blocks of a visible target, defuse beyond 7 blocks or without line of sight, self-destruct with a radius-3 explosion after 30 ticks of swelling (dropping no gunpowder on self-destruct), and drop 0 to 2 gunpowder when killed. The HUD displays the authoritative melee attack cooldown and living-target crosshair indicator from confirmed server state. Keep arrows in your inventory to shoot a bow. Right-click any armor piece (leather, chainmail, iron, gold, or diamond) to equip it; diamond pieces grant `2.0` armor toughness each (`8.0` for a full set). Hold right-click with an intact shield to raise it after a 5-tick delay and block horizontal attacks inside the 180-degree frontal arc; blocked hits of `3.0` or more damage wear `floor(1 + damage)` durability (breaking the shield at zero), and axe hits disable the shield for 100 ticks (5 seconds) via `ItemCooldowns`. Right-click a living cow with an empty bucket to fill a milk bucket, and hold right-click with a milk bucket at any hunger level to drink it and return the empty bucket.

On death, you drop carried items and equipped armor. Any items that do not fit as world drops stay in your inventory. You respawn with full health and hunger at the world spawn or an intact bed respawn point.

## Companions and slash commands

When companions are configured on the server, open chat and type `@name command`. Use the companion's exact case-sensitive name followed by a request to go to a location, follow, mine, or place blocks (`go_to`, `follow`, `mine`, and `place`). Each companion executes one task at a time and posts status updates in chat. Send `@name stop` (or `@name 停止`) to end an active follow task. See [configuration.md](configuration.md) to configure companions.

Server chat also accepts slash commands: `/help`, `/time query`, `/difficulty` (query), and `/dimension` (query) work for all active players, while `/time set <day|noon|night|midnight|ticks>`, `/weather <clear|rain|thunder>`, `/difficulty <peaceful|easy|normal|hard>`, `/dimension <overworld|depths>`, `/give <item_id_or_name> [count]`, and `/tp [overworld|depths] <x> <y> <z>` require operator privileges (granted automatically to the first admitted player). `/dimension <overworld|depths>`, `/give`, and `/tp` require a living player. Same-dimension `/tp` checks that the target chunk is loaded and unobstructed before waking any sleeper and moving the player. Cross-dimension `/dimension` and `/tp` land immediately when the target chunk is ready or transition through safe chunk restoration. The Depths is an enclosed, unlit cave dimension of stone caverns with coal and iron ore between bedrock floor and roof layers. Its playable height cap is `y = 127`, where the solid bedrock roof begins; no rain or snow falls there, and using a bed triggers an explosion instead of sleep. Arrivals land in cavern air on solid ground, and `/tp` refuses targets outside the target dimension's world height. The Overworld keeps its day-night sky, weather, and bed respawn. The client renders the Depths without a skybox, with fixed low sky light, enclosed depth fog, and a terrain sky-light floor matched to the dimension's sky light so enclosed caverns stay visible. Both dimensions keep the fixed 24-section storage range `-64..320`.

## Pausing, disconnecting, difficulty, and saving

Worlds run in `peaceful`, `easy`, `normal`, or `hard` difficulty. Esc pauses a local world. On a TCP server, the world keeps ticking while the pause menu is open. The pause menu includes **HUD Scale** (`Auto`, `1` to `4`) and **Attack Indicator** (`Crosshair`, `Hotbar`, `Off`) cycle controls persisted to `<user_data_dir>/hud_settings.json`. Launching offline or choosing Disconnect from the pause or death menu opens the desktop connect overlay pre-filled with the last server address. Stop the server cleanly or exit play normally to flush saves. See [server.md](server.md) for server setup and backup workflows.
