//! The panels of the extra rows: what opens next to the Paint list when a row is confirmed.
//!
//! A panel is a list window with an entry per value. An entry has a header label, a refresh (fills the entry's clip
//! every frame) and an on-confirm (returns the job that opens what comes next). The game fills clip Item_N_0 of the
//! panel's clip with entry N.
//!
//! 1. At the Paint screen's setup, the hook hides our panel clips and our option list host, as the game hides its
//!    own, and keeps the screen's panel state.
//! 2. When a row is confirmed, paint/list.rs asks `build` for its panel: an entry per color, then one for its choice.
//!    (DEVICE's panel: paint/device.rs.)
//! 3. A color entry opens the game's color picker. A choice entry opens a list of options. Both write into the paint
//!    block being edited, so they preview live and cancel puts the block back.
//!
//! The clips are in the Paint movie (tools/build_gfx.py). Details: docs/paint-ui.md.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::game_menu::{self, Closure, Description, Function, FunctionTable, Handle, Label, with_clip};
use super::{device, rows};
use crate::game::{self, game_fn};
use crate::{Hook, log, orig};

pub(crate) fn hooks() -> [Hook; 2] {
    [
        // 0x140f3fd90: the Paint screen's panel setup, `set_up(panel state, content, screen, ...)`.
        // mov [rsp+10],rdx / mov [rsp+8],rcx
        (0x140f3fd90, [0x48, 0x89, 0x54, 0x24, 0x10, 0x48], set_up_panels_impl as *const (), &ORIG_SET_UP_PANELS),
        device::hook(),
    ]
}

// ---- 1. the Paint screen's setup ------------------------------------------------------------------------------------

// Our clips. Two panel clips in the Paint screen's MainContent clip (its handle at screen + 0x1da0): one for rows with
// a choice (color, color, material items), one for rows without (three color items). And the host our option lists
// open in, at the movie's root: a taller copy of the game's three-row host.
const CHOICE_PANEL_NAME: &std::ffi::CStr = c"Color_Color_Material_Select";
const COLORS_PANEL_NAME: &std::ffi::CStr = c"Color_Color_Color_Select";
const TALL_LIST_HOST_NAME: &std::ffi::CStr = c"Text_ItemList_Tall";
const SCREEN_MAIN_CONTENT_OFFSET: usize = 0x1da0;

static ORIG_SET_UP_PANELS: AtomicUsize = AtomicUsize::new(0);
// The Paint screen's panel state (`list` below), kept from its last setup.
static PANEL_STATE: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn set_up_panels_impl(list: usize, content: usize, screen: usize, a4: usize) -> usize {
    type SetUpPanelsFn = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;
    let result = unsafe { orig::<SetUpPanelsFn>(&ORIG_SET_UP_PANELS)(list, content, screen, a4) };
    PANEL_STATE.store(list, Ordering::Relaxed);
    unsafe {
        // The game looks its three panel clips up by name here and hides them; a panel shows its clip when it opens.
        for name in [CHOICE_PANEL_NAME, COLORS_PANEL_NAME] {
            with_clip(screen + SCREEN_MAIN_CONTENT_OFFSET, name, |panel| panel.set_visible(false));
        }
        // Hidden like the game's list hosts (0x140f344c0); a list window shows its host when it opens.
        with_root(entries_screen(list), |root| with_clip(root, TALL_LIST_HOST_NAME, |host| host.set_visible(false)));
    }
    result
}

// The panel state: +0 the Paint screen, +8 its owner (below), +0x78 the stock Color / Material panel clip's handle,
// +0x13c the current row's kind, +0x140 the current panel. The windows the screen has open: its stack at screen + 0x10.
const STATE_OWNER_OFFSET: usize = 8;
pub(super) const STATE_STOCK_PANEL_OFFSET: usize = 0x78;
const STATE_KIND_OFFSET: usize = 0x13c;
const STATE_PANEL_OFFSET: usize = 0x140;
const WINDOW_STACK_OFFSET: usize = 0x10;
// A panel's list widget's current entry.
const PANEL_CURRENT_ENTRY_OFFSET: usize = 0x4f0 + 0xd4;

