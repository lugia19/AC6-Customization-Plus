# How it works

Armored Core VI 1.09.1; every address is for that exe. The mod is a package of game files built from your install
(`build.py`) and a DLL (`dll/`). The features are built from a few mechanisms, each in its own doc:

| Mechanism | What it does | Doc |
|---|---|---|
| Paint UI | the extra rows and their panels, the preview highlight, DEVICE's brightness | [paint-ui.md](paint-ui.md) |
| Storage | where the rows keep their values: free sections of the AC's paint data | [storage.md](storage.md) |
| Generator types | gives the player's AC its own column in the game's generator-dependent effect tables | [generator-types.md](generator-types.md) |
| Tinted copies | effect copies colored by values the DLL serves | [tinted-copies.md](tinted-copies.md) |
| Model copies | neutral effect models and materials for the copies | [model-copies.md](model-copies.md) |
| Extra archives | our effects, models and materials in archives of our own, loaded next to the game's | [extra-archives.md](extra-archives.md) |
| Material overrides | the player's weapon models' own colors for their shared materials (blades, emissives) | [material-overrides.md](material-overrides.md) |
| HUD movie | the HUD movie rewritten with the HUD row's colors each sortie | [hud.md](hud.md) |

## Features

| Feature | Uses |
|---|---|
| THRUSTERS: thruster color, flame type | Paint UI, storage, effect columns (the flame type is the column), tinted copies |
| THRUSTERS: accent color (ALLMIND type) | tinted copies (the fade) |
| WEAPON VFX: expansion color | Paint UI, storage, effect columns, tinted copies; Assault Armor's blast through the bullet effect hook; neutral model copies |
| HUD: color, warning color, opacity | Paint UI, storage, HUD movie |
| DEVICE's brightness | Paint UI only: the game's own materials and menus |
| WEAPON VFX: effects | Paint UI, storage, effect columns, tinted copies (light waves through the bullet hook) |
| WEAPON VFX: hit effects | the hit hooks (generator-types.md, "Melee hit effects"), tinted copies |
| WEAPON VFX: blades, glows | Paint UI, storage, material overrides |

Without the DLL, everything plays stock: nothing ever asks for the custom columns, no model gets entries for the
weapon materials' keys, nobody's hits get the copies, the HUD movie is used as shipped (it looks stock), and the rows
aren't there.

## The DLL

`dll/src`, by mechanism: `paint/` (the Paint UI: `rows.rs`, `storage.rs`, `list.rs`, `panels.rs`, `device.rs`,
`game_menu.rs`); `effects/` (`served_colors.rs` the served values, `generator_type.rs` the effect columns,
`extra_archives.rs` our archives); the features, `thrusters.rs`, `hud/` (`mod.rs`, `movie.rs`) and `weapons/` (`mod.rs`,
`materials.rs`, `highlight.rs`, `hit_effects.rs`); `game.rs` (memory helpers, the player and paint data pointer chains).
One thread (`lib.rs` update loop) applies changed settings every 200 ms. Log: `Game\debug-logs\customization_plus.log`.

Hooks (21). The game's Arxan protection puts back code it guards at irregular times, removing hooks, so the me3
profile turns it off (`disable_arxan`).

