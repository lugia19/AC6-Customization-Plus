//! The colored materials of the player's melee weapons: blades and glows.
//!
//! A part model has a material param modifier: entries that override its materials' params, by name, on that one
//! model. The build gave each weapon's color params names of ours in their shaders, so an entry under such a name
//! recolors that param (docs/material-overrides.md).
//!
//! 1. The game paints a part model, when it's built or repainted.
//! 2. If the model is one of the player's melee weapons, the hook adds an entry per color param, with the weapon's
//!    picked color.
//!
//! Only AC TEST and sorties show the blades, and both build the models: that's when a new color shows.

use std::sync::atomic::AtomicUsize;

use super::{Color, SLOTS, WEAPONS, WeaponSlot, equipped_index, storage_offset};
use crate::effects::served_colors;
use crate::game::{self, CHR_MODEL_OFFSET, game_fn};
use crate::paint::rows;
use crate::{Hook, orig};

pub(super) fn hook() -> Hook {
    // 0x1410ff770: a part model's paint, `paint_model(part model, u8 paint section, section data, ...)`.
    // mov rax,rsp / mov [rax+10],dl
    (0x1410ff770, [0x48, 0x8b, 0xc4, 0x88, 0x50, 0x10], paint_model_impl as *const (), &ORIG_PAINT_MODEL)
}

// ---- 1. the game paints a model -------------------------------------------------------------------------------------

static ORIG_PAINT_MODEL: AtomicUsize = AtomicUsize::new(0);

fn game_paint_model(model: usize, section: usize, section_data: usize, a4: usize) -> usize {
    type PaintModelFn = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;
    unsafe { orig::<PaintModelFn>(&ORIG_PAINT_MODEL)(model, section, section_data, a4) }
}

unsafe extern "system" fn paint_model_impl(model: usize, section: usize, section_data: usize, a4: usize) -> usize {
    let result = game_paint_model(model, section, section_data, a4);
    // The section is a u8 argument: the rest of the register is garbage.
    let section = section as u8;
    if let Some(weapon) = players_weapon(model, section)
        && let Some(modifier) = modifier(model)
    {
        set_colors(modifier, weapon);
    }
    result
}

/// The weapon (its index in WEAPONS) a model being painted is, if it's one of the player's melee weapons with colored
/// materials.
fn players_weapon(model: usize, section: u8) -> Option<usize> {
    let slot = SLOTS.iter().find(|slot| slot.section == section)?;
    let weapon = equipped_index(slot)?;
    let has_colors = !WEAPONS[weapon].colors.is_empty();
    (has_colors && is_players_model(slot, model)).then_some(weapon)
}

// The AC model object (at ChrIns + CHR_MODEL_OFFSET): a model list per parts slot, each {+8 up to 16 part models,
// +0x88 i32 count}.
const MODEL_LISTS_OFFSET: usize = 0xa8;
const LIST_MODELS_OFFSET: usize = 8;
const LIST_COUNT_OFFSET: usize = 0x88;
const LIST_CAPACITY: i32 = 16;

/// Whether a part model is in the player's model list for a weapon slot (another AC's model of the same weapon
/// isn't).
fn is_players_model(slot: &WeaponSlot, model: usize) -> bool {
    let list = || {
        let ac_model = game::read::<usize>(game::player()? + CHR_MODEL_OFFSET).filter(|&ac_model| ac_model != 0)?;
        game::read::<usize>(ac_model + MODEL_LISTS_OFFSET + slot.parts * 8).filter(|&list| list != 0)
    };
    let Some(list) = list() else { return false };
    let count = game::read::<i32>(list + LIST_COUNT_OFFSET).unwrap_or(0).clamp(0, LIST_CAPACITY) as usize;
    (0..count).any(|i| game::read::<usize>(list + LIST_MODELS_OFFSET + i * 8) == Some(model))
}

// ---- 2. the entries -------------------------------------------------------------------------------------------------

// A part model: +0x10 its model item, whose +0x50 is its material param modifier component, +8 in which is the
// GXMaterialParamModifier.
const MODEL_ITEM_OFFSET: usize = 0x10;
const ITEM_COMPONENT_OFFSET: usize = 0x50;
const COMPONENT_MODIFIER_OFFSET: usize = 8;

/// A part model's material param modifier.
fn modifier(model: usize) -> Option<usize> {
    let item = game::read::<usize>(model + MODEL_ITEM_OFFSET).filter(|&item| item != 0)?;
    let component = game::read::<usize>(item + ITEM_COMPONENT_OFFSET).filter(|&component| component != 0)?;
    Some(component + COMPONENT_MODIFIER_OFFSET)
}

/// Adds (or updates) the entries of a weapon's color params on a model's modifier.
fn set_colors(modifier: usize, weapon: usize) {
    let picked = rows::picked_at(storage_offset(weapon));
    for color in WEAPONS[weapon].colors {
        set_entry(modifier, color.name, entry_values(color, picked));
    }
}

// `void set(modifier, i32 material id, const wchar_t* param, const f32 values[5], f32 blend)`: adds an entry, or
// updates the one with the same param and material. Values: red, green, blue, alpha, intensity.
const SET_ENTRY_ADDR: usize = 0x1423ebdc0;
const ALL_MATERIALS: i32 = 0;
const FULL_BLEND: f32 = 1.0;

fn set_entry(modifier: usize, name: &'static [u16], values: [f32; 5]) {
    type SetEntryFn = unsafe extern "system" fn(usize, i32, *const u16, *const f32, f32);
    let set: SetEntryFn = unsafe { game_fn(SET_ENTRY_ADDR) };
    unsafe { set(modifier, ALL_MATERIALS, name.as_ptr(), values.as_ptr(), FULL_BLEND) };
}

/// A color param's entry values. Without a picked color: the stock ones. With one: the picked color at the stock
/// color's brightness (its brightest channel), and as washed out as the stock color is, so the blade's pale layers
/// stay pale. Alpha and intensity stay stock.
fn entry_values(color: &Color, picked: Option<u32>) -> [f32; 5] {
    let [stock_r, stock_g, stock_b, alpha] = color.rgba;
    let stock = [stock_r, stock_g, stock_b];
    let Some(picked) = picked else { return [stock_r, stock_g, stock_b, alpha, color.intensity] };

    let brightest = stock.iter().copied().fold(0.0, f32::max);
    let palest = stock.iter().copied().fold(f32::INFINITY, f32::min);
    let saturation = if brightest > 0.0 { 1.0 - palest / brightest } else { 1.0 };
    let [r, g, b] = served_colors::channels(picked).map(|c| (1.0 - saturation + saturation * c) * brightest);
    [r, g, b, alpha, color.intensity]
}
