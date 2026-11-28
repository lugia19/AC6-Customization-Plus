//! The extra rows of the Paint screen: what they are, and their values.
//!
//! A row is one setting for the whole AC, whichever part tab is open: a color, and optionally more colors and a choice
//! from a list.
//!
//! 1. At load, each feature claims its row (`claim`, or `claim_dynamic` for WEAPON VFX).
//! 2. paint/list.rs shows the claimed rows in the Paint list and paint/panels.rs builds their panels. Both ask here
//!    what a row has, and read and write its values in the paint block being edited.
//! 3. The features read the values on the player's AC (`color`, `choice`, `picked_at`).
//!
//! Where the values live: paint/storage.rs. The rows' clips are in the Paint movie (tools/build_gfx.py; its row count
//! matches ROW_COUNT).

use std::sync::OnceLock;

use super::storage;
use crate::game::{self, leak_utf16};

// The rows, top to bottom.
pub(crate) const ROW_THRUSTER: usize = 0;
pub(crate) const ROW_HUD: usize = 1;
pub(crate) const ROW_WEAPONS: usize = 2;
pub(super) const ROW_COUNT: usize = 3;

// A list item's kind says what it is. A row's is FIRST_KIND + its index: past the stock ones (0-5 the color slots,
// 6 COLOR SET, 7 PATTERN, 8 WEATHERING).
const FIRST_KIND: u32 = 9;

pub(super) fn kind_of(row: usize) -> u32 {
    FIRST_KIND + row as u32
}

/// The claimed row with this kind.
pub(crate) fn row_of_kind(kind: u32) -> Option<usize> {
    let row = kind.checked_sub(FIRST_KIND)? as usize;
    settings(row).map(|_| row)
}

// ---- 1. claiming a row ----------------------------------------------------------------------------------------------

// A row's colors at most: its own and two more.
const MAX_COLORS: usize = 3;

/// A claimed row. Texts are UTF-16 with a terminator, never freed (the game's labels keep their addresses).
struct Row {
    label: &'static [u16],
    /// The color's name in the panel, if not the game's "Color".
    color_name: Option<&'static [u16]>,
    /// What each color shows until the player picks one, as stored (RGBA bytes).
    default_colors: [u32; MAX_COLORS],
    /// The names of the colors after the first.
    extra_colors: &'static [&'static [u16]],
    choices: Option<Choices>,
    /// A dynamic row's: an entry's label, and where its color is.
    dynamic: Option<Dynamic>,
}

struct Choices {
    /// The choice entry's header, and the option list's title.
    title: &'static [u16],
    labels: &'static [&'static [u16]],
    default: u32,
}

struct Dynamic {
    label: fn(usize) -> &'static [u16],
    slot: fn(usize) -> Option<Slot>,
}

/// Where a dynamic row's entry keeps its color right now: its offset in the paint block (storage::color_field), and
/// what it shows until picked (0xRRGGBB).
#[derive(Clone, Copy)]
pub(crate) struct Slot {
    pub(crate) offset: usize,
    pub(crate) default: u32,
}

static ROWS: [OnceLock<Row>; ROW_COUNT] = [const { OnceLock::new() }; ROW_COUNT];

fn settings(row: usize) -> Option<&'static Row> {
    ROWS.get(row)?.get()
}

/// Claims a row: its label, its color (its name in the panel, else the game's "Color"; what it shows until picked,
/// 0xRRGGBB), more colors (name and default each) and a choice (title, options, the default one).
///
/// The panel's entries follow the panel clips' items (tools/build_gfx.py): color, color, choice; or up to three
/// colors. So a row with a choice has exactly two colors.
pub(crate) fn claim(
    row: usize,
    label: &str,
    (color_name, color): (Option<&str>, u32),
    extra_colors: &[(&str, u32)],
    choices: Option<(&str, &[&str], u32)>,
) {
    assert!(extra_colors.len() < MAX_COLORS);
    assert!(choices.is_none() || extra_colors.len() == 1);

    let mut default_colors = [storage::to_stored(0); MAX_COLORS];
    default_colors[0] = storage::to_stored(color);
    for (which, &(_, color)) in extra_colors.iter().enumerate() {
        default_colors[which + 1] = storage::to_stored(color);
    }
    let extra_names: Vec<&'static [u16]> = extra_colors.iter().map(|&(name, _)| leak_utf16(name)).collect();
    let choices = choices.map(|(title, labels, default)| {
        assert!(!labels.is_empty() && labels.len() <= storage::MAX_CHOICES && (default as usize) < labels.len());
        let labels: Vec<&'static [u16]> = labels.iter().map(|label| leak_utf16(label)).collect();
        Choices { title: leak_utf16(title), labels: labels.leak(), default }
    });
    set_row(row, Row {
        label: leak_utf16(label),
        color_name: color_name.map(leak_utf16),
        default_colors,
        extra_colors: extra_names.leak(),
        choices,
        dynamic: None,
    });
}

/// Claims a row of `count` colors (1 to 3, no choice) whose entries are decided each time its panel is built: their
/// labels (`label(which)`, kept forever) and where their colors are (`slot(which)`; None: nothing to edit, shown
/// white). Lets a row keep more colors than its panel shows at once.
pub(crate) fn claim_dynamic(row: usize, label: &str, count: usize, entry_label: fn(usize) -> &'static [u16],
                            entry_slot: fn(usize) -> Option<Slot>) {
    assert!((1..=MAX_COLORS).contains(&count));
    // Only the count of the extra colors matters: their names come from `entry_label`.
    let extra_colors: Vec<&'static [u16]> = vec![&[0u16][..]; count - 1];
    set_row(row, Row {
        label: leak_utf16(label),
        color_name: None,
        default_colors: [storage::to_stored(0); MAX_COLORS],
        extra_colors: extra_colors.leak(),
        choices: None,
        dynamic: Some(Dynamic { label: entry_label, slot: entry_slot }),
    });
}

