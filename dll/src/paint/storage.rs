//! Where the extra rows keep their values: in the AC's paint data, in parts of it the game never uses. So they're saved
//! with the AC and carried by designs, with nothing of our own to save. Details: docs/storage.md.
//!
//! The paint block is a run of sections, one per group of parts. Sections 6, 7 and 9 belong to no part:
//! - section 7: THRUSTERS (colors 0-1, flame type in material 0), WEAPON VFX's expansion color (color 2), HUD (colors
//!   3-4, opacity in material 1);
//! - sections 9 and 6: WEAPON VFX's color per melee weapon (weapons/mod.rs).
//!
//! The game fills unused sections with defaults, so a value of ours carries a mark the game never writes: that's how
//! "picked in a row" is told from "never set".

use super::rows::ROW_COUNT;

// ---- the paint block's layout ---------------------------------------------------------------------------------------

// A section: six colors (u32s of RGBA bytes), six materials (u16s), ..., four pattern colors.
const SECTION_SIZE: usize = 0x44;
const SECTION_COLORS_OFFSET: usize = 8;
const SECTION_MATERIALS_OFFSET: usize = 0x20;
const SECTION_PATTERN_COLORS_OFFSET: usize = 0x30;
const SECTION_COLORS: usize = 6;
const SECTION_COLOR_FIELDS: usize = 10;

/// Where a section's color field is in the paint block: its six colors (0-5), then its four pattern colors (6-9; no
/// part uses those either in our sections).
pub(crate) fn color_field(section: usize, field: usize) -> usize {
    assert!(field < SECTION_COLOR_FIELDS);
    let in_section = if field < SECTION_COLORS {
        SECTION_COLORS_OFFSET + field * 4
    } else {
        SECTION_PATTERN_COLORS_OFFSET + (field - SECTION_COLORS) * 4
    };
    section * SECTION_SIZE + in_section
}

fn material_field(section: usize, material: usize) -> usize {
    section * SECTION_SIZE + SECTION_MATERIALS_OFFSET + material * 2
}

// ---- each row's fields ----------------------------------------------------------------------------------------------

// A row's colors are consecutive color fields of a section; its choice is in one of the section's materials.
struct RowStorage {
    section: usize,
    first_color: usize,
    choice_material: usize,
}

// By row (rows.rs's order): THRUSTERS, HUD, WEAPON VFX. WEAPON VFX is a dynamic row: it says itself where each of
// its entries' colors is (weapons/mod.rs), so its line here is never used.
static ROW_STORAGE: [RowStorage; ROW_COUNT] = [
    RowStorage { section: 7, first_color: 0, choice_material: 0 },
    RowStorage { section: 7, first_color: 3, choice_material: 1 },
    RowStorage { section: 9, first_color: 0, choice_material: 0 },
];
// Section 7's third color, between THRUSTERS' two and HUD's: WEAPON VFX's expansion color.
pub(crate) const EXPANSION_COLOR_FIELD: (usize, usize) = (7, 2);

pub(super) fn row_color_offset(row: usize, which: usize) -> usize {
    color_field(ROW_STORAGE[row].section, ROW_STORAGE[row].first_color + which)
}

pub(super) fn row_choice_offset(row: usize) -> usize {
    material_field(ROW_STORAGE[row].section, ROW_STORAGE[row].choice_material)
}

// ---- the marks ------------------------------------------------------------------------------------------------------

// A stored color is RGBA bytes. The game writes alpha 0xFF into every color it stores (unused sections hold its
// default grey; older saves can have black with alpha 0), so alpha 0xFE only ever comes from us.
const ALPHA_MASK: u32 = 0xFF00_0000;
const PICKED_ALPHA: u32 = 0xFE00_0000;
// A stored choice is 0xFE00 + its index (unused sections hold the default material, 18).
const CHOICE_MASK: u16 = 0x00FF;
const PICKED_CHOICE: u16 = 0xFE00;
pub(super) const MAX_CHOICES: usize = CHOICE_MASK as usize;

/// A stored color, opaque, if it was picked in a row.
pub(super) fn picked_color(stored: u32) -> Option<u32> {
    (stored & ALPHA_MASK == PICKED_ALPHA).then_some(stored | ALPHA_MASK)
}

/// A color as a row stores it.
pub(super) fn mark_picked_color(color: u32) -> u32 {
    (color & !ALPHA_MASK) | PICKED_ALPHA
}

/// A stored choice's index, if it was picked in a row.
pub(super) fn picked_choice(stored: u16) -> Option<u32> {
    (stored & !CHOICE_MASK == PICKED_CHOICE).then_some(u32::from(stored & CHOICE_MASK))
}

/// A choice as a row stores it.
pub(super) fn mark_picked_choice(index: u32) -> u16 {
    PICKED_CHOICE | index as u16
}

// ---- 0xRRGGBB <-> stored colors -------------------------------------------------------------------------------------

/// A stored color (RGBA bytes) as 0xRRGGBB.
pub(super) fn to_rgb(stored: u32) -> u32 {
    swap_red_blue(stored)
}

/// 0xRRGGBB as a stored color, opaque.
pub(super) fn to_stored(rgb: u32) -> u32 {
    swap_red_blue(rgb) | ALPHA_MASK
}

/// Swaps the red and blue bytes and drops the top one (the alpha, or nothing).
fn swap_red_blue(color: u32) -> u32 {
    let [b, g, r, _] = color.to_le_bytes();
    u32::from_le_bytes([r, g, b, 0])
}
