//! Puts the extra rows in the Paint screen's list, below WEATHERING, and makes them (and DEVICE) open a panel.
//!
//! The rows are list items of our own, built the way the game builds its color rows.
//!
//! 1. The game's row builder makes the Paint list. Its hook keeps the edit context it was given while it runs.
//! 2. The builder hands the finished list to the list widget. That hook appends our rows first: each with our label,
//!    our kind, a refresh that shows its color swatch every frame, and the color rows' own on-confirm.
//! 3. Confirming a row moves into "the current panel", which the game makes from the row's kind. Its switch has no
//!    case for our kinds, so the hook builds the panel (paint/panels.rs). DEVICE's stock row gets one the same way:
//!    for that it also has to count as a normal slot (paint/device.rs).
//!
//! Details: docs/paint-ui.md.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::device::DEVICE_SLOT;
use super::game_menu::{self, Closure, Function, FunctionTable, Label};
use super::{panels, rows};
use crate::{Hook, log, orig};

pub(crate) fn hooks() -> [Hook; 4] {
    [
        // 0x140f418d0: the Paint list's row builder, `build_rows(out, screen, edit context holder, clip)`.
        // jmp (the function starts elsewhere)
        (0x140f418d0, [0xe9, 0x83, 0x90, 0x55, 0x05, 0x48], build_rows_impl as *const (), &ORIG_BUILD_ROWS),
        // 0x140d3cb00: list description -> list widget, `make_list(description, out, ...)`.
        // push rbp / push rbx / push rsi / push rdi / push r14
        (0x140d3cb00, [0x40, 0x55, 0x53, 0x56, 0x57, 0x41], make_list_impl as *const (), &ORIG_MAKE_LIST),
        // 0x140f43610: the Paint row kind -> panel switch, `make_panel(list, out, kind)`.
        // mov rax,rsp / mov [rax+10],rdx
        (0x140f43610, [0x48, 0x8b, 0xc4, 0x48, 0x89, 0x50], make_panel_impl as *const (), &ORIG_MAKE_PANEL),
        // 0x14045de80: is a paint slot a normal (color row) slot, `bool is_normal_slot(u8* slot)`.
        // movzx eax,byte [rcx] / cmp al,5
        (0x14045de80, [0x0f, 0xb6, 0x01, 0x3c, 0x05, 0x74], is_normal_slot_impl as *const (), &ORIG_IS_NORMAL_SLOT),
    ]
}

// ---- 1. the row builder runs ----------------------------------------------------------------------------------------

static ORIG_BUILD_ROWS: AtomicUsize = AtomicUsize::new(0);
// The edit context the row builder was given, while it runs; 0 otherwise. Menu code runs on one thread.
static BUILDER_CONTEXT: AtomicUsize = AtomicUsize::new(0);

// `context_holder` is what the stock rows' refreshes take their edit context from (`*context_holder`).
unsafe extern "system" fn build_rows_impl(out: usize, screen: usize, context_holder: *const usize,
                                          clip: usize) -> usize {
    type BuildRowsFn = unsafe extern "system" fn(usize, usize, *const usize, usize) -> usize;
    let build_rows = unsafe { orig::<BuildRowsFn>(&ORIG_BUILD_ROWS) };
    BUILDER_CONTEXT.store(unsafe { *context_holder }, Ordering::Relaxed);
    let result = unsafe { build_rows(out, screen, context_holder, clip) };
    BUILDER_CONTEXT.store(0, Ordering::Relaxed);
    result
}

// ---- 2. the list is handed to its widget: our rows are appended -----------------------------------------------------

static ORIG_MAKE_LIST: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn make_list_impl(description: usize, out: usize, a3: usize, a4: usize) -> usize {
    type MakeListFn = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;
    // Every list in the game goes through here: only the row builder's is the Paint list.
    let context = BUILDER_CONTEXT.load(Ordering::Relaxed);
    if context != 0 {
        unsafe { append_rows(description, context) };
    }
    unsafe { orig::<MakeListFn>(&ORIG_MAKE_LIST)(description, out, a3, a4) }
}

// The Paint list as the builder makes it: COLOR SET, the six colors, PATTERN, and WEATHERING (kind 8) last.
const STOCK_ROW_COUNT: usize = 9;
const WEATHERING_KIND: i32 = 8;
// Set by the builder on the rows that open a panel (0x140f41f20): without it the list doesn't grey out around the row
// while its panel has the focus.
const ITEM_FLAG_PANEL: u8 = 8;

