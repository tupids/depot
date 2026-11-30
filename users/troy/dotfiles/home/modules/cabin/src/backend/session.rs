// SPDX-License-Identifier: GPL-3.0-only

//! Locking, logging out, suspending, restarting, shutting down, and
//! COSMIC Settings: all programs on the host.

use super::spawn;

pub fn lock() {
    spawn("loginctl", &["lock-session"], &[]);
}

pub fn log_out() {
    spawn("cosmic-osd", &["log-out"], &[]);
}

pub fn suspend() {
    spawn("systemctl", &["suspend"], &[]);
}

pub fn restart() {
    spawn("cosmic-osd", &["restart"], &[]);
}

/// One of our own programs, next to this one (the wrapper in the Nix build,
/// the binary in the dev loop), with our environment: it's ours, and the dev
/// binary needs our library path, which `spawn` drops.
fn own(name: &str, args: &[&str]) {
    let program = std::env::current_exe().map(|exe| exe.with_file_name(name));
    match program.and_then(|path| std::process::Command::new(path).args(args).spawn()) {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(err) => tracing::error!("cannot run {name}: {err}"),
    }
}

/// Our own capture overlay.
pub fn screenshot() {
    own("cabin-capture", &[]);
}

pub fn power_off() {
    spawn("cosmic-osd", &["shutdown"], &[]);
}

/// The dialog that logs out to switch graphics: its own process beside
/// this binary, since an applet can't map a dialog of its own.
pub fn graphics_logout(mode: u32, name: &str) {
    own("cabin-graphics-logout", &[&mode.to_string(), name]);
}

/// COSMIC Settings on a page, brought to the front with the activation token
/// the compositor gave if it's already open.
pub fn settings(page: Option<&str>, token: Option<&str>) {
    let env: Vec<(&str, &str)> = token
        .map(|t| ("XDG_ACTIVATION_TOKEN", t))
        .into_iter()
        .collect();
    let args: Vec<&str> = page.into_iter().collect();
    spawn("cosmic-settings", &args, &env);
}
