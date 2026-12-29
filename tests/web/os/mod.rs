//! The web app's tests of behavior that differs by OS: `laura --web` end to end, the user's browser
//! and Laura's folders, the shell's PTY, sockets, the file route and the temp folder. A pull request
//! runs them on macOS and Windows too, beside the binaries outside `OS_NEUTRAL` in
//! `.github/workflows/test.yml` (#397).

use super::*;

mod file_panes;
mod glance;
mod layout;
mod modes;
mod pages;
mod shell;
mod start;
mod views;
