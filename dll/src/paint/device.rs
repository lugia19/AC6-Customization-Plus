//! DEVICE's panel: its color, and its hidden brightness.
//!
//! The game has a brightness setting for the AC's lights: DEVICE's material (90-99) drives how bright they are. But
//! DEVICE's stock row only opens the color picker, so the setting can't be reached.
//!
//! 1. paint/list.rs makes DEVICE's row open a panel. `fill_panel` gives it two entries: the game's own Color entry,
//!    and a Brightness entry that does what the game's Material entry would for the slot.
//! 2. The Brightness entry shows the material's icon and text, and opens the game's material picker.
//! 3. The material text hook renames those materials "Brightness N%", in the picker and in our entry.
//!
//! The panel is built here and not by the game's Color / Material builder, which adds a Paint Pattern entry.

use std::sync::OnceLock;
use std::sync::atomic::AtomicUsize;

use super::game_menu::{self, Closure, Description, FunctionTable, Handle, Label, with_clip};
use super::panels::{self, Entry};
use crate::game::{self, game_fn, leak_utf16, utf16};
use crate::{Hook, orig};

pub(super) fn hook() -> Hook {
    // 0x140f35c40: a material's text in the pickers, `Label* material_text(info, Label* out)`.
    // mov rax,rsp / push rdi / sub rsp,..
    (MATERIAL_TEXT_ADDR, [0x48, 0x8b, 0xc4, 0x57, 0x48, 0x81], material_text_impl as *const (), &ORIG_MATERIAL_TEXT)
}

// DEVICE's color slot, which is also its row's kind.
pub(super) const DEVICE_SLOT: u8 = 5;
const DEVICE_MATERIALS: std::ops::Range<u32> = 90..100;

/// A material's row in its param: 0x140e0cdd0(material).
fn material_row(material: u32) -> usize {
    let row_of: unsafe extern "system" fn(u32) -> usize = unsafe { game_fn(0x140e0cdd0) };
    unsafe { row_of(material) }
}

// ---- 1. the panel's entries -----------------------------------------------------------------------------------------

static BRIGHTNESS: [u16; 11] = utf16(b"Brightness\0");

/// Fills DEVICE's panel: the stock Color / Material panel clip into `clip`, and its two entries.
pub(super) unsafe fn fill_panel(list: usize, screen: usize, description: &mut Description, labels: &mut [Label; 3],
                                clip: &mut Handle) {
    // The game's own Color entry: 0x140f3b1c0(screen, description, slot, header).
    let add_color_entry: unsafe extern "system" fn(usize, usize, u8, *mut Label) = unsafe { game_fn(0x140f3b1c0) };
    let entry = Entry { screen, row: panels::NO_ROW, value: 0 };
    unsafe {
        clip.copy(list + panels::STATE_STOCK_PANEL_OFFSET);
        add_color_entry(screen, description.address(), DEVICE_SLOT, labels[0].set_game_text(panels::COLOR_TEXT));
        let header = labels[1].set(&BRIGHTNESS);
        panels::add_entry(description, header, entry, &BRIGHTNESS_CONFIRM, &BRIGHTNESS_REFRESH);
    }
}

// ---- 2. the Brightness entry ----------------------------------------------------------------------------------------

static BRIGHTNESS_REFRESH: FunctionTable = game_menu::table::<Entry>(brightness_refresh as *const ());
static BRIGHTNESS_CONFIRM: FunctionTable = game_menu::table::<Entry>(brightness_confirm as *const ());

/// Every frame: the material's text and icon, as the game's material entry shows them (0x140f47e80).
unsafe extern "system" fn brightness_refresh(this: *const Closure<Entry>, clip: usize) {
    let entry = unsafe { (*this).captures };
    unsafe {
        let material = device_material(&entry);
        let mut label = Label::new();
        material_text(material, &mut label);
        with_clip(clip, c"Value_0", |value| value.set_text(label.text()));
        label.destroy();
        with_clip(clip, c"Material", |icon_clip| show_material_icon(icon_clip, material));
    }
}

/// Confirmed: opens the game's material picker for DEVICE's slot, as the game's material entry does
/// (0x140f38320(screen, job** out, child windows, slot)).
unsafe extern "system" fn brightness_confirm(this: *const Closure<Entry>, out: *mut usize,
                                             window: usize) -> *mut usize {
    let entry = unsafe { (*this).captures };
    let Some(windows) = game_menu::child_windows(window) else { return out };
    let open: unsafe extern "system" fn(usize, *mut usize, usize, u8) = unsafe { game_fn(0x140f38320) };
    unsafe { open(entry.screen, out, windows, DEVICE_SLOT) };
    out
}

