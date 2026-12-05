//! Ctrl-C, `kill` and a closed terminal.

use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Result;
use signal_hook::consts::{SIGHUP, SIGINT, SIGTERM};

/// True once the commands that this program starts have to survive a cancel as well.
static SHIELDED: AtomicBool = AtomicBool::new(false);

/// From here on a cancel sets the returned flag and this program goes on. The git commands
/// that run at that moment still stop, so the step they belong to fails.
pub fn catch() -> Result<Arc<AtomicBool>> {
    let cancelled = Arc::new(AtomicBool::new(false));

    for signal in [SIGINT, SIGTERM, SIGHUP] {
        signal_hook::flag::register(signal, cancelled.clone())?;
    }

    Ok(cancelled)
}

/// From here on a cancel does nothing, also to the commands started after this. It is for
/// steps that are short and would leave the clone half changed.
pub fn ignore() -> Result<()> {
    catch()?;
    SHIELDED.store(true, Ordering::Relaxed);

    Ok(())
}

/// Keeps `command` out of a cancel after `ignore`. Ctrl-C and a closed terminal go to every
/// program in the process group of this one, so the command gets a group of its own.
pub fn shield(command: &mut Command) {
    if SHIELDED.load(Ordering::Relaxed) {
        command.process_group(0);
    }
}
