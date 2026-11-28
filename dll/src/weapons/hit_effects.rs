//! The player's melee hits get tinted hit effects (sparks on a target or the ground).
//!
//! A hit's effects come from HitEffectSfxParam, by the attack and the surface. They're shared by every weapon of the
//! same kind, enemies' included, so they can't be swapped by ID alone: it takes knowing whose hit it is.
//!
//! 1. The game dispatches a hit's effects (on the damage manager's thread or its job workers). The hooks note the
//!    weapon behind the hit, if the player made it, for as long as the dispatch runs.
//! 2. Inside, the game builds the list of effects to play. That function isn't given the hit, hence the note: with
//!    one, each effect that weapon has a copy of is swapped for the copy.
//!
//! Details: docs/generator-types.md, "Melee hit effects".

use std::cell::Cell;
use std::sync::atomic::AtomicUsize;

use super::hit_copy;
use crate::game;
use crate::{Hook, orig};

pub(crate) fn hooks() -> [Hook; 3] {
    [
        // 0x140995870: a hit's effect dispatcher, `dispatch(dmg)`.
        // mov [rsp+8],rbx / mov [rsp+10],rsi
        (0x140995870, [0x48, 0x89, 0x5c, 0x24, 0x08, 0x48], dispatch_impl as *const (), &ORIG_DISPATCH),
        // 0x140995780: a hit's follow-up effect dispatcher, `dispatch_follow(list, dmg)`; same prologue.
        (0x140995780, [0x48, 0x89, 0x5c, 0x24, 0x08, 0x48], dispatch_follow_impl as *const (), &ORIG_DISPATCH_FOLLOW),
        // 0x140b9f390: the hit effect list builder, `list* build(out, material, type, size, ...)`.
        // mov [rsp+20],r9b / mov [rsp+18],r8b
        (0x140b9f390, [0x44, 0x88, 0x4c, 0x24, 0x20, 0x44], build_impl as *const (), &ORIG_BUILD),
    ]
}

// ---- 1. the dispatch: note the weapon -------------------------------------------------------------------------------

thread_local! {
    // The weapon (its BehaviorParam variation) behind the hit being dispatched on this thread, if the player made it.
    static HITTING: Cell<Option<i32>> = const { Cell::new(None) };
}

static ORIG_DISPATCH: AtomicUsize = AtomicUsize::new(0);
static ORIG_DISPATCH_FOLLOW: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn dispatch_impl(dmg: usize) -> usize {
    type DispatchFn = unsafe extern "system" fn(usize) -> usize;
    with_hit_noted(dmg, || unsafe { orig::<DispatchFn>(&ORIG_DISPATCH)(dmg) })
}

unsafe extern "system" fn dispatch_follow_impl(list: usize, dmg: usize) -> usize {
    type DispatchFollowFn = unsafe extern "system" fn(usize, usize) -> usize;
    with_hit_noted(dmg, || unsafe { orig::<DispatchFollowFn>(&ORIG_DISPATCH_FOLLOW)(list, dmg) })
}

/// Runs a dispatch with the hit's weapon noted, then puts back what was noted before (dispatches can nest).
fn with_hit_noted(dmg: usize, dispatch: impl FnOnce() -> usize) -> usize {
    let outer = HITTING.replace(players_weapon(dmg));
    let result = dispatch();
    HITTING.set(outer);
    result
}

// A hit (the damage object): its attacker, a character or a bullet; the BehaviorParam ID that launched it; its
// bullet's ID.
const DMG_ATTACKER_OFFSET: usize = 0x1e8;
const DMG_BEHAVIOR_OFFSET: usize = 0x64;
const DMG_BULLET_OFFSET: usize = 0x150;
// The player's behaviors are 100,000,000 + variation * 1000 + n; a bullet is variation * 1000 + n.
const PLAYER_BEHAVIORS: i32 = 100_000_000;
const IDS_PER_VARIATION: i32 = 1000;

/// The weapon (its variation) behind a hit, if the player made it.
fn players_weapon(dmg: usize) -> Option<i32> {
    let attacker = game::read::<usize>(dmg + DMG_ATTACKER_OFFSET)?;
    if !game::is_players(attacker) {
        return None;
    }
    let behavior = game::read::<i32>(dmg + DMG_BEHAVIOR_OFFSET)?;
    let bullet = game::read::<i32>(dmg + DMG_BULLET_OFFSET)?;
    if behavior >= PLAYER_BEHAVIORS {
        return Some((behavior - PLAYER_BEHAVIORS) / IDS_PER_VARIATION);
    }
    // No behavior (the stun baton's bullets): by the bullet.
    (bullet >= 0).then_some(bullet / IDS_PER_VARIATION)
}

// ---- 2. the effect list: swap in the copies -------------------------------------------------------------------------

static ORIG_BUILD: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn build_impl(out: usize, material: u8, kind: u8, size: u8, offset: i8, concept1: i32,
                                     concept2: i32, mod100: u8) -> usize {
    type BuildFn = unsafe extern "system" fn(usize, u8, u8, u8, i8, i32, i32, u8) -> usize;
    let build = unsafe { orig::<BuildFn>(&ORIG_BUILD) };
    let result = unsafe { build(out, material, kind, size, offset, concept1, concept2, mod100) };
    if let Some(weapon) = HITTING.get() {
        swap_in_copies(out, weapon);
    }
    result
}

// The built list: an FD4 vector (begin + 8, end + 0x10) of {i32 effect id; u8 follow}, 8 bytes each.
const LIST_BEGIN_OFFSET: usize = 8;
const LIST_END_OFFSET: usize = 0x10;
const ENTRY_SIZE: usize = 8;

/// Replaces each effect the weapon has a copy of with the copy. Stops at the first entry it can't read.
fn swap_in_copies(list: usize, weapon: i32) -> Option<()> {
    let begin = game::read::<usize>(list + LIST_BEGIN_OFFSET)?;
    let end = game::read::<usize>(list + LIST_END_OFFSET)?;
    for entry in (begin..end).step_by(ENTRY_SIZE) {
        let sfx = game::read::<i32>(entry)?;
        if let Some(copy) = hit_copy(weapon, sfx) {
            unsafe { *(entry as *mut i32) = copy };
        }
    }
    Some(())
}
