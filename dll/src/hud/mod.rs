//! The HUD row: the in-mission HUD's color, warning color and opacity. Stock is #DFFCFF, red, fully opaque.
//!
//! The package has a prepared copy of the HUD movie (menu/01_000_fe.gfx, tools/prepare_hud.py), which hud/movie.rs
//! can rewrite for a look. The game loads the movie once, keeps it for the session, and creates the mission HUD from
//! it at every sortie. So:
//!
//! 1. At boot, the game looks the movie up for the first time and opens its file. We keep that file as the base.
//! 2. At every sortie, the game looks the movie up again. We read the row, rewrite the base's bytes for it, and drop
//!    the loaded movie, so the game loads it again.
//! 3. That load opens the movie's file: we hand it the rewritten bytes instead, as one of the game's memory files.
//!
//! Nothing is written to disk. If the file kept at boot isn't the prepared movie (another mod's HUD movie won over
//! ours), the row does nothing. Details: docs/hud.md.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::ThreadId;

mod movie;

use crate::paint::rows::{self, ROW_HUD};
use crate::{Hook, log, orig};
use movie::Look;

pub(crate) fn hooks() -> [Hook; 2] {
    [
        // 0x141609040: the menu movie lookup, `lookup(scaleform system, out, menu table entry)`.
        // push rbp / push rsi / push rdi / push r12
        (0x141609040, [0x40, 0x55, 0x56, 0x57, 0x41, 0x54], lookup_impl as *const (), &ORIG_LOOKUP),
        // 0x1415f40b0: the game's Scaleform file opener, `file open(this, UTF-8 path, flags, mode)`.
        // push rbp / push rsi / push rdi / push r14
        (0x1415f40b0, [0x40, 0x55, 0x56, 0x57, 0x41, 0x56], open_file_impl as *const (), &ORIG_OPEN_FILE),
    ]
}

// ---- the row --------------------------------------------------------------------------------------------------------

// The row's choice: the opacity, in percent.
const OPACITIES: [u32; 11] = [0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100];

pub(crate) fn claim_row() {
    let labels = OPACITIES.map(|percent| format!("Opacity {percent}%"));
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let fully_opaque = OPACITIES.len() as u32 - 1;
    rows::claim(
        ROW_HUD,
        "HUD",
        (None, Look::STOCK.hud),
        &[("Warning color", Look::STOCK.warning)],
        Some(("Opacity", labels.as_slice(), fully_opaque)),
    );
}

/// The look the row asks for right now. None while the player's data isn't loaded.
fn rows_look() -> Option<Look> {
    let hud = rows::color(ROW_HUD, 0)?;
    let warning = rows::color(ROW_HUD, 1)?;
    let opacity = *OPACITIES.get(rows::choice(ROW_HUD)? as usize)?;
    Some(Look { hud, warning, opacity })
}

// ---- 1 and 2. the movie lookup --------------------------------------------------------------------------------------

const HUD_MOVIE: &str = "01_000_FE";
// A menu table entry: its movie's name (wide).
const ENTRY_NAME_OFFSET: usize = 8;
const NAME_MAX_LENGTH: usize = 64;

static ORIG_LOOKUP: AtomicUsize = AtomicUsize::new(0);
// The file the game opened for the HUD movie at boot, kept alive: what every later look is made from.
static BASE_FILE: AtomicUsize = AtomicUsize::new(0);

/// The game's lookup: the movie from its cache, loaded first (which opens its file) if it isn't there.
fn game_lookup(system: usize, out: usize, entry: usize) -> usize {
    type LookupFn = unsafe extern "system" fn(usize, usize, usize) -> usize;
    unsafe { orig::<LookupFn>(&ORIG_LOOKUP)(system, out, entry) }
}

unsafe extern "system" fn lookup_impl(system: usize, out: usize, entry: usize) -> usize {
    let name = unsafe { wide_text(read_unchecked(entry + ENTRY_NAME_OFFSET), NAME_MAX_LENGTH) };
    if !name.eq_ignore_ascii_case(HUD_MOVIE) {
        return game_lookup(system, out, entry);
    }
    // The file opener hook can't tell the movie's file by its path (mod loaders rename overridden files): it's told
    // that the next file opened on this thread, inside this lookup, is the one.
    set_next_open(unsafe { plan_open(system) });
    let result = game_lookup(system, out, entry);
    set_next_open(NextOpen::Nothing);
    result
}

