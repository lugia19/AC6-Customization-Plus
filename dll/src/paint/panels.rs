//! The panels of our rows and DEVICE's, built here (docs/paint-ui.md).
//!
//! A panel is a list window: a description filled with items (a header label, an on-confirm std::function returning
//! the job that opens what comes next, a refresh std::function filling the item's clip every frame), made into the
//! game's panel object (0x140f47160, as the Color / Material builder 0x140f49590 does) on a panel clip. Entry N fills
//! clip Item_N_0.
//! - Our rows: their color, a second color, the choices, a third color, all ours, on the rows' own panel clip (a copy
//!   of the Color / Material one with color, color, material, color items, tools/build_gfx.py).
//! - DEVICE (the game has its brightness, switched off at the row: its material, 90-99, drives how bright the AC's
//!   lights are): the game's own Color entry, and a Brightness entry doing what the game's Material entry would for its
//!   slot (the stock material picker; the material text hook labels those materials "Brightness N%"), on the stock
//!   Color / Material clip. Built here rather than by the game's builder, which adds a Paint Pattern entry.
//! A color opens the game's color picker with our title, color and callback; a choice opens a list of options (the
//! game's command list, as the pattern's Size does). Both write into the edit context's working paint block, so the
//! picker and the list preview live and cancel puts the block back.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::game::{self, game_fn, leak_utf16, utf16};
use crate::paint::rows;
use crate::paint::game_menu::{self, Closure, Description, Function, FunctionTable, Handle, Label, with_clip};
use crate::{Hook, log, orig};

pub(crate) const DEVICE_SLOT: u8 = 5;
static BRIGHTNESS: [u16; 11] = utf16(b"Brightness\0");
// DEVICE's materials, and where their glow is: a float at + 8 of the material's param row (0x140e0cdd0(material)).
const DEVICE_MATERIALS: std::ops::Range<u32> = 90..100;
const MATERIAL_ROW_GLOW_OFFSET: usize = 8;
static ORIG_MATERIAL_TEXT: AtomicUsize = AtomicUsize::new(0);

// The rows' panel clips, in the Paint screen's MainContent clip (its handle at screen + 0x1da0): one for rows with a
// choice, one for rows without (tools/build_gfx.py). At screen setup (0x140f3fd90) the game looks its three panel clips
// up there by name and hides them; the setup hook does the same for ours.
const CHOICE_PANEL_NAME: &std::ffi::CStr = c"Color_Color_Material_Select";
const COLORS_PANEL_NAME: &std::ffi::CStr = c"Color_Color_Color_Select";
const SCREEN_MAIN_CONTENT_OFFSET: usize = 0x1da0;
static ORIG_SET_UP_PANELS: AtomicUsize = AtomicUsize::new(0);

// The object the entries get (see `build`): its edit context, the list window hosting option lists, and a value an
// option list's description takes from it.
const SCREEN_EDIT_CONTEXT_OFFSET: usize = 0x440;
const SCREEN_LIST_HOST_OFFSET: usize = 0x3d8;
const SCREEN_LIST_DATA_OFFSET: usize = 0x438;
// Where our option lists open: a taller copy of the game's host (Text_ItemList, the one at + 0x3d8: three rows) at
// the movie's root (tools/build_gfx.py).
const TALL_LIST_HOST_NAME: &std::ffi::CStr = c"Text_ItemList_Tall";
// The Color / Material panel clip's handle in the panel state, and the owner the panels get.
const LIST_STOCK_PANEL_OFFSET: usize = 0x78;
const LIST_OWNER_OFFSET: usize = 8;
// The game's panel object: its size, and the allocator the game's builders take it from.
const PANEL_SIZE: usize = 0x1da8;
const MENU_ALLOCATOR_ADDR: usize = 0x144e2e638;
// The game's "Color" header text.
const COLOR_TEXT: u32 = 0x334e6;

