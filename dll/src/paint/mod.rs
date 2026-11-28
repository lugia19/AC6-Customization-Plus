//! The Paint screen's extra rows.
//! - rows.rs: what the rows are, and their values.
//! - storage.rs: where the values live in the AC's paint data.
//! - list.rs: the rows in the Paint list.
//! - panels.rs: the rows' panels; device.rs: DEVICE's panel, with its brightness.
//! - game_menu.rs: the game's menu plumbing they all use.

pub(crate) mod device;
pub(crate) mod game_menu;
pub(crate) mod list;
pub(crate) mod panels;
pub(crate) mod rows;
pub(crate) mod storage;
