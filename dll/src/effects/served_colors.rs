//! Serves the mod's colors to the tinted effect copies (fxr/build_fxrs.mjs), as FXR external values.
//!
//! 1. At load, each feature registers its colors (lib.rs): a color is a block of nine consecutive external value IDs.
//! 2. When a color changes, the update loop works out the block's nine values (`set_channels`).
//! 3. Every time an effect reads an external value, the hook answers our IDs from the blocks.
//!
//! The file follows that order. Details: docs/tinted-copies.md.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use crate::{Hook, orig};

pub(crate) fn hooks() -> [Hook; 1] {
    // 0x142b56480: FXR external value read, `float* get(value block, float* out, i32 id)`.
    // mov [rsp+18],r8d / mov [rsp+10],rdx
    [(0x142b56480, [0x44, 0x89, 0x44, 0x24, 0x18, 0x48], get_ext_value_impl as *const (), &ORIG_GET_EXT_VALUE)]
}

// ---- 1. the blocks --------------------------------------------------------------------------------------------------

// A color's nine values, red, green, blue each: what the additive copy of an effect adds (0-2), what the subtractive
// copy removes from the background (3-5; both copies play together), and the plain color for alpha-blended particles
// (6-8).
pub(crate) const CHANNEL_COUNT: usize = 9;
const ADD: usize = 0;
const REMOVE: usize = 3;
const PLAIN: usize = 6;

/// A block's served values, as f32 bits (the hooks read them from the game's threads).
pub(crate) type Channels = [AtomicU32; CHANNEL_COUNT];

/// A color served from external value `first` on.
pub(crate) struct Block {
    pub(crate) first: i32,
    pub(crate) channels: &'static Channels,
}

static BLOCKS: OnceLock<Vec<Block>> = OnceLock::new();

/// A block's values before its color is set: 0, which the copies read as "no DLL".
pub(crate) const fn unset() -> Channels {
    [const { AtomicU32::new(0) }; CHANNEL_COUNT]
}

pub(crate) fn register(blocks: Vec<Block>) {
    assert!(BLOCKS.set(blocks).is_ok(), "external value blocks registered twice");
}

// ---- 2. a color's values --------------------------------------------------------------------------------------------

/// Serves a 0xRRGGBB color on a block. Per channel c (0-1):
/// - add: c for bright colors (what looked right in game). For dark ones its linear intensity: the flames multiply
///   it into HDR colors up to ~50, so #050505 at 0.02 would still leave those above 1 (white).
/// - remove: what the color lacks (1 - c), for dark colors only. Additive flames can't get darker than their
///   background, so dark red darkens it in green and blue.
/// - plain: c.
///
/// Each is served as 1 + the value, so that 0 can mean "no DLL".
pub(crate) fn set_channels(served: &Channels, rgb: u32) {
    let rgb = channels(rgb);
    let brightest = rgb.iter().copied().fold(0.0, f32::max);
    let bright = brightness(brightest);
    let serve = |channel: usize, value: f32| served[channel].store((1.0 + value).to_bits(), Ordering::Relaxed);
    for (i, c) in rgb.into_iter().enumerate() {
        let linear = srgb_to_linear(c);
        serve(ADD + i, linear + (c - linear) * bright);
        serve(REMOVE + i, (1.0 - c) * (1.0 - bright));
        serve(PLAIN + i, c);
    }
}

/// 0xRRGGBB as red, green, blue (0-1).
pub(crate) fn channels(rgb: u32) -> [f32; 3] {
    [16, 8, 0].map(|shift| (rgb >> shift & 0xFF) as f32 / 255.0)
}

/// How bright a color counts as, from its brightest channel (0-1): 0 = dark (64/255 or less), 1 = bright (160/255 or
/// more), smoothly in between.
fn brightness(brightest: f32) -> f32 {
    let t = ((brightest * 255.0 - 64.0) / 96.0).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t) // smoothstep
}

/// sRGB (what the color picker shows) to linear light.
fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

// ---- 3. the read ----------------------------------------------------------------------------------------------------

static ORIG_GET_EXT_VALUE: AtomicUsize = AtomicUsize::new(0);

/// The game's own read: the value from the effect's value block.
fn game_get_ext_value(value_block: *mut u8, out: *mut u32, id: i32) -> *mut u32 {
    type GetFn = unsafe extern "system" fn(*mut u8, *mut u32, i32) -> *mut u32;
    unsafe { orig::<GetFn>(&ORIG_GET_EXT_VALUE)(value_block, out, id) }
}

/// Called for every external value read of every effect. Nothing else provides our IDs, so the game's read is
/// skipped for them.
unsafe extern "system" fn get_ext_value_impl(value_block: *mut u8, out: *mut u32, id: i32) -> *mut u32 {
    let Some(value) = served(id) else { return game_get_ext_value(value_block, out, id) };
    if out.is_null() {
        return game_get_ext_value(value_block, out, id);
    }
    unsafe { *out = value.load(Ordering::Relaxed) };
    out
}

/// The served value with this ID, if it's in one of our blocks.
fn served(id: i32) -> Option<&'static AtomicU32> {
    for block in BLOCKS.get()? {
        let Ok(channel) = usize::try_from(id - block.first) else { continue };
        if let Some(value) = block.channels.get(channel) {
            return Some(value);
        }
    }
    None
}