/// What to do with the file this lookup opens.
unsafe fn plan_open(system: usize) -> NextOpen {
    let base = BASE_FILE.load(Ordering::Relaxed);
    if base == 0 {
        // Boot: the movie isn't loaded yet.
        return NextOpen::KeepAsBase;
    }
    // A sortie: the movie is cached, so nothing is opened unless we drop it.
    let Some(look) = rows_look() else { return NextOpen::Nothing };
    let Some((movie, colors)) = movie::with_look(unsafe { file_bytes(base) }, look) else { return NextOpen::Nothing };
    let Look { hud, warning, opacity } = look;
    log(&format!("hud: #{hud:06X}, warning #{warning:06X}, opacity {opacity}% ({colors} colors rewritten)"));
    // Dropped only now that there's a movie to serve in its place: the game can't open the file again by itself.
    unsafe { release_cached_movie(system) };
    NextOpen::Serve(movie)
}

// ---- the hand-off from the lookup to the file opener ----------------------------------------------------------------

enum NextOpen {
    Nothing,
    KeepAsBase,
    Serve(Vec<u8>),
}
// What the lookup wants, and the thread it runs on.
static NEXT_OPEN: Mutex<(Option<ThreadId>, NextOpen)> = Mutex::new((None, NextOpen::Nothing));

fn set_next_open(next_open: NextOpen) {
    let thread = match next_open {
        NextOpen::Nothing => None,
        _ => Some(std::thread::current().id()),
    };
    *NEXT_OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = (thread, next_open);
}

/// Takes what the lookup wants for the file being opened, if this is the lookup's thread. Taken, so only the first
/// file opened inside the lookup counts: the movie itself, not what it imports.
fn take_next_open() -> NextOpen {
    let mut slot = NEXT_OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if slot.0 != Some(std::thread::current().id()) {
        return NextOpen::Nothing;
    }
    std::mem::replace(&mut *slot, (None, NextOpen::Nothing)).1
}

// ---- 1 and 3. the file open -----------------------------------------------------------------------------------------

static ORIG_OPEN_FILE: AtomicUsize = AtomicUsize::new(0);

fn game_open_file(this: usize, path: *const u8, flags: usize, mode: usize) -> usize {
    type OpenFileFn = unsafe extern "system" fn(usize, *const u8, usize, usize) -> usize;
    unsafe { orig::<OpenFileFn>(&ORIG_OPEN_FILE)(this, path, flags, mode) }
}

unsafe extern "system" fn open_file_impl(this: usize, path: *const u8, flags: usize, mode: usize) -> usize {
    match take_next_open() {
        NextOpen::Nothing => game_open_file(this, path, flags, mode),
        NextOpen::KeepAsBase => {
            let file = game_open_file(this, path, flags, mode);
            unsafe { keep_as_base(file) };
            file
        }
        NextOpen::Serve(movie) => unsafe { memory_file(&movie) },
    }
}

// A memory file (GfxMemoryFile): its vtable, its name (a Scaleform string), its bytes and their size.
const MEMORY_FILE_VTABLE: usize = 0x143ae83b8;
const FILE_NAME_OFFSET: usize = 0x10;
const FILE_DATA_OFFSET: usize = 0x18;
const FILE_SIZE_OFFSET: usize = 0x20;

/// Keeps the file the game opened at boot as the base, if it's the prepared movie.
unsafe fn keep_as_base(file: usize) {
    let is_prepared = file != 0
        && unsafe { read_unchecked::<usize>(file) } == MEMORY_FILE_VTABLE
        && movie::is_prepared(unsafe { file_bytes(file) });
    if !is_prepared {
        log("hud: the game didn't open the prepared HUD movie; the HUD rows won't apply");
        return;
    }
    // Our own reference, so the game releasing the file doesn't free it.
    let add_ref: unsafe extern "system" fn(usize) = unsafe { std::mem::transmute(0x141a58290usize) };
    unsafe { add_ref(file) };
    BASE_FILE.store(file, Ordering::Relaxed);
    log("hud: kept the prepared HUD movie's file");
}

/// A new memory file with these bytes (the game's own function, 0x14153cbc0(name, bytes, size): it copies them),
/// under the base file's name.
unsafe fn memory_file(bytes: &[u8]) -> usize {
    type MemoryFileFn = unsafe extern "system" fn(usize, *const u8, usize) -> usize;
    let make: MemoryFileFn = unsafe { std::mem::transmute(0x14153cbc0usize) };
    let name = BASE_FILE.load(Ordering::Relaxed) + FILE_NAME_OFFSET;
    unsafe { make(name, bytes.as_ptr(), bytes.len()) }
}

