use std::io::Result;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};

pub struct LaunchedProcess {
    pub pid: u32,
    #[allow(dead_code)]
    pub child: Child,
}

pub fn spawn_target_process(
    program: &str,
    args: &[String],
    suppress_output: bool,
) -> Result<LaunchedProcess> {
    let mut cmd = Command::new(program);
    cmd.args(args);

    // In TUI mode, spawn with CREATE_NEW_CONSOLE:
    // 1. Console apps (cmd.exe, powershell) get their own interactive window and don't exit on stdin EOF
    // 2. Child console output goes to its own window and never corrupts Ratatui's alternate screen buffer
    // 3. GUI apps (notepad.exe) ignore this flag and open normally
    if suppress_output {
        #[cfg(windows)]
        cmd.creation_flags(0x00000010); // CREATE_NEW_CONSOLE
    }

    let child = cmd.spawn()?;

    let pid = child.id();
    Ok(LaunchedProcess { pid, child })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_spawn_missing_binary_returns_error() {
        let res = spawn_target_process("nonexistent_wstrace_binary_xyz_999.exe", &[], false);
        assert!(res.is_err());
    }

    #[test]
    fn test_spawn_benign_windows_command_succeeds() {
        let args = vec!["/C".to_string(), "exit".to_string(), "0".to_string()];
        let mut launched =
            spawn_target_process("cmd.exe", &args, false).expect("cmd.exe should spawn");
        assert!(launched.pid > 0);
        let status = launched.child.wait().expect("wait for child");
        assert!(status.success());
    }
}