/// Where the open Paint screen's cursor is: the current row's kind, and the entry under the cursor if it's in the
/// panel. None before the Paint screen was ever set up.
pub(crate) fn cursor() -> Option<(u32, Option<usize>)> {
    let state = PANEL_STATE.load(Ordering::Relaxed);
    if state == 0 {
        return None;
    }
    let kind = game::read::<u32>(state + STATE_KIND_OFFSET)?;
    let panel = game::read::<usize>(state + STATE_PANEL_OFFSET)?;
    let screen = game::read::<usize>(state)?;
    let in_panel = panel != 0 && is_window_open(screen + WINDOW_STACK_OFFSET, panel);
    if !in_panel {
        return Some((kind, None));
    }
    let entry = game::read::<i32>(panel + PANEL_CURRENT_ENTRY_OFFSET).map(|entry| entry as usize);
    Some((kind, entry))
}

/// 0x140c6be60(window stack, window): whether the window is open.
fn is_window_open(stack: usize, window: usize) -> bool {
    let is_open: unsafe extern "system" fn(usize, usize) -> u8 = unsafe { game_fn(0x140c6be60) };
    unsafe { is_open(stack, window) != 0 }
}

// The panel state's owner has two virtuals the game's panel builder uses, and so do we: 1 gives a value the panel's
// description takes, 2 the object the entries work on (its edit context at + 0x440). Checked: the game passes its
// own Color entry that same object.
const OWNER_DESCRIPTION_VALUE: usize = 1;
const OWNER_ENTRIES_SCREEN: usize = 2;

unsafe fn owner_virtual(list: usize, index: usize) -> usize {
    let owner = list + STATE_OWNER_OFFSET;
    unsafe {
        let vtable = *(owner as *const *const usize);
        let function: unsafe extern "system" fn(usize) -> usize = game_fn(*vtable.add(index));
        function(owner)
    }
}

unsafe fn entries_screen(list: usize) -> usize {
    unsafe { owner_virtual(list, OWNER_ENTRIES_SCREEN) }
}

/// Does `act` with the handle of the movie root of the entries' screen (0x140c8a6f0(screen + 0x10, out)): what the
/// game looks its list hosts up under.
unsafe fn with_root(screen: usize, act: impl FnOnce(usize)) {
    let root_of: unsafe extern "system" fn(usize, *mut Handle) -> *mut Handle = unsafe { game_fn(0x140c8a6f0) };
    let mut root = Handle::new();
    unsafe {
        root_of(screen + 0x10, &mut root);
        act(root.address());
        root.destroy();
    }
}

// ---- 2. building a panel --------------------------------------------------------------------------------------------

/// What an entry's functions capture.
#[derive(Clone, Copy)]
pub(super) struct Entry {
    pub(super) screen: usize,
    /// One of our rows (DEVICE's entries: NO_ROW, never read).
    pub(super) row: usize,
    /// A color entry: which color (0 the row's first). An option of a choice: its index.
    pub(super) value: usize,
}
pub(super) const NO_ROW: usize = usize::MAX;

// The entries' screen: its edit context, the game's own (three-row) option list host, and a value an option list's
// description takes.
const SCREEN_EDIT_CONTEXT_OFFSET: usize = 0x440;
const SCREEN_LIST_HOST_OFFSET: usize = 0x3d8;
const SCREEN_LIST_VALUE_OFFSET: usize = 0x438;

impl Entry {
    pub(super) unsafe fn context(&self) -> usize {
        unsafe { *((self.screen + SCREEN_EDIT_CONTEXT_OFFSET) as *const usize) }
    }

    /// The paint block being edited (the edit context's working copy).
    pub(super) unsafe fn paint(&self) -> usize {
        unsafe { game_menu::context_paint(self.context()) }
    }

    pub(super) fn closure(self, table: &'static FunctionTable) -> Closure<Entry> {
        Closure { table, captures: self }
    }
}

// The game's "Color" header text.
pub(super) const COLOR_TEXT: u32 = 0x334e6;
// A list description: the value from the owner (or the screen), set as the game's builders do.
const DESCRIPTION_VALUE_OFFSET: usize = 0xa8;