/// DEVICE's material in the selected parts' sections of the paint block being edited: 0x14045d960(out, category)
/// gives the sections, 0x14045a980(paint, sections, slot) the material.
unsafe fn device_material(entry: &Entry) -> u16 {
    let sections_of: unsafe extern "system" fn(*mut [usize; 2], u8) -> usize = unsafe { game_fn(0x14045d960) };
    let material_in: unsafe extern "system" fn(usize, *const [usize; 2], u8) -> u16 = unsafe { game_fn(0x14045a980) };
    let mut sections = [0; 2];
    unsafe {
        sections_of(&mut sections, game_menu::context_category(entry.context()));
        material_in(entry.paint(), &sections, DEVICE_SLOT)
    }
}

/// A material's text, through the game's function (and so through our hook below).
unsafe fn material_text(material: u16, out: &mut Label) {
    let text: unsafe extern "system" fn(*const u8, *mut Label) -> *mut Label = unsafe { game_fn(MATERIAL_TEXT_ADDR) };
    // The info it reads: the slot (u8 at + 0), the material's param row (+ 0x10), the material (+ 0x20).
    let mut info = [0usize; 5];
    unsafe { *(info.as_mut_ptr() as *mut u8) = DEVICE_SLOT };
    info[2] = material_row(u32::from(material));
    info[4] = usize::from(material);
    unsafe { text(info.as_ptr() as *const u8, out) };
}

/// Shows a material's icon on a clip, with the game's icon object: a handle at + 0 (destroyed like any), its image
/// at + 0x60.
unsafe fn show_material_icon(clip: &mut Handle, material: u16) {
    #[repr(C, align(16))]
    struct Icon([u8; 0x180]);
    const ICON_IMAGE_OFFSET: usize = 0x60;
    let make_icon: unsafe extern "system" fn(*mut Icon, *mut Handle) = unsafe { game_fn(0x140f44fd0) };
    let show_icon: unsafe extern "system" fn(*mut Icon, u16) = unsafe { game_fn(0x140f45260) };
    let destroy_icon_image: unsafe extern "system" fn(usize) = unsafe { game_fn(0x140f229c0) };
    let mut icon = Icon([0; 0x180]);
    unsafe {
        make_icon(&mut icon, clip);
        show_icon(&mut icon, material);
        let at = &mut icon as *mut Icon as usize;
        destroy_icon_image(at + ICON_IMAGE_OFFSET);
        game_menu::destroy_handle(at);
    }
}

// ---- 3. the materials' text -----------------------------------------------------------------------------------------

const MATERIAL_TEXT_ADDR: usize = 0x140f35c40;
static ORIG_MATERIAL_TEXT: AtomicUsize = AtomicUsize::new(0);
// The info the text function gets: the slot (u8 at + 0), the material (+ 0x20).
const INFO_MATERIAL_OFFSET: usize = 0x20;
// A material's glow: a float at + 8 of its param row.
const MATERIAL_ROW_GLOW_OFFSET: usize = 8;

/// A material's text in the pickers. The game's for DEVICE's materials is "Light Source Intensity" with the glow
/// glued on ("...1.5"); ours is "Brightness 150%", the glow as a percentage.
unsafe extern "system" fn material_text_impl(info: *const u8, out: *mut Label) -> *mut Label {
    type MaterialTextFn = unsafe extern "system" fn(*const u8, *mut Label) -> *mut Label;
    let slot = unsafe { *info };
    let material = unsafe { *(info.add(INFO_MATERIAL_OFFSET) as *const u32) };
    let is_brightness = slot == DEVICE_SLOT && DEVICE_MATERIALS.contains(&material);
    if !is_brightness {
        return unsafe { orig::<MaterialTextFn>(&ORIG_MATERIAL_TEXT)(info, out) };
    }
    let label = brightness_labels()[(material - DEVICE_MATERIALS.start) as usize];
    unsafe { (*out).set(label) }
}

/// The "Brightness N%" labels of DEVICE's materials, made once and kept (a label keeps its text's address).
fn brightness_labels() -> &'static [&'static [u16]] {
    static LABELS: OnceLock<Vec<&'static [u16]>> = OnceLock::new();
    LABELS.get_or_init(|| {
        let label = |material: u32| {
            let glow = game::read::<f32>(material_row(material) + MATERIAL_ROW_GLOW_OFFSET).unwrap_or(1.0);
            let percent = (glow * 100.0).round() as u32;
            leak_utf16(&format!("Brightness {percent}%"))
        };
        DEVICE_MATERIALS.map(label).collect()
    })
}
