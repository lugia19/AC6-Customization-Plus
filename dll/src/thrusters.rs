//! The THRUSTERS row: the thruster color, the accent color (the ALLMIND type's flames) and the flame type.
//!
//! 1. At load, the row is claimed (paint/rows.rs shows it and keeps its values in the AC's paint data) and its two
//!    colors are registered as served colors (effects/served_colors.rs).
//! 2. The update loop (lib.rs) reads the row's values and, when one changed, applies it: a color to its served block,
//!    the flame type to effects/generator_type.rs.

use crate::effects::generator_type;
use crate::effects::served_colors::{self, Block, Channels};
use crate::log;
use crate::paint::rows::{self, ROW_THRUSTER};

// The row's choices: the generator's own type, then generator_type.rs's custom types in order.
const FLAME_TYPES: [&str; 5] = ["Generator's own", "Combustion", "Current", "Coral", "ALLMIND"];

// The row's colors: the thruster color, then the accent color.
const COLORS: usize = 2;
const COLOR_NAMES: [&str; COLORS] = ["flames", "accent"];
// Until the player picks: white flames, ALLMIND's own mint accent.
const DEFAULT_COLORS: [u32; COLORS] = [0xFFFFFF, 0x80FFD4];
// The first external value of each color's block.
const EXT_FIRST: [i32; COLORS] = [900001, 900012];
static CHANNELS: [Channels; COLORS] = [const { served_colors::unset() }; COLORS];

// ---- 1. at load -----------------------------------------------------------------------------------------------------

pub(crate) fn claim_row() {
    rows::claim(
        ROW_THRUSTER,
        "THRUSTERS",
        (Some("Thruster color"), DEFAULT_COLORS[0]),
        &[("Accent color (ALLMIND type only)", DEFAULT_COLORS[1])],
        Some(("Flame type", &FLAME_TYPES, 0)),
    );
}

pub(crate) fn ext_blocks() -> impl Iterator<Item = Block> {
    EXT_FIRST.into_iter().zip(&CHANNELS).map(|(first, channels)| Block { first, channels })
}

// ---- 2. the update --------------------------------------------------------------------------------------------------

/// What was last applied.
pub(crate) struct Thrusters {
    colors: [Option<u32>; COLORS],
    flame_type: Option<u32>,
}

impl Thrusters {
    /// Serves the default colors until the player's data is loaded.
    pub(crate) fn new() -> Self {
        for (channels, color) in CHANNELS.iter().zip(DEFAULT_COLORS) {
            served_colors::set_channels(channels, color);
        }
        Thrusters { colors: [None; COLORS], flame_type: None }
    }

    /// Applies the row's values that changed. While the player's data isn't loaded there are none to read.
    pub(crate) fn update(&mut self) {
        if let Some(choice) = rows::choice(ROW_THRUSTER)
            && self.flame_type != Some(choice)
        {
            self.flame_type = Some(choice);
            generator_type::set_flame_type(choice);
            let name = FLAME_TYPES.get(choice as usize).copied().unwrap_or("?");
            log(&format!("thrusters: flame type {name}"));
        }
        for which in 0..COLORS {
            let Some(rgb) = rows::color(ROW_THRUSTER, which) else { continue };
            if self.colors[which] == Some(rgb) {
                continue;
            }
            self.colors[which] = Some(rgb);
            served_colors::set_channels(&CHANNELS[which], rgb);
            log(&format!("thrusters: {} #{rgb:06X}", COLOR_NAMES[which]));
        }
    }
}
