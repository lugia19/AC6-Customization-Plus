//! In Paint, the preview flashes the melee weapons while the cursor is on WEAPON VFX.
//!
//! The Paint screen calls the highlight every frame with what to flash orange: the selected category's part sections,
//! and the current row's color slots. Our rows have no slots, so nothing would flash.
//!
//! The hook, for the Paint screen's own call with the cursor on WEAPON VFX, asks for the weapons' units instead: both
//! on the row, the hovered entry's in the panel (nothing for the expansion entry). Details: docs/paint-ui.md.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::SLOTS;
use crate::paint::panels;
use crate::paint::rows::{self, ROW_WEAPONS};
use crate::{Hook, orig};

pub(super) fn hook() -> Hook {
    // 0x14102c4c0: the Paint preview's highlight, `highlight(model view, &sections, &color slots, filter)`.
    // mov [rsp+8],rbx / push rdi
    (0x14102c4c0, [0x48, 0x89, 0x5c, 0x24, 0x08, 0x57], highlight_entry as *const (), &ORIG_HIGHLIGHT)
}

// The sections and slots arguments: {begin, end} of u8, kept by the game by pointer (a new span restarts the flash),
// so ours are statics.
type Span = [*const u8; 2];
static UNIT_SECTIONS: [u8; 2] = [SLOTS[0].section, SLOTS[1].section];
static ALL_SLOTS: [u8; 6] = [0, 1, 2, 3, 4, 5];

fn span(bytes: &'static [u8]) -> Span {
    [bytes.as_ptr(), bytes.as_ptr_range().end]
}

static ORIG_HIGHLIGHT: AtomicUsize = AtomicUsize::new(0);

fn game_highlight(view: usize, sections: *const Span, slots: *const Span, filter: i32) {
    type HighlightFn = unsafe extern "system" fn(usize, *const Span, *const Span, i32);
    unsafe { orig::<HighlightFn>(&ORIG_HIGHLIGHT)(view, sections, slots, filter) }
}

// The call that matters is the Paint screen's update's (0x140f4e610), past its category list: it returns here.
// The hook's entry keeps the return address for the hook to check (all four argument registers are taken; the
// highlight only runs on the main thread).
const PAINT_HIGHLIGHT_RETURN: usize = 0x140f4e86e;
static HIGHLIGHT_CALLER: AtomicUsize = AtomicUsize::new(0);

#[unsafe(naked)]
unsafe extern "system" fn highlight_entry() {
    std::arch::naked_asm!(
        "mov rax, [rsp]",
        "mov [rip + {caller}], rax",
        "jmp {body}",
        caller = sym HIGHLIGHT_CALLER,
        body = sym highlight_impl,
    );
}

unsafe extern "system" fn highlight_impl(view: usize, sections: *const Span, slots: *const Span, filter: i32) {
    match weapon_units() {
        Some(units) => game_highlight(view, &span(units), &span(&ALL_SLOTS), filter),
        None => game_highlight(view, sections, slots, filter),
    }
}

/// The weapons' unit sections to flash, if this is the Paint screen's call with the cursor on WEAPON VFX.
fn weapon_units() -> Option<&'static [u8]> {
    if HIGHLIGHT_CALLER.load(Ordering::Relaxed) != PAINT_HIGHLIGHT_RETURN {
        return None;
    }
    let (kind, hovered_entry) = panels::cursor()?;
    if rows::row_of_kind(kind) != Some(ROW_WEAPONS) {
        return None;
    }
    match hovered_entry {
        // On the row itself: both weapons.
        None => Some(&UNIT_SECTIONS[..]),
        // In the panel: the entry's weapon; the expansion entry (past the units) has none.
        Some(which) => UNIT_SECTIONS.get(which..which + 1),
    }
}
