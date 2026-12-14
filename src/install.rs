//! Upgrade in place. Running a new tinybat.exe from anywhere (Downloads, Desktop) installs
//! it to `%LOCALAPPDATA%\tinybat\tinybat.exe`, closes the old copy that is running, points
//! "Start with Windows" at the new copy, deletes the old exe and starts the installed one.
//!
//! Pure helpers are tested everywhere; the process handling is Windows-only.

use std::path::{Path, PathBuf};

/// Pull the exe path out of a Run-key command such as `"C:\x\tinybat.exe" --tray`.
pub fn exe_from_command(cmd: &str) -> Option<PathBuf> {
    let cmd = cmd.trim();
    let path = if let Some(rest) = cmd.strip_prefix('"') {
        rest.split('"').next()?
    } else {
        cmd.split(" --").next()?.trim()
    };
    (!path.is_empty()).then(|| PathBuf::from(path))
}

fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// Only ever delete something that is plainly an old tinybat exe, and never the new one.
pub fn safe_to_delete(old: &Path, current: &Path, installed: &Path) -> bool {
    let full = old.to_string_lossy().to_lowercase();
    let name = full.rsplit(['\\', '/']).next().unwrap_or("");
    name.starts_with("tinybat") && name.ends_with(".exe") && !same(old, current) && !same(old, installed)
}

#[cfg(windows)]
pub use win::upgrade_if_needed;

#[cfg(windows)]
mod win {
    use super::*;
    use std::mem::{size_of, zeroed};
    use std::ptr::null_mut;
    use std::time::Duration;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::System::Threading::*;
    use windows_sys::Win32::UI::Shell::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    pub fn install_path() -> Option<PathBuf> {
        Some(
            PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
                .join("tinybat")
                .join("tinybat.exe"),
        )
    }

    /// Returns true when an installed copy was started and this process should exit.
    pub fn upgrade_if_needed() -> bool {
        if std::env::args().any(|a| a == "--portable") {
            return false;
        }
        let (Ok(current), Some(installed)) = (std::env::current_exe(), install_path()) else {
            return false;
        };
        if same(&current, &installed) {
            return false;
        }

        let mut old_exes: Vec<PathBuf> = Vec::new();
        unsafe {
            let hwnd = FindWindowW(wide("TinyBatTray").as_ptr(), null_mut() as *const u16);
            if !hwnd.is_null() {
                if let Some(p) = stop_instance(hwnd) {
                    old_exes.push(p);
                }
            }
        }
        if let Some(p) = crate::ui::autostart_command().and_then(|c| exe_from_command(&c)) {
            old_exes.push(p);
        }

        if let Some(dir) = installed.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut copied = false;
        for _ in 0..15 {
            if std::fs::copy(&current, &installed).is_ok() {
                copied = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        if !copied {
            return false; // run from here instead; nothing was deleted
        }

        // keep the user's renames
        let ini = "tinybat.ini";
        let mut sources: Vec<PathBuf> = old_exes.iter().filter_map(|p| p.parent().map(|d| d.join(ini))).collect();
        if let Some(d) = current.parent() {
            sources.push(d.join(ini));
        }
        if let Some(dest) = installed.parent().map(|d| d.join(ini)) {
            if !dest.exists() {
                if let Some(src) = sources.iter().find(|s| s.exists()) {
                    let _ = std::fs::copy(src, dest);
                }
            }
        }

        if crate::ui::autostart_enabled() {
            crate::ui::set_autostart_path(true, Some(&installed));
        }

        old_exes.sort();
        old_exes.dedup();
        for old in &old_exes {
            if safe_to_delete(old, &current, &installed) && old.exists() {
                for _ in 0..10 {
                    if std::fs::remove_file(old).is_ok() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
            }
        }

        std::process::Command::new(&installed).spawn().is_ok()
    }

    /// Ask a running tinybat to quit, force it after 5 s. Returns its exe path.
    unsafe fn stop_instance(hwnd: HWND) -> Option<PathBuf> {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 || pid == GetCurrentProcessId() {
            return None;
        }
        let proc = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if proc.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let path = (QueryFullProcessImageNameW(proc, 0, buf.as_mut_ptr(), &mut len) != 0)
            .then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])));

        // remove its tray icon first: an old version would leave a ghost until hovered
        let mut n: NOTIFYICONDATAW = zeroed();
        n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = hwnd;
        n.uID = 1;
        Shell_NotifyIconW(NIM_DELETE, &n);

        PostMessageW(hwnd, WM_CLOSE, 0, 0);
        if WaitForSingleObject(proc, 5000) != WAIT_OBJECT_0 {
            TerminateProcess(proc, 0);
            WaitForSingleObject(proc, 2000);
        }
        CloseHandle(proc);
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_key_command() {
        assert_eq!(
            exe_from_command("\"C:\\Users\\a b\\Downloads\\tinybat.exe\" --tray"),
            Some(PathBuf::from("C:\\Users\\a b\\Downloads\\tinybat.exe"))
        );
        assert_eq!(exe_from_command("C:\\x\\tinybat.exe"), Some(PathBuf::from("C:\\x\\tinybat.exe")));
        assert_eq!(exe_from_command("  "), None);
    }

    #[test]
    fn only_old_tinybat_exes_are_deleted() {
        let cur = Path::new("C:\\New\\tinybat.exe");
        let inst = Path::new("C:\\Users\\a\\AppData\\Local\\tinybat\\tinybat.exe");
        assert!(safe_to_delete(Path::new("C:\\Old\\tinybat-0.2.0.exe"), cur, inst));
        assert!(!safe_to_delete(cur, cur, inst));
        assert!(!safe_to_delete(Path::new("c:\\users\\a\\appdata\\local\\TINYBAT\\tinybat.exe"), cur, inst));
        assert!(!safe_to_delete(Path::new("C:\\Windows\\notepad.exe"), cur, inst));
        assert!(!safe_to_delete(Path::new("C:\\Old\\tinybat.txt"), cur, inst));
    }
}
