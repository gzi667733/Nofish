//! Shared components of the native desktop.
pub use crate::desktop::place;
pub use crate::glass::{filter_wallpaper, wallpaper_span};
pub use crate::launcher::rank;
pub use crate::monitor::{Sampler, battery, network};
use crate::shell;
pub use crate::shell::{Rect, tray_host, win_tap};

pub fn notify(owner: isize, icon: isize, message: u32, visible: bool) -> bool {
    shell::notify(owner as _, icon as _, message, visible)
}
