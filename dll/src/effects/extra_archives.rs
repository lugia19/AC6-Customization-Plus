//! Loads our own effect and material archives next to the game's, instead of replacing the game's. They hold only what
//! the mod adds, so mods that ship the game's archives still work.
//!
//! 1. At boot, right after the game loads its materials, we load ours: before any effect model is created (a model
//!    binds its materials by name, once).
//! 2. When the game loads its common effects (once per process), we load ours with the same load group, so the game's
//!    load wait covers them too.
//!
//! Both are loaded once and kept for the session. The paths are build.py's OWN_MATERIALS / OWN_EFFECTS. Details:
//! docs/extra-archives.md.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::game::{self, game_fn, utf16};
use crate::{Hook, log, orig};

pub(crate) fn hooks() -> [Hook; 2] {
    [
        // 0x14129dbf0: the boot's material load step (AllMaterial), `load(step)`.
        // push rbx / sub rsp,20
        (0x14129dbf0, [0x40, 0x53, 0x48, 0x83, 0xec, 0x20], materials_step_impl as *const (), &ORIG_MATERIALS_STEP),
        // 0x141260380: InGameStayStep's load step (SfxBnd_CommonEffects), `load(step)`.
        // mov [rsp+8],rbx / push rdi
        (0x141260380, [0x48, 0x89, 0x5c, 0x24, 0x08, 0x57], stay_load_impl as *const (), &ORIG_STAY_LOAD),
    ]
}

type StepFn = unsafe extern "system" fn(usize);
// The game's archive loads: `handle load(owner, const wchar_t* path, argument)`.
type LoadFn = unsafe extern "system" fn(usize, *const u16, usize) -> usize;

/// Runs `load` unless it already succeeded once: the game's debug reloads run these steps again. Never released.
fn load_once(loaded: &AtomicBool, what: &str, load: impl FnOnce() -> Option<usize>) {
    if loaded.load(Ordering::Relaxed) {
        return;
    }
    let handle = load().unwrap_or(0);
    if handle == 0 {
        log(&format!("archives: couldn't request our {what}"));
        return;
    }
    loaded.store(true, Ordering::Relaxed);
    log(&format!("archives: requested our {what}"));
}

// ---- 1. materials, at boot ------------------------------------------------------------------------------------------

static MATERIALS_PATH: [u16; 38] = utf16(b"material:/CustomizationPlus.matbinbnd\0");
// `handle Load<MtdbndFileCap>(CSFile, path, 0)`, and CSFile's static pointer.
const MATERIAL_LOAD_ADDR: usize = 0x1403d2870;
const CS_FILE_ADDR: usize = 0x144e00c50;

static ORIG_MATERIALS_STEP: AtomicUsize = AtomicUsize::new(0);
static MATERIALS_LOADED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn materials_step_impl(step: usize) {
    unsafe { orig::<StepFn>(&ORIG_MATERIALS_STEP)(step) };
    load_once(&MATERIALS_LOADED, "materials", || {
        let cs_file = game::read::<usize>(CS_FILE_ADDR).filter(|&file| file != 0)?;
        let load: LoadFn = unsafe { game_fn(MATERIAL_LOAD_ADDR) };
        Some(unsafe { load(cs_file, MATERIALS_PATH.as_ptr(), 0) })
    });
}

// ---- 2. effects, with the game's common effects ---------------------------------------------------------------------

static EFFECTS_PATH: [u16; 40] = utf16(b"sfxbnd:/SfxBnd_CustomizationPlus.ffxbnd\0");
// `handle load(effect manager, path, load group)`, the manager's static pointer, and the step's load group.
const EFFECT_LOAD_ADDR: usize = 0x141623c10;
const EFFECT_MANAGER_ADDR: usize = 0x144e29820;
const STEP_LOAD_GROUP_OFFSET: usize = 0xb8;

static ORIG_STAY_LOAD: AtomicUsize = AtomicUsize::new(0);
static EFFECTS_LOADED: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn stay_load_impl(step: usize) {
    unsafe { orig::<StepFn>(&ORIG_STAY_LOAD)(step) };
    load_once(&EFFECTS_LOADED, "effects", || {
        let manager = game::read::<usize>(EFFECT_MANAGER_ADDR).filter(|&manager| manager != 0)?;
        let load: LoadFn = unsafe { game_fn(EFFECT_LOAD_ADDR) };
        Some(unsafe { load(manager, EFFECTS_PATH.as_ptr(), step + STEP_LOAD_GROUP_OFFSET) })
    });
}
