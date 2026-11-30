// SPDX-License-Identifier: GPL-3.0-only

//! Cabin's file explorer: `cabin-files [folder or file…]`.
//!
//! The first one keeps running and draws every window; a later one hands
//! its folders to it (or to the one the session bus starts) and leaves.
//! `--service` is how the bus starts it: no window until asked.

fn main() -> cosmic::iced::Result {
    cabin::hand_over_to_dev();
    cabin::prefer_integrated_gpu();
    cabin::init_logging();
    let mut service = false;
    let mut targets = Vec::new();
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--service" => service = true,
            _ => {
                let path = cabin::files::fs::uri_path(&arg).unwrap_or_else(|| arg.clone().into());
                let path = std::path::absolute(&path).unwrap_or(path);
                targets.push(path.to_string_lossy().into_owned());
            }
        }
    }
    if !service && cabin::files::portal::hand_to_running(&targets, true) {
        return Ok(());
    }
    let open = (!service).then(|| targets.iter().map(std::path::PathBuf::from).collect());
    cabin::files::run(cabin::files::Start { open })
}