/// Builds the panel of one of our rows, or DEVICE's (None), for the Paint screen's panel state `list`. Returns the
/// panel object with one reference (its constructor's), or 0 if our panel clip isn't in the movie.
pub(crate) unsafe fn build(list: usize, row: Option<usize>) -> usize {
    unsafe {
        let screen = entries_screen(list);
        let mut description = Description::new();
        description.write(DESCRIPTION_VALUE_OFFSET, owner_virtual(list, OWNER_DESCRIPTION_VALUE));
        // The entries' headers, alive until the panel is made.
        let mut labels = [Label::new(), Label::new(), Label::new()];
        let mut clip = Handle::new();

        let has_clip = match row {
            Some(row) => {
                let found = find_row_clip(list, row, &mut clip);
                if found {
                    add_row_entries(&mut description, &mut labels, Entry { screen, row, value: 0 });
                }
                found
            }
            None => {
                device::fill_panel(list, screen, &mut description, &mut labels, &mut clip);
                true
            }
        };
        let panel = if has_clip { new_panel(list, &mut clip, &mut description) } else { 0 };
        clip.destroy();
        panel
    }
}

/// Finds the panel clip for a row into `clip`: the one with a choice item, or the one with three colors.
unsafe fn find_row_clip(list: usize, row: usize, clip: &mut Handle) -> bool {
    let name = if rows::choices(row).is_some() { CHOICE_PANEL_NAME } else { COLORS_PANEL_NAME };
    let found = unsafe {
        let paint_screen = *(list as *const usize);
        clip.find(paint_screen + SCREEN_MAIN_CONTENT_OFFSET, name)
    };
    if !found {
        log("the Paint movie has no panel for the extra rows (another mod's 02_coloring.gfx?): no panel");
    }
    found
}

/// A row's entries, in its clip's item order: its colors, then its choice.
unsafe fn add_row_entries(description: &mut Description, labels: &mut [Label; 3], entry: Entry) {
    let row = entry.row;
    unsafe {
        let first_header = match rows::color_name(row) {
            Some(name) => labels[0].set(name),
            None => labels[0].set_game_text(COLOR_TEXT),
        };
        add_entry(description, first_header, Entry { value: 0, ..entry }, &COLOR_CONFIRM, &COLOR_REFRESH);

        let extra_colors = rows::extra_color_count(row);
        for which in 1..=extra_colors {
            let header = labels[which].set(rows::color_label(row, which));
            add_entry(description, header, Entry { value: which, ..entry }, &COLOR_CONFIRM, &COLOR_REFRESH);
        }

        if let Some((title, _)) = rows::choices(row) {
            let header = labels[extra_colors + 1].set(title);
            add_entry(description, header, entry, &CHOICE_CONFIRM, &CHOICE_REFRESH);
        }
    }
}

/// Appends an entry to a panel's description: its header, its on-confirm and its refresh.
pub(super) unsafe fn add_entry(description: &mut Description, header: *mut Label, entry: Entry,
                               confirm: &'static FunctionTable, refresh: &'static FunctionTable) {
    let mut on_confirm = Function::new();
    unsafe {
        let item = game_menu::add_item(description.address(), header, on_confirm.set(entry.closure(confirm)));
        game_menu::set_function(item + game_menu::ITEM_REFRESH_OFFSET, entry.closure(refresh));
    }
}

// The game's panel object: its size, its constructor (0x140f47160, as the Color / Material builder 0x140f49590 uses
// it) and the allocator the game's builders take it from.
const PANEL_SIZE: usize = 0x1da8;
const MENU_ALLOCATOR_ADDR: usize = 0x144e2e638;

/// Makes the game's panel object from a description, on a panel clip. 0 if it couldn't be allocated.
unsafe fn new_panel(list: usize, clip: &mut Handle, description: &mut Description) -> usize {
    let allocate: unsafe extern "system" fn(usize, usize, usize) -> usize = unsafe { game_fn(0x142923280) };
    let construct: unsafe extern "system" fn(usize, *mut Handle, *mut Description, usize) -> usize =
        unsafe { game_fn(0x140f47160) };
    unsafe {
        let panel = allocate(PANEL_SIZE, 8, *(MENU_ALLOCATOR_ADDR as *const usize));
        if panel != 0 {
            // The constructor gets a copy of the clip's handle, and keeps it.
            let mut copy = Handle::new();
            construct(panel, copy.copy(clip.address()), description, list + STATE_OWNER_OFFSET);
        }
        panel
    }
}

