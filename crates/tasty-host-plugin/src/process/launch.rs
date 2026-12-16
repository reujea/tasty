//! Resolve the installation root before changing the child's working directory.
use std::{io, process::Command};

use tasty_plugin_manifest::PluginPackage;

pub(super) fn command(package: &PluginPackage) -> io::Result<Command> {
    // Match the parent-home boundary: lexical absolute paths, without requiring
    // existing files or resolving symlinks. Entry syntax and PATH fallback remain
    // owned by PluginPackage; only its directory gains a stable launch directory.
    let mut installed = package.clone();
    installed.dir =
        tasty_utils::path_resolve::resolve_native_path(&package.dir).map_err(io::Error::other)?;
    let mut cmd = Command::new(installed.entry_command_path());
    cmd.current_dir(&installed.dir)
        .env("TASTY_PLUGIN_DIR", &installed.dir);
    use tasty_utils::path_resolve::{LAUNCH_DIR_ENV, LaunchDir, launch_dir};
    match launch_dir() {
        LaunchDir::Known(dir) => cmd.env(LAUNCH_DIR_ENV, dir),
        LaunchDir::Unavailable(_) => cmd.env_remove(LAUNCH_DIR_ENV),
    };
    Ok(cmd)
}

#[cfg(test)]
mod tests;