pub(crate) fn hooks() -> [Hook; 2] {
    [
        // 0x140f3fd90: the Paint screen's panel setup, `set_up(panel state, content, screen, ...)`.
        // mov [rsp+10],rdx / mov [rsp+8],rcx
        (0x140f3fd90, [0x48, 0x89, 0x54, 0x24, 0x10, 0x48], set_up_panels_impl as *const (), &ORIG_SET_UP_PANELS),
        // 0x140f35c40: a material's text in the pickers, `Label* material_text(info, Label* out)`.
        // mov rax,rsp / push rdi / sub rsp,..
        (0x140f35c40, [0x48, 0x8b, 0xc4, 0x57, 0x48, 0x81], material_text_impl as *const (), &ORIG_MATERIAL_TEXT),
    ]
}

type SetUpPanelsFn = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;

unsafe extern "system" fn set_up_panels_impl(list: usize, content: usize, screen: usize, a4: usize) -> usize {
    let result = unsafe { orig::<SetUpPanelsFn>(&ORIG_SET_UP_PANELS)(list, content, screen, a4) };
    PANEL_STATE.store(list, Ordering::Relaxed);
    unsafe {
        for name in [CHOICE_PANEL_NAME, COLORS_PANEL_NAME] {
            with_clip(screen + SCREEN_MAIN_CONTENT_OFFSET, name, |panel| panel.set_visible(false));
        }
        // Hidden like the game's list hosts (0x140f344c0); the list window shows its host when it opens.
        with_root(entries_screen(list), |root| with_clip(root, TALL_LIST_HOST_NAME, |host| host.set_visible(false)));
    }
    result
}

// The panel state (the MainContent screen + 0x2618; docs/paint-ui.md), kept from the Paint screen's
// last setup: the current row's kind, the current panel (its window stack at [state] + 0x10).
static PANEL_STATE: AtomicUsize = AtomicUsize::new(0);
const STATE_KIND_OFFSET: usize = 0x13c;
const STATE_PANEL_OFFSET: usize = 0x140;
const WINDOW_STACK_OFFSET: usize = 0x10;
// The panel's list widget's current entry.
const PANEL_WIDGET_CURRENT_OFFSET: usize = 0x4f0 + 0xd4;

/// Where the open Paint screen's cursor is: the current row's kind, and the entry under the cursor if it's in the
/// panel. Only while the Paint screen is open.
pub(crate) fn cursor() -> Option<(u32, Option<usize>)> {
    let state = PANEL_STATE.load(Ordering::Relaxed);
    if state == 0 {
        return None;
    }
    let kind = game::read::<u32>(state + STATE_KIND_OFFSET)?;
    let panel = game::read::<usize>(state + STATE_PANEL_OFFSET)?;
    let stack = game::read::<usize>(state)? + WINDOW_STACK_OFFSET;
    // 0x140c6be60(stack, window): whether the window is open (the cursor's in the panel).
    let is_open: unsafe extern "system" fn(usize, usize) -> u8 = unsafe { game_fn(0x140c6be60) };
    let entry = (panel != 0 && unsafe { is_open(stack, panel) } != 0)
        .then(|| game::read::<i32>(panel + PANEL_WIDGET_CURRENT_OFFSET))
        .flatten()
        .map(|entry| entry as usize);
    Some((kind, entry))
}

/// The object the panel state's owner gives the entries (its virtual 2; see `build`).
unsafe fn entries_screen(list: usize) -> usize {
    let owner = list + LIST_OWNER_OFFSET;
    unsafe {
        let screen: unsafe extern "system" fn(usize) -> usize = game_fn(*(*(owner as *const *const usize)).add(2));
        screen(owner)
    }
}

/// Does `act` with the handle of the movie root of the entries' screen (0x140c8a6f0(screen + 0x10, out), what the
/// game looks its list hosts up under).
unsafe fn with_root(screen: usize, act: impl FnOnce(usize)) {
    let root_of: unsafe extern "system" fn(usize, *mut Handle) -> *mut Handle = unsafe { game_fn(0x140c8a6f0) };
    let mut root = Handle::new();
    unsafe {
        root_of(screen + 0x10, &mut root);
        act(root.address());
        root.destroy();
    }
}

// ---- what an entry is about ----------------------------------------------------------------------------------------