// ---- 3a. a color entry ----------------------------------------------------------------------------------------------

static COLOR_REFRESH: FunctionTable = game_menu::table::<Entry>(color_refresh as *const ());
static COLOR_CONFIRM: FunctionTable = game_menu::table::<Entry>(color_confirm as *const ());
static ON_COLOR: FunctionTable = game_menu::table::<Entry>(on_color as *const ());

/// Every frame: the swatch, and the "R: G: B:" text.
unsafe extern "system" fn color_refresh(this: *const Closure<Entry>, clip: usize) {
    let entry = unsafe { (*this).captures };
    unsafe {
        let color = rows::stored_color(entry.paint(), entry.row, entry.value);
        let [r, g, b, _] = color.to_le_bytes();
        let text: Vec<u16> = format!("R:{r:>4}  G:{g:>4}  B:{b:>4}").encode_utf16().chain([0]).collect();
        game_menu::show_swatch(clip, color, game_menu::context_category(entry.context()));
        with_clip(clip, c"Value_0", |value| value.set_text(text.as_ptr()));
    }
}

/// Confirmed: opens the game's color picker, with the color's name as its title and `on_color` as its callback.
unsafe extern "system" fn color_confirm(this: *const Closure<Entry>, out: *mut usize, window: usize) -> *mut usize {
    let entry = unsafe { (*this).captures };
    let Some(windows) = game_menu::child_windows(window) else { return out };
    let mut title = Label::new();
    let mut callback = Function::new();
    unsafe {
        let title = title.set(rows::color_label(entry.row, entry.value));
        let color = rows::stored_color(entry.paint(), entry.row, entry.value);
        open_color_picker(entry.screen, out, windows, title, color, callback.set(entry.closure(&ON_COLOR)));
    }
    out
}

/// The picker's callback, on every change: stores the color.
unsafe extern "system" fn on_color(this: *const Closure<Entry>, color: *const u32) {
    let entry = unsafe { (*this).captures };
    unsafe { rows::store_color(entry.paint(), entry.row, entry.value, *color) };
}

/// The game's color picker: 0x140f37450(screen, job** out, child windows, title, color, on-color). Its job goes to
/// `out`.
unsafe fn open_color_picker(screen: usize, out: *mut usize, windows: usize, title: *mut Label, color: u32,
                            on_color: *mut Function) {
    type OpenFn = unsafe extern "system" fn(usize, *mut usize, usize, *mut Label, u32, *mut Function) -> usize;
    let open: OpenFn = unsafe { game_fn(0x140f37450) };
    let move_job: unsafe extern "system" fn(*mut usize, *mut usize) = unsafe { game_fn(0x140c81f20) };
    let mut job = 0;
    unsafe {
        open(screen, &mut job, windows, title, color, on_color);
        move_job(out, &mut job);
    }
}

// ---- 3b. a choice entry ---------------------------------------------------------------------------------------------

static CHOICE_REFRESH: FunctionTable = game_menu::table::<Entry>(choice_refresh as *const ());
static CHOICE_CONFIRM: FunctionTable = game_menu::table::<Entry>(choice_confirm as *const ());
static OPTION_CONFIRM: FunctionTable = game_menu::table::<Entry>(option_confirm as *const ());
static OPTION_APPLY: FunctionTable = game_menu::table::<Entry>(option_apply as *const ());

/// Every frame: the chosen option's name in the value box. The item is a material item: its icon is hidden.
unsafe extern "system" fn choice_refresh(this: *const Closure<Entry>, clip: usize) {
    let entry = unsafe { (*this).captures };
    let Some((_, labels)) = rows::choices(entry.row) else { return };
    let chosen = unsafe { rows::stored_choice(entry.paint(), entry.row) };
    let Some(label) = labels.get(chosen as usize) else { return };
    unsafe {
        with_clip(clip, c"Material", |icon| icon.set_visible(false));
        with_clip(clip, c"Value_0", |value| value.set_text(label.as_ptr()));
    }
}

