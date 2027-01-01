//! Windows itself: the shortcut keys (`hotkeys`, `shortcut`), typing into the app in front
//! (`input`), the words on the screen (`screen`), the recording indicator (`overlay`) and
//! the start at sign-in (`autostart`). A port to another system replaces this folder.

pub(crate) mod autostart;
pub(crate) mod field;
pub mod hotkeys;
pub(crate) mod input;
pub(crate) mod overlay;
pub(crate) mod reading;
pub(crate) mod screen;
pub mod shortcut;