/// A memory file's bytes.
unsafe fn file_bytes(file: usize) -> &'static [u8] {
    unsafe {
        let data: usize = read_unchecked(file + FILE_DATA_OFFSET);
        let size: u32 = read_unchecked(file + FILE_SIZE_OFFSET);
        std::slice::from_raw_parts(data as *const u8, size as usize)
    }
}

// ---- 2. dropping the loaded movie -----------------------------------------------------------------------------------

// The scaleform system's movie cache: an MSVC std::map (its head pointer here) from a movie's name to its wrapper.
const CACHE_MAP_HEAD_OFFSET: usize = 0x9c0;
// A map node: left, parent, right, is-nil, then the key (its text and length) and the value.
const NODE_LEFT_OFFSET: usize = 0;
const NODE_PARENT_OFFSET: usize = 8;
const NODE_RIGHT_OFFSET: usize = 0x10;
const NODE_IS_NIL_OFFSET: usize = 0x19;
const NODE_KEY_OFFSET: usize = 0x28;
const NODE_KEY_LENGTH_OFFSET: usize = 0x30;
const NODE_VALUE_OFFSET: usize = 0x248;
const WRAPPER_REFCOUNT_OFFSET: usize = 8;
// A guard against a damaged map.
const MAX_NODES: usize = 1000;

/// Drops the cache's reference to the loaded HUD movie, so the next lookup loads it again. Between missions nothing
/// else holds it (the mission HUD is gone), so it's freed; Scaleform would otherwise hand the same movie back.
unsafe fn release_cached_movie(system: usize) {
    let Some(node) = (unsafe { cached_movie_node(system) }) else { return };
    let value = node + NODE_VALUE_OFFSET;
    let wrapper: usize = unsafe { read_unchecked(value) };
    if wrapper == 0 {
        return;
    }
    unsafe { std::ptr::write_unaligned(value as *mut usize, 0) };
    let refcount = unsafe { &*((wrapper + WRAPPER_REFCOUNT_OFFSET) as *const std::sync::atomic::AtomicI32) };
    let was_last = refcount.fetch_sub(1, Ordering::SeqCst) == 1;
    if !was_last {
        log("hud: the old HUD movie is still in use; the new look may not show");
        return;
    }
    // Its vtable's first function destroys it.
    let destroy: unsafe extern "system" fn(usize) =
        unsafe { std::mem::transmute(read_unchecked::<usize>(read_unchecked::<usize>(wrapper))) };
    unsafe { destroy(wrapper) };
}

/// The cache's node for the HUD movie: a walk over the whole map (the head's parent is its root).
unsafe fn cached_movie_node(system: usize) -> Option<usize> {
    let head: usize = unsafe { read_unchecked(system + CACHE_MAP_HEAD_OFFSET) };
    if head == 0 {
        return None;
    }
    let mut pending = vec![unsafe { read_unchecked::<usize>(head + NODE_PARENT_OFFSET) }];
    let mut visited = 0;
    while let Some(node) = pending.pop() {
        let is_node = node != 0 && node != head && unsafe { read_unchecked::<u8>(node + NODE_IS_NIL_OFFSET) } == 0;
        if !is_node || visited > MAX_NODES {
            continue;
        }
        visited += 1;
        let key_length: usize = unsafe { read_unchecked(node + NODE_KEY_LENGTH_OFFSET) };
        let key = unsafe { wide_text(read_unchecked(node + NODE_KEY_OFFSET), key_length.min(NAME_MAX_LENGTH)) };
        if key.eq_ignore_ascii_case(HUD_MOVIE) {
            return Some(node);
        }
        pending.push(unsafe { read_unchecked(node + NODE_LEFT_OFFSET) });
        pending.push(unsafe { read_unchecked(node + NODE_RIGHT_OFFSET) });
    }
    None
}

// ---- reading the game's structures ----------------------------------------------------------------------------------

/// A plain read. These are the game's own structures, read on its thread while it uses them: no need for the checked
/// game::read.
unsafe fn read_unchecked<T: Copy>(addr: usize) -> T {
    unsafe { std::ptr::read_unaligned(addr as *const T) }
}

/// A wide string at `chars`, up to its terminator or `max` characters.
unsafe fn wide_text(chars: usize, max: usize) -> String {
    let mut length = 0;
    while length < max && unsafe { read_unchecked::<u16>(chars + length * 2) } != 0 {
        length += 1;
    }
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(chars as *const u16, length) })
}