/// Confirmed: opens the list of options with the current one selected, as the pattern's Size does (0x140f36ef0).
unsafe extern "system" fn choice_confirm(this: *const Closure<Entry>, out: *mut usize, window: usize) -> *mut usize {
    let entry = unsafe { (*this).captures };
    let Some(windows) = game_menu::child_windows(window) else { return out };
    unsafe {
        let mut options = option_list(entry, windows);
        open_option_list(entry.screen, out, &mut options);
    }
    out
}

// An option list's description: the windows it opens on, whether moving the cursor runs the option under it, and
// the selected option.
const DESCRIPTION_WINDOWS_OFFSET: usize = 0xea0;
const DESCRIPTION_RUN_ON_HOVER_OFFSET: usize = 0xba0;
const DESCRIPTION_SELECTED_OFFSET: usize = 0xb8;

/// The description of a choice's option list: its title and an option per label.
unsafe fn option_list(entry: Entry, windows: usize) -> Box<Description> {
    let (title, labels) = rows::choices(entry.row).unwrap_or((&[0], &[]));
    unsafe {
        let mut description = Description::new();
        description.write(DESCRIPTION_WINDOWS_OFFSET, windows);
        description.write(DESCRIPTION_VALUE_OFFSET, *((entry.screen + SCREEN_LIST_VALUE_OFFSET) as *const usize));
        // Hovering an option applies it: the preview.
        description.write(DESCRIPTION_RUN_ON_HOVER_OFFSET, 1u8);
        description.add_title(title);
        for (index, text) in labels.iter().enumerate() {
            let mut label = Label::new();
            let mut on_confirm = Function::new();
            let option = Entry { value: index, ..entry };
            description.add_option(label.set(text), on_confirm.set(option.closure(&OPTION_CONFIRM)));
        }
        description.write(DESCRIPTION_SELECTED_OFFSET, rows::stored_choice(entry.paint(), entry.row));
        description
    }
}

/// An option, confirmed or hovered: returns a job that applies it.
unsafe extern "system" fn option_confirm(this: *const Closure<Entry>, out: *mut usize) -> *mut usize {
    let entry = unsafe { (*this).captures };
    let mut apply = Function::new();
    unsafe { game_menu::function_job(out, apply.set(entry.closure(&OPTION_APPLY))) };
    out
}

unsafe extern "system" fn option_apply(this: *const Closure<Entry>) {
    let entry = unsafe { (*this).captures };
    unsafe { rows::store_choice(entry.paint(), entry.row, entry.value as u32) };
}

/// Opens an option list as a sub-window of the entries' screen. On cancel, the paint block is put back as it is
/// now. The job goes to `out`.
unsafe fn open_option_list(screen: usize, out: *mut usize, description: &mut Description) {
    // The game's jobs: put the paint block back as it is now; a list window; `first`, and on its failure (cancel)
    // `second`; a job wrapped as "a sub-window is open".
    let restore_job: unsafe extern "system" fn(usize, *mut usize) = unsafe { game_fn(0x140f3c2b0) };
    let list_job: unsafe extern "system" fn(usize, *mut usize, usize) = unsafe { game_fn(0x140f382e0) };
    let on_failure: unsafe extern "system" fn(*mut usize, *mut usize, *mut usize) = unsafe { game_fn(0x1416c4660) };
    let sub_window: unsafe extern "system" fn(usize, *mut usize, *mut usize) = unsafe { game_fn(0x140f3b490) };
    let (mut restore, mut list, mut list_or_restore) = (0, 0, 0);
    unsafe {
        restore_job(screen, &mut restore);
        with_root(screen, |root| {
            // Our tall host; without our movie, the game's. The list job copies the handle (0x140d3c9f9), so a
            // temporary one does.
            let mut host = Handle::new();
            let has_tall_host = host.find(root, TALL_LIST_HOST_NAME);
            let host_address = if has_tall_host { host.address() } else { screen + SCREEN_LIST_HOST_OFFSET };
            list_job(description.address(), &mut list, host_address);
            host.destroy();
        });
        on_failure(&mut list, &mut list_or_restore, &mut restore);
        sub_window(screen, out, &mut list_or_restore);
        // The combinators took the references they were given, except the list job's own.
        game_menu::release(list);
    }
}