/// Appends the claimed rows to the Paint list's description. Only to the list exactly as the game builds it:
/// anything else (another mod's rows) is left alone.
unsafe fn append_rows(description: usize, context: usize) {
    if let Err(count) = unsafe { check_stock_list(description) } {
        log(&format!("a list of {count} rows inside the row builder isn't the Paint list as built: no rows added"));
        return;
    }
    for (row, label_text) in rows::claimed_rows() {
        let mut label = Label::new();
        let mut on_confirm = Function::new();
        unsafe {
            let on_confirm = on_confirm.set(Closure { table: &ITEM_CONFIRM, captures: () });
            let item = game_menu::add_item(description, label.set(label_text), on_confirm);
            *((item + game_menu::ITEM_KIND_OFFSET) as *mut u32) = rows::kind_of(row);
            *((item + game_menu::ITEM_FLAGS_OFFSET) as *mut u8) |= ITEM_FLAG_PANEL;
            // The refresh holds a reference on the edit context, released when the item's function is destroyed.
            game_menu::add_reference(context);
            let refresh = Closure { table: &ITEM_REFRESH, captures: Swatch { context, row } };
            game_menu::set_function(item + game_menu::ITEM_REFRESH_OFFSET, refresh);
        }
    }
}

/// Whether a description holds the Paint list as the game builds it; else how many rows it has.
unsafe fn check_stock_list(description: usize) -> Result<(), usize> {
    let (start, end) = unsafe { game_menu::items(description) };
    let count = (end - start) / game_menu::ITEM_SIZE;
    if count != STOCK_ROW_COUNT {
        return Err(count);
    }
    let last_item = end - game_menu::ITEM_SIZE;
    let last_kind = unsafe { *((last_item + game_menu::ITEM_KIND_OFFSET) as *const i32) };
    if last_kind == WEATHERING_KIND { Ok(()) } else { Err(count) }
}

// A row's refresh: its swatch. It captures the edit context and the row, as a stock color row's refresh captures the
// context and its slot (0x140f3f3a0).
#[derive(Clone, Copy)]
struct Swatch {
    context: usize,
    row: usize,
}

impl game_menu::HoldsReference for Swatch {
    fn referenced(&self) -> usize {
        self.context
    }
}

static ITEM_REFRESH: FunctionTable = game_menu::table_holding::<Swatch>(item_refresh as *const ());

/// Shows the row's first color, from the paint block being edited (so it follows the color picker).
unsafe extern "system" fn item_refresh(this: *const Closure<Swatch>, clip: usize) {
    let Swatch { context, row } = unsafe { (*this).captures };
    unsafe {
        let color = rows::stored_color(game_menu::context_paint(context), row, 0);
        game_menu::show_swatch(clip, color, game_menu::context_category(context));
    }
}

// ---- 3. a row is confirmed: its panel -------------------------------------------------------------------------------

static ITEM_CONFIRM: FunctionTable = game_menu::table::<()>(item_confirm as *const ());
// The game's own job body for moving into the current panel (0x140f43d90; its closure captures the Paint screen):
// confirm sound, the panel's cursor, the panel pushed on the screen's child windows.
static ENTER_PANEL: FunctionTable = game_menu::table::<usize>(0x140f43d90 as *const ());

/// A row's on-confirm: returns the job that moves into the current panel, as a stock color row's does. `window` is
/// the Paint screen.
unsafe extern "system" fn item_confirm(_this: *const Closure<()>, out: *mut usize, window: usize) -> *mut usize {
    let mut enter = Function::new();
    unsafe { game_menu::function_job(out, enter.set(Closure { table: &ENTER_PANEL, captures: window })) };
    out
}

static ORIG_MAKE_PANEL: AtomicUsize = AtomicUsize::new(0);

/// The current row's panel, by its kind: ours for our rows and DEVICE, the game's for the rest.
unsafe extern "system" fn make_panel_impl(list: usize, out: *mut usize, kind: u32) -> *mut usize {
    type MakePanelFn = unsafe extern "system" fn(usize, *mut usize, u32) -> *mut usize;
    let row = rows::row_of_kind(kind);
    let is_device = kind == u32::from(DEVICE_SLOT);
    if row.is_none() && !is_device {
        return unsafe { orig::<MakePanelFn>(&ORIG_MAKE_PANEL)(list, out, kind) };
    }
    unsafe {
        let panel = panels::build(list, row);
        *out = panel;
        // The list's own reference on the panel, as the game's cases add.
        if panel != 0 {
            game_menu::add_reference(panel);
        }
    }
    out
}

static ORIG_IS_NORMAL_SLOT: AtomicUsize = AtomicUsize::new(0);

/// DEVICE counts as a normal slot, so the game builds its row as a color row: one that opens a panel.
unsafe extern "system" fn is_normal_slot_impl(slot: *const u8) -> bool {
    type IsNormalSlotFn = unsafe extern "system" fn(*const u8) -> bool;
    unsafe { *slot == DEVICE_SLOT || orig::<IsNormalSlotFn>(&ORIG_IS_NORMAL_SLOT)(slot) }
}