/// DEVICE, where an entry's `row` would be (its entries never read it).
const DEVICE: usize = usize::MAX;

/// What our std::functions capture.
#[derive(Clone, Copy)]
struct Entry {
    screen: usize,
    /// One of our rows, or DEVICE.
    row: usize,
    /// A color: which (0 the row's color, 1 and 2 its extra ones). An option: its index.
    value: usize,
}

impl Entry {
    unsafe fn context(&self) -> usize {
        unsafe { *((self.screen + SCREEN_EDIT_CONTEXT_OFFSET) as *const usize) }
    }

    /// The edit context's working paint block.
    unsafe fn paint(&self) -> usize {
        unsafe { game_menu::context_paint(self.context()) }
    }

    unsafe fn color(&self) -> u32 {
        unsafe { rows::stored_color(self.paint(), self.row, self.value) }
    }

    fn choices(&self) -> (&'static [u16], &'static [&'static [u16]]) {
        rows::choices(self.row).unwrap_or((&[0], &[]))
    }

    unsafe fn choice(&self) -> usize {
        unsafe { rows::stored_choice(self.paint(), self.row) as usize }
    }

    /// DEVICE's material in the selected parts' sections (0x14045d960(out, category), 0x14045a980(paint, sections,
    /// slot)).
    unsafe fn device_material(&self) -> u16 {
        let sections_of: unsafe extern "system" fn(*mut [usize; 2], u8) -> usize = unsafe { game_fn(0x14045d960) };
        let read: unsafe extern "system" fn(usize, *const [usize; 2], u8) -> u16 = unsafe { game_fn(0x14045a980) };
        let mut sections = [0; 2];
        unsafe {
            sections_of(&mut sections, game_menu::context_category(self.context()));
            read(self.paint(), &sections, DEVICE_SLOT)
        }
    }

    fn closure(self, table: &'static FunctionTable) -> Closure<Entry> {
        Closure { table, captures: self }
    }
}

static COLOR_REFRESH: FunctionTable = game_menu::table::<Entry>(color_refresh as *const ());
static COLOR_CONFIRM: FunctionTable = game_menu::table::<Entry>(color_confirm as *const ());
static ON_COLOR: FunctionTable = game_menu::table::<Entry>(on_color as *const ());
static CHOICE_REFRESH: FunctionTable = game_menu::table::<Entry>(choice_refresh as *const ());
static CHOICE_CONFIRM: FunctionTable = game_menu::table::<Entry>(choice_confirm as *const ());
static OPTION_CONFIRM: FunctionTable = game_menu::table::<Entry>(option_confirm as *const ());
static OPTION_APPLY: FunctionTable = game_menu::table::<Entry>(option_apply as *const ());
static BRIGHTNESS_REFRESH: FunctionTable = game_menu::table::<Entry>(brightness_refresh as *const ());
static BRIGHTNESS_CONFIRM: FunctionTable = game_menu::table::<Entry>(brightness_confirm as *const ());

// ---- colors ----------------------------------------------------------------------------------------------------------

/// The swatch and "R: G: B:" text.
unsafe extern "system" fn color_refresh(this: *const Closure<Entry>, clip: usize) {
    let entry = unsafe { (*this).captures };
    let color = unsafe { entry.color() };
    let [r, g, b, _] = color.to_le_bytes();
    let text: Vec<u16> = format!("R:{r:>4}  G:{g:>4}  B:{b:>4}").encode_utf16().chain([0]).collect();
    unsafe {
        game_menu::show_swatch(clip, color, game_menu::context_category(entry.context()));
        with_clip(clip, c"Value_0", |value| value.set_text(text.as_ptr()));
    }
}

/// Opens the game's color picker (0x140f37450(screen, job** out, child windows, title, color, on-color)).
unsafe extern "system" fn color_confirm(this: *const Closure<Entry>, out: *mut usize, window: usize) -> *mut usize {
    let entry = unsafe { (*this).captures };
    let Some(windows) = game_menu::child_windows(window) else { return out };
    let open: unsafe extern "system" fn(usize, *mut usize, usize, *mut Label, u32, *mut Function) -> usize = unsafe { game_fn(0x140f37450) };
    let move_job: unsafe extern "system" fn(*mut usize, *mut usize) = unsafe { game_fn(0x140c81f20) };
    let mut title = Label::new();
    let mut on_color = Function::new();
    let mut job = 0;
    unsafe {
        open(entry.screen, &mut job, windows, title.set(rows::color_label(entry.row, entry.value)), entry.color(),
             on_color.set(entry.closure(&ON_COLOR)));
        move_job(out, &mut job);
    }
    out
}

/// The picker's callback, on every change.
unsafe extern "system" fn on_color(this: *const Closure<Entry>, color: *const u32) {
    let entry = unsafe { (*this).captures };
    unsafe { rows::store_color(entry.paint(), entry.row, entry.value, *color) };
}

// ---- choices ---------------------------------------------------------------------------------------------------------

/// The choice's name in the value box; the item's material icon hidden.
unsafe extern "system" fn choice_refresh(this: *const Closure<Entry>, clip: usize) {
    let entry = unsafe { (*this).captures };
    let Some(label) = entry.choices().1.get(unsafe { entry.choice() }) else { return };
    unsafe {
        with_clip(clip, c"Material", |icon| icon.set_visible(false));
        with_clip(clip, c"Value_0", |value| value.set_text(label.as_ptr()));
    }
}

/// Opens the list of options, the current one selected (as the pattern's Size does, 0x140f36ef0).
unsafe extern "system" fn choice_confirm(this: *const Closure<Entry>, out: *mut usize, window: usize) -> *mut usize {
    let entry = unsafe { (*this).captures };
    let Some(windows) = game_menu::child_windows(window) else { return out };
    let (title, labels) = entry.choices();
    let restore_job: unsafe extern "system" fn(usize, *mut usize) = unsafe { game_fn(0x140f3c2b0) };
    let list_job: unsafe extern "system" fn(usize, *mut usize, usize) = unsafe { game_fn(0x140f382e0) };
    let on_failure: unsafe extern "system" fn(*mut usize, *mut usize, *mut usize) = unsafe { game_fn(0x1416c4660) };
    let sub_window: unsafe extern "system" fn(usize, *mut usize, *mut usize) = unsafe { game_fn(0x140f3b490) };
    unsafe {
        let mut description = Description::new();
        description.write(0xea0, windows);
        description.write(0xa8, *((entry.screen + SCREEN_LIST_DATA_OFFSET) as *const usize));
        // Run an option's on-confirm with the cursor on it: the preview.
        description.write(0xba0, 1u8);
        description.add_title(title);
        for (index, text) in labels.iter().enumerate() {
            let mut label = Label::new();
            let mut option = Function::new();
            description.add_option(label.set(text), option.set(Entry { value: index, ..entry }.closure(&OPTION_CONFIRM)));
        }
        description.write(0xb8, entry.choice() as u32);
        // The list window (on the screen's list host), then on failure (cancel) the paint block as it is now, all
        // inside the "sub-window open" wrapper. The combinators take the references they're given (restore, list
        // with failure), except the list window job itself, released here.
        let (mut restore, mut list, mut list_with_failure) = (0, 0, 0);
        restore_job(entry.screen, &mut restore);
        // The list job copies the host's handle (0x140d3c9f9), so a temporary one does. Without our movie: the game's.
        with_root(entry.screen, |root| {
            let mut host = Handle::new();
            let tall = host.find(root, TALL_LIST_HOST_NAME);
            list_job(description.address(), &mut list, if tall { host.address() } else { entry.screen + SCREEN_LIST_HOST_OFFSET });
            host.destroy();
        });
        on_failure(&mut list, &mut list_with_failure, &mut restore);
        sub_window(entry.screen, out, &mut list_with_failure);
        game_menu::release(list);
    }
    out
}

/// An option, chosen or previewed: a job that stores it.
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

// ---- DEVICE's brightness: the game's material entry, for its slot ----------------------------------------------------

/// The material's icon and text, as the game's material entry does (0x140f47e80).
unsafe extern "system" fn brightness_refresh(this: *const Closure<Entry>, clip: usize) {
    #[repr(C, align(16))]
    struct Icon([u8; 0x180]);
    let entry = unsafe { (*this).captures };
    let material = unsafe { entry.device_material() };
    let material_row: unsafe extern "system" fn(u32) -> usize = unsafe { game_fn(0x140e0cdd0) };
    let text: unsafe extern "system" fn(*const u8, *mut Label) -> *mut Label = unsafe { game_fn(0x140f35c40) };
    let make_icon: unsafe extern "system" fn(*mut Icon, *mut Handle) = unsafe { game_fn(0x140f44fd0) };
    let show_icon: unsafe extern "system" fn(*mut Icon, u16) = unsafe { game_fn(0x140f45260) };
    let destroy_icon_image: unsafe extern "system" fn(usize) = unsafe { game_fn(0x140f229c0) };
    unsafe {
        let mut label = Label::new();
        // What the text function reads: the slot (u8 at + 0), the material's param row (+ 0x10), the material (+ 0x20).
        let mut words = [0usize; 5];
        *(words.as_mut_ptr() as *mut u8) = DEVICE_SLOT;
        words[2] = material_row(material as u32);
        words[4] = material as usize;
        text(words.as_ptr() as *const u8, &mut label);
        with_clip(clip, c"Value_0", |value| value.set_text(label.text()));
        label.destroy();
        // The icon: a handle at + 0 (destroyed like any), its image at + 0x60.
        with_clip(clip, c"Material", |handle| {
            let mut icon = Icon([0; 0x180]);
            make_icon(&mut icon, handle);
            show_icon(&mut icon, material);
            let at = &mut icon as *mut Icon as usize;
            destroy_icon_image(at + 0x60);
            game_menu::destroy_handle(at);
        });
    }
}

/// The material picker's and our Brightness entry's text for a material (0x140f35c40(info, out): the slot, u8 at
/// + 0; the material, + 0x20). The game's for DEVICE is "Light Source Intensity" with the glow glued on ("...1.5");
/// ours: "Brightness 150%", the glow as a percentage. Made once and kept (a label keeps its text's address).
unsafe extern "system" fn material_text_impl(info: *const u8, out: *mut Label) -> *mut Label {
    static LABELS: OnceLock<Vec<&'static [u16]>> = OnceLock::new();
    let material = unsafe { *(info.add(0x20) as *const u32) };
    if unsafe { *info } != DEVICE_SLOT || !DEVICE_MATERIALS.contains(&material) {
        type MaterialTextFn = unsafe extern "system" fn(*const u8, *mut Label) -> *mut Label;
        return unsafe { orig::<MaterialTextFn>(&ORIG_MATERIAL_TEXT)(info, out) };
    }
    let labels = LABELS.get_or_init(|| {
        let material_row: unsafe extern "system" fn(u32) -> usize = unsafe { game_fn(0x140e0cdd0) };
        DEVICE_MATERIALS
            .map(|material| {
                let glow = game::read::<f32>(unsafe { material_row(material) } + MATERIAL_ROW_GLOW_OFFSET).unwrap_or(1.0);
                leak_utf16(&format!("Brightness {}%", (glow * 100.0).round() as u32))
            })
            .collect()
    });
    unsafe { (*out).set(labels[(material - DEVICE_MATERIALS.start) as usize]) }
}

/// Opens the game's material picker for DEVICE (0x140f38320(screen, out, child windows, slot)), as the game's
/// material entry does.
unsafe extern "system" fn brightness_confirm(this: *const Closure<Entry>, out: *mut usize, window: usize) -> *mut usize {
    let entry = unsafe { (*this).captures };
    let Some(windows) = game_menu::child_windows(window) else { return out };
    let open: unsafe extern "system" fn(usize, *mut usize, usize, u8) = unsafe { game_fn(0x140f38320) };
    unsafe { open(entry.screen, out, windows, DEVICE_SLOT) };
    out
}

// ---- the panel -------------------------------------------------------------------------------------------------------

/// Builds the panel of one of our rows (`row`), or of DEVICE (None), for the Paint screen's panel state `list`.
/// Returns the panel object (one reference, the constructor's), or 0 if the rows' panel clip isn't in the movie.
pub(crate) unsafe fn build(list: usize, row: Option<usize>) -> usize {
    // Two objects: the Paint screen (list[0]: its movie clips), and the one the owner gives the entries (its edit
    // context at + 0x440), as the game's builder does (owner virtuals 1 and 2; checked: the game passes its own Color
    // entry the same object).
    let paint_screen = unsafe { *(list as *const usize) };
    let owner = list + LIST_OWNER_OFFSET;
    let owner_fn = |index: usize| -> unsafe extern "system" fn(usize) -> usize { unsafe { game_fn(*(*(owner as *const *const usize)).add(index)) } };
    let screen = unsafe { owner_fn(2)(owner) };
    let entry = Entry { screen, row: row.unwrap_or(DEVICE), value: 0 };
    unsafe {
        let mut description = Description::new();
        description.write(0xa8, owner_fn(1)(owner));
        let add = |description: &mut Description, label: *mut Label, confirm: &'static FunctionTable, refresh: &'static FunctionTable, value| {
            let mut function = Function::new();
            let item = game_menu::add_item(description.address(), label, function.set(Entry { value, ..entry }.closure(confirm)));
            game_menu::set_function(item + game_menu::ITEM_REFRESH_OFFSET, Entry { value, ..entry }.closure(refresh));
        };
        let mut labels = [Label::new(), Label::new(), Label::new()];
        // The panel clip's handle; the constructor gets a copy of it (and keeps that).
        let mut clip = Handle::new();
        match row {
            Some(row) => {
                let name = if rows::choices(row).is_some() { CHOICE_PANEL_NAME } else { COLORS_PANEL_NAME };
                if !clip.find(paint_screen + SCREEN_MAIN_CONTENT_OFFSET, name) {
                    log("the Paint movie has no panel for the extra rows (another mod's 02_coloring.gfx?): no panel");
                    clip.destroy();
                    return 0;
                }
                // In the clip's order: the colors, then the choice.
                let color_header = match rows::color_name(row) {
                    Some(name) => labels[0].set(name),
                    None => labels[0].set_game_text(COLOR_TEXT),
                };
                add(&mut description, color_header, &COLOR_CONFIRM, &COLOR_REFRESH, 0);
                let colors = rows::extra_color_count(row);
                for which in 1..=colors {
                    add(&mut description, labels[which].set(rows::color_label(row, which)), &COLOR_CONFIRM,
                        &COLOR_REFRESH, which);
                }
                if let Some((title, _)) = rows::choices(row) {
                    add(&mut description, labels[colors + 1].set(title), &CHOICE_CONFIRM, &CHOICE_REFRESH, 0);
                }
            }
            None => {
                clip.copy(list + LIST_STOCK_PANEL_OFFSET);
                // The game's own Color entry: 0x140f3b1c0(screen, description, slot, label).
                let add_color: unsafe extern "system" fn(usize, usize, u8, *mut Label) = game_fn(0x140f3b1c0);
                add_color(screen, description.address(), DEVICE_SLOT, labels[0].set_game_text(COLOR_TEXT));
                add(&mut description, labels[1].set(&BRIGHTNESS), &BRIGHTNESS_CONFIRM, &BRIGHTNESS_REFRESH, 0);
            }
        }
        let allocate: unsafe extern "system" fn(usize, usize, usize) -> usize = game_fn(0x142923280);
        let construct: unsafe extern "system" fn(usize, *mut Handle, *mut Description, usize) -> usize = game_fn(0x140f47160);
        let panel = allocate(PANEL_SIZE, 8, *(MENU_ALLOCATOR_ADDR as *const usize));
        if panel != 0 {
            let mut copy = Handle::new();
            construct(panel, copy.copy(clip.address()), &mut *description, owner);
        }
        clip.destroy();
        panel
    }
}
