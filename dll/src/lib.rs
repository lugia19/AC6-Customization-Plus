//! More to set in the Paint screen (Armored Core VI 1.09.1): rows below WEATHERING, for the whole AC, the DEVICE row's
//! hidden brightness setting, and melee weapon colors.
//! - paint/: the extra rows. rows.rs (what they are: a color, optionally a choice and more colors), storage.rs (their
//!   values, saved with the AC), list.rs (the rows in the Paint list), panels.rs (their panels), device.rs (DEVICE's
//!   brightness), game_menu.rs (the game's menu plumbing they use).
//! - Features: thrusters.rs (the THRUSTERS row: flames), hud/ (the HUD row: mod.rs, movie.rs), weapons/ (melee weapon
//!   colors, the WEAPON VFX row: mod.rs, materials.rs, highlight.rs, hit_effects.rs).
//! - effects/: served_colors.rs (the colors served to the tinted effect copies), generator_type.rs (the player's own
//!   columns in the generator-dependent effect tables), extra_archives.rs (our effect and material archives, loaded
//!   next to the game's).
//! - game.rs: memory helpers, shared pointer chains.
//!
//! Hooks:
//! - 4 Paint list functions, in paint/list.rs; the panels' setup, in paint/panels.rs; the material text (DEVICE's
//!   labels), in paint/device.rs.
//! - 0x142b56480 FXR external value read, in effects/served_colors.rs.
//! - 0x140829de0 a character's generator color type, 0x1415cdd90 / 0x1415ce050 the effect tables' lookups,
//!   0x140698380 the bullet effect spawn and 0x1408f0190 the muzzle flash spawn, in effects/generator_type.rs.
//! - 0x141260380 the in-game stay load (effects) and 0x14129dbf0 the boot material load: our archives, in
//!   effects/extra_archives.rs.
//! - 0x141609040 menu movie lookup and 0x1415f40b0 the Scaleform file opener: the HUD's look, in hud/mod.rs.
//! - 0x1410ff770 a part model's paint: the player's weapon models' color entries; 0x14102c4c0 the Paint preview's
//!   highlight: WEAPON VFX flashes the weapons; in weapons/materials.rs and weapons/highlight.rs.
//! - 0x140995870 / 0x140995780 hit effect dispatchers and 0x140b9f390 the hit effect list: the player's melee hits'
//!   tinted copies, in weapons/hit_effects.rs.
//! The game's Arxan protection restores code it guards to its original bytes at irregular times, silently removing
//! hooks: the mod's me3 profile turns it off (disable_arxan).
//!
//! One thread applies the features' settings when they change (update_loop). Logs to
//! Game\debug-logs\customization_plus.log.

mod effects;
mod game;
mod hud;
mod paint;
mod thrusters;
mod weapons;

use effects::{extra_archives, generator_type, served_colors};
use paint::{list, panels};
use weapons::hit_effects;

use std::fs::File;
use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use retour::RawDetour;

const UPDATE_INTERVAL: Duration = Duration::from_millis(200);

static LOG: OnceLock<Mutex<File>> = OnceLock::new();

pub(crate) fn log(msg: &str) {
    if let Some(mut f) = LOG.get().and_then(|l| l.lock().ok()) {
        let _ = writeln!(f, "{msg}");
    }
}

/// A hooked function's original (its trampoline), typed as `F` (an `unsafe extern "system" fn`).
pub(crate) unsafe fn orig<F: Copy>(trampoline: &AtomicUsize) -> F {
    unsafe { std::mem::transmute_copy(&trampoline.load(Ordering::Relaxed)) }
}

/// A hook: target address, its first bytes (checked before hooking), detour, trampoline slot.
pub(crate) type Hook = (usize, [u8; 6], *const (), &'static AtomicUsize);

fn install() -> Result<(), String> {
    let mut hooks: Vec<Hook> = served_colors::hooks().into();
    hooks.extend(generator_type::hooks());
    hooks.extend(extra_archives::hooks());
    hooks.extend(list::hooks());
    hooks.extend(hud::hooks());
    hooks.extend(panels::hooks());
    hooks.extend(weapons::hooks());
    hooks.extend(hit_effects::hooks());
    for &(addr, bytes, _, _) in &hooks {
        let actual = unsafe { std::slice::from_raw_parts(addr as *const u8, bytes.len()) };
        // A jmp means another DLL hooked it first; the detours chain fine.
        if actual != bytes && actual[0] != 0xe9 {
            return Err(format!("prologue at {addr:#x} doesn't match (not 1.09.1?)"));
        }
    }
    generator_type::check_lookup_calls()?;
    let mut detours = Vec::new();
    for (target, _, detour, trampoline) in hooks {
        let d = unsafe { RawDetour::new(target as *const (), detour) }.map_err(|e| e.to_string())?;
        trampoline.store(d.trampoline() as *const () as usize, Ordering::Relaxed);
        detours.push(d);
    }
    for d in &detours {
        unsafe { d.enable() }.map_err(|e| e.to_string())?;
    }
    // Hooks stay installed for the life of the process.
    std::mem::forget(detours);
    Ok(())
}

/// Applies the settings whenever they change: the rows' values, the weapon colors.
fn update_loop() {
    let mut thrusters = thrusters::Thrusters::new();
    let mut weapons = weapons::Weapons::default();
    loop {
        thrusters.update();
        weapons.update();
        std::thread::sleep(UPDATE_INTERVAL);
    }
}

fn init() {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|p| p.join("debug-logs")))
        .unwrap_or_else(|| "debug-logs".into());
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(f) = File::create(dir.join("customization_plus.log")) {
        let _ = LOG.set(Mutex::new(f));
    }
    // Before the hooks go live: a Paint list built after that has them, and the external values are served.
    thrusters::claim_row();
    hud::claim_row();
    weapons::claim_row();
    served_colors::register(thrusters::ext_blocks().chain(weapons::ext_blocks()).collect());
    match install() {
        Ok(()) => {
            log("hooks installed");
            std::thread::spawn(update_loop);
        }
        Err(e) => log(&format!("not hooked: {e}")),
    }
}

#[unsafe(no_mangle)]
extern "system" fn DllMain(_module: *mut u8, reason: u32, _reserved: *mut u8) -> i32 {
    const DLL_PROCESS_ATTACH: u32 = 1;
    if reason == DLL_PROCESS_ATTACH {
        init();
    }
    1
}
