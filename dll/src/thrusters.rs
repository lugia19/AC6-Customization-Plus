//! The THRUSTERS row (paint/rows.rs): the thruster color and the accent color (the ALLMIND type's flames), served to
//! the tinted copies (effects/served_colors.rs: 900001, 900012), and the flame type (effects/generator_type.rs). Until
//! the player picks colors: white flames, ALLMIND's mint accent.

use crate::effects::generator_type;
use crate::effects::served_colors::{self, Block, Channels};
use crate::paint::rows::{self, ROW_THRUSTER};
use crate::log;

// The row's choices: the generator's own type, then the custom types from generator_type::FIRST_CUSTOM_TYPE on.
const FLAME_TYPES: [&str; 5] = ["Generator's own", "Combustion", "Current", "Coral", "ALLMIND"];
const COLORS: usize = 2;
// The first external value of each color: the thruster color, the accent color.
const EXT_FIRST: [i32; COLORS] = [900001, 900012];
const COLOR_NAMES: [&str; COLORS] = ["flames", "accent"];

const DEFAULT_COLOR: u32 = 0xFFFFFF;
// ALLMIND's own mint.
const DEFAULT_ACCENT: u32 = 0x80FFD4;

static CHANNELS: [Channels; COLORS] = [const { served_colors::unset() }; COLORS];

pub(crate) fn claim_row() {
    rows::claim(ROW_THRUSTER, "THRUSTERS", (Some("Thruster color"), DEFAULT_COLOR),
        &[("Accent color (ALLMIND type only)", DEFAULT_ACCENT)], Some(("Flame type", &FLAME_TYPES, 0)));
}

pub(crate) fn ext_blocks() -> impl Iterator<Item = Block> {
    EXT_FIRST.into_iter().zip(&CHANNELS).map(|(first, channels)| Block { first, channels })
}

/// What was last applied, for the update loop (lib.rs).
pub(crate) struct Thrusters {
    colors: [Option<u32>; COLORS],
    flame_type: Option<u32>,
}

impl Thrusters {
    pub(crate) fn new() -> Self {
        for (channels, color) in CHANNELS.iter().zip([DEFAULT_COLOR, DEFAULT_ACCENT]) {
            served_colors::set_channels(channels, color);
        }
        Thrusters { colors: [None; COLORS], flame_type: None }
    }

    /// Applies the row's values when they change (none while the player's data isn't loaded).
    pub(crate) fn update(&mut self) {
        if let Some(choice) = rows::choice(ROW_THRUSTER).filter(|&choice| self.flame_type != Some(choice)) {
            self.flame_type = Some(choice);
            generator_type::set_flame_type(choice);
            log(&format!("thrusters: flame type {}", FLAME_TYPES.get(choice as usize).copied().unwrap_or("?")));
        }
        for (which, last) in self.colors.iter_mut().enumerate() {
            let Some(rgb) = rows::color(ROW_THRUSTER, which).filter(|&rgb| *last != Some(rgb)) else { continue };
            *last = Some(rgb);
            served_colors::set_channels(&CHANNELS[which], rgb);
            log(&format!("thrusters: {} #{rgb:06X}", COLOR_NAMES[which]));
        }
    }
}
