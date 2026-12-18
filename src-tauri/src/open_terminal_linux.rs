//! Explicit desktop terminal handoff. No command is constructed from a path.
use crate::editor_save_as::{open_beneath, open_home};
use std::{ffi::OsString, os::fd::AsRawFd, os::unix::process::CommandExt, path::{Component, Path}, process::{Command, Stdio}};

const TERMINALS: &[(&str, &str)] = &[
    ("/usr/bin/xdg-terminal-exec", "--dir="),
    ("/usr/bin/x-terminal-emulator", ""),
    ("/usr/bin/gnome-terminal", "--working-directory="),
    ("/usr/bin/konsole", "--workdir"),
    ("/usr/bin/xfce4-terminal", "--working-directory="),
    ("/usr/bin/kitty", "--directory"),
    ("/usr/bin/alacritty", "--working-directory"),
    ("/usr/bin/foot", "--working-directory="),
    ("/usr/bin/xterm", ""),
];

fn launcher() -> Option<(&'static str, &'static str)> {
    TERMINALS.iter().copied().find(|(bin, _)| Path::new(bin).is_file())
}

pub(crate) fn available() -> bool { launcher().is_some() }

pub(crate) fn open(home: &Path, folder: &Path) -> Result<(), String> {
    let (bin, option) = launcher().ok_or("No supported desktop terminal is installed")?;
    let relative = folder.strip_prefix(home).map_err(|_| "Choose a folder inside Home")?;
    if relative.components().any(|part| !matches!(part, Component::Normal(_))) {
        return Err("Invalid terminal folder".into());
    }
    let root = open_home(home)?;
    let directory = if relative.as_os_str().is_empty() { root } else {
        open_beneath(&root, relative, libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW, 0)?
    };
    let mut command = Command::new(bin);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if option.ends_with('=') {
        let mut arg = OsString::from(option);
        arg.push(folder.as_os_str());
        command.arg(arg);
    } else if !option.is_empty() {
        command.arg(option).arg(folder);
    }
    // Hold the checked directory through launch, even for terminals that use
    // the inherited current directory rather than an explicit option.
    unsafe {
        command.pre_exec(move || {
            if libc::fchdir(directory.as_raw_fd()) != 0 { return Err(std::io::Error::last_os_error()); }
            Ok(())
        });
    }
    let mut child = command.spawn().map_err(|_| "Could not launch the desktop terminal")?;
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}