| Hook | Function | For |
|---|---|---|
| `0x140f418d0` | Paint row builder | keeps the edit context while it runs (paint/list.rs) |
| `0x140d3cb00` | list description hand-off | appends our rows (paint/list.rs) |
| `0x140f43610` | row kind -> panel | our rows' and DEVICE's panels (paint/list.rs) |
| `0x14045de80` | is-normal-slot | DEVICE built as a color row (paint/list.rs) |
| `0x140f3fd90` | Paint panels setup | hides our panel and list host; keeps the panel state (paint/panels.rs) |
| `0x140f35c40` | material text | "Brightness N%" (paint/device.rs) |
| `0x14102c4c0` | preview highlight | WEAPON VFX flashes the weapons (weapons/highlight.rs) |
| `0x142b56480` | FXR external value read | serves the colors (effects/served_colors.rs) |
| `0x140829de0` | a character's generator color type | the player's column (effects/generator_type.rs) |
| `0x1415cdd90`, `0x1415ce050` | the effect tables' lookups | answer the custom columns (effects/generator_type.rs) |
| `0x140698380` | bullet effect spawn | the player's bullets' effects through the columns (effects/generator_type.rs) |
| `0x1408f0190` | muzzle flash spawn | the player's shots' muzzle flashes through the columns (effects/generator_type.rs) |
| `0x1410ff770` | a part model's paint | the player's weapon models' color entries (weapons/materials.rs) |
| `0x140995870`, `0x140995780` | hit effect dispatchers | note the player's melee hits (weapons/hit_effects.rs) |
| `0x140b9f390` | hit effect list | swaps in the weapon's hit copies (weapons/hit_effects.rs) |
| `0x14129dbf0` | boot material load | loads our material archive (effects/extra_archives.rs) |
| `0x141260380` | in-game stay load | loads our effect archive (effects/extra_archives.rs) |
| `0x141609040` | menu movie lookup | the HUD movie each sortie (hud/mod.rs) |
| `0x1415f40b0` | Scaleform file opener | serves the rewritten HUD movie (hud/mod.rs) |

## The build

`build.py` (pieces in `tools/`, `fxr/build_fxrs.mjs`) writes `package/`:

| File | Made from | What changes |
|---|---|---|
| `sfx/sfxbnd_customizationplus.ffxbnd.dcx` | the game's effects (and ALLMIND's from `sfxbnd_m30`) | ours only: tinted copies and bundles, their resource lists, neutral model copies (`fxr/build_fxrs.mjs`, `tools/models.py`) |
| `material/customizationplus.matbinbnd.dcx` | the game's materials | ours only: neutral materials for those models (`tools/models.py`) |
| `shader_d3d12/shaderbdle.shaderbdlebnd.dcx` | the game's | keys on the weapon materials' color params (`tools/shaders.py`; cached in `cache/`, slow to repack) |
| `menu/02_coloring.gfx` | the Paint movie | the extra rows' clips, their panel, the tall list (`tools/build_gfx.py`) |
| `menu/01_000_fe.gfx` | the HUD movie | neutral transforms, a table of its colors (`tools/prepare_hud.py`) |
| `customization_plus.dll`, `customization-plus.me3` | `dll/`, the repo | |

The DLL and the build share some tables: the build checks the flame type labels agree, and writes the weapon table
(`dll/src/weapons/weapon_table.rs`) from `tools/weapons.py` and the game's data, and the effect tables' custom columns
(`dll/src/effects/generator_type_table.rs`, [generator-types.md](generator-types.md)); both are committed so the DLL
builds on its own. The game's `regulation.bin` is only read.

## Adding a melee weapon

One entry in `WEAPONS` (`tools/weapons.py`): its EquipParamWeapon ID, the default color of its effects, its part's
colored materials (blades, emissives: a material whose colors are the weapon's look), and effects to leave stock. The
build reads the rest from the game's data: its model and behavior variation, the effects its animations and bullets
play, its hit effects, its materials' color parameters; and it writes the DLL's table. The build then prints what it
found per weapon.

Limits (a modded weapon may hit them):
- **Twenty weapons.** Their colors are saved in two free paint sections' ten color fields each
  ([storage.md](storage.md)), in `WEAPONS`' order (never reorder it). More need another place to save their colors
  (section 7 still has a color and its pattern colors free).
- **Its effects are its own.** Every effect a weapon plays gets a replace row with the weapon's tinted copy, so an
  effect the player's AC also plays for something else would take the weapon's color there too (the stock weapons'
  effects are their own, 990000-999999). The build stops if two weapons play the same effect.
- **Float5 colors.** A colored material's params must be Float5 (rgb, alpha, intensity; the build stops on Float4),
  and a param can be in only one of a weapon's materials (its entries are for all of the model's materials).
- **Files in the game folder.** The build reads parts, effects and params from the game folder; a weapon whose files
  come from another mod's package needs them there (or the build pointed at them).
- **Hit effects** on terrain and AC bodies only (concepts 10, 103), as for the stock weapons.