fn set_row(row: usize, settings: Row) {
    assert!(ROWS[row].set(settings).is_ok(), "row {row} claimed twice");
}

// ---- 2. for the list and the panels ---------------------------------------------------------------------------------

/// The claimed rows, top to bottom, with their labels.
pub(super) fn claimed_rows() -> impl Iterator<Item = (usize, &'static [u16])> {
    (0..ROW_COUNT).filter_map(|row| Some((row, settings(row)?.label)))
}

/// The first color's name in the panel, if it has its own (else the panel shows the game's "Color").
pub(super) fn color_name(row: usize) -> Option<&'static [u16]> {
    let settings = settings(row)?;
    match &settings.dynamic {
        Some(dynamic) => Some((dynamic.label)(0)),
        None => settings.color_name,
    }
}

/// A color's name (`which`: 0 the row's color, 1 and 2 the next ones): the entry's header past the first, and the
/// color picker's title.
pub(super) fn color_label(row: usize, which: usize) -> &'static [u16] {
    let Some(settings) = settings(row) else { return &[0] };
    if let Some(dynamic) = &settings.dynamic {
        return (dynamic.label)(which);
    }
    if which == 0 {
        return settings.color_name.unwrap_or(settings.label);
    }
    settings.extra_colors.get(which - 1).copied().unwrap_or(&[0])
}

/// How many colors a row has after its first.
pub(super) fn extra_color_count(row: usize) -> usize {
    settings(row).map_or(0, |settings| settings.extra_colors.len())
}

/// A row's choice: its title and its options' labels.
pub(super) fn choices(row: usize) -> Option<(&'static [u16], &'static [&'static [u16]])> {
    let choices = settings(row)?.choices.as_ref()?;
    Some((choices.title, choices.labels))
}

/// Where a row's color is in the paint block, and what it shows until picked (as stored). None: a dynamic row's
/// entry with nothing to edit.
fn color_place(row: usize, which: usize) -> Option<(usize, u32)> {
    let settings = settings(row)?;
    match &settings.dynamic {
        Some(dynamic) => (dynamic.slot)(which).map(|slot| (slot.offset, storage::to_stored(slot.default))),
        None => Some((storage::row_color_offset(row, which), settings.default_colors[which])),
    }
}

/// A row's color in a paint block, as stored (RGBA bytes, opaque): the picked one, else the default.
pub(super) unsafe fn stored_color(paint: usize, row: usize, which: usize) -> u32 {
    const NOTHING_TO_EDIT: u32 = u32::MAX; // white
    let Some((offset, default)) = color_place(row, which) else { return NOTHING_TO_EDIT };
    let stored = unsafe { *((paint + offset) as *const u32) };
    storage::picked_color(stored).unwrap_or(default)
}

pub(super) unsafe fn store_color(paint: usize, row: usize, which: usize, color: u32) {
    let Some((offset, _)) = color_place(row, which) else { return };
    unsafe { *((paint + offset) as *mut u32) = storage::mark_picked_color(color) };
}

/// A row's choice in a paint block, as an option's index: the picked one, else the default.
pub(super) unsafe fn stored_choice(paint: usize, row: usize) -> u32 {
    let Some(choices) = settings(row).and_then(|settings| settings.choices.as_ref()) else { return 0 };
    let stored = unsafe { *((paint + storage::row_choice_offset(row)) as *const u16) };
    shown_choice(choices, stored)
}

pub(super) unsafe fn store_choice(paint: usize, row: usize, index: u32) {
    unsafe { *((paint + storage::row_choice_offset(row)) as *mut u16) = storage::mark_picked_choice(index) };
}

/// The option a stored choice shows: the picked one if it still exists, else the default.
fn shown_choice(choices: &Choices, stored: u16) -> u32 {
    let picked = storage::picked_choice(stored).filter(|&index| (index as usize) < choices.labels.len());
    picked.unwrap_or(choices.default)
}

// ---- 3. on the player's AC ------------------------------------------------------------------------------------------

/// A row's color on the player's AC (0xRRGGBB): the picked one, else the default. None while the player's data
/// isn't loaded.
pub(crate) fn color(row: usize, which: usize) -> Option<u32> {
    let settings = settings(row)?;
    let stored = game::paint_value::<u32>(storage::row_color_offset(row, which))?;
    let shown = storage::picked_color(stored).unwrap_or(settings.default_colors[which]);
    Some(storage::to_rgb(shown))
}

/// A row's choice on the player's AC, as an option's index: the picked one, else the default. None if it has no
/// choice or the player's data isn't loaded.
pub(crate) fn choice(row: usize) -> Option<u32> {
    let choices = settings(row)?.choices.as_ref()?;
    let stored = game::paint_value::<u16>(storage::row_choice_offset(row))?;
    Some(shown_choice(choices, stored))
}

/// A dynamic row's color at `offset` in the player's paint block (0xRRGGBB), if one was picked. None also while the
/// player's data isn't loaded.
pub(crate) fn picked_at(offset: usize) -> Option<u32> {
    let stored = game::paint_value::<u32>(offset)?;
    storage::picked_color(stored).map(storage::to_rgb)
}
