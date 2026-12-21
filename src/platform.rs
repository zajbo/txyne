//! Windows-specific glue: show/hide window from any thread, grab selected text,
//! toast notifications, kill-on-close job object, single instance.
//! Non-Windows builds get no-op stubs so the UI can be developed/tested anywhere.

use std::sync::atomic::{AtomicIsize, Ordering};

static HWND: AtomicIsize = AtomicIsize::new(0);

pub fn set_hwnd(h: isize) {
    HWND.store(h, Ordering::SeqCst);
}

pub const TOAST_APP_ID: &str = "Txyne.Translator";

#[cfg(windows)]
mod imp {
    use super::*;
    use windows_sys::Win32::Foundation::*;
    use windows_sys::Win32::System::JobObjects::*;
    use windows_sys::Win32::System::Registry::*;
    use windows_sys::Win32::System::Threading::*;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn show_window() {
        let h = HWND.load(Ordering::SeqCst) as windows_sys::Win32::Foundation::HWND;
        if h.is_null() {
            return;
        }
        unsafe {
            ShowWindow(h, SW_SHOW);
            if IsIconic(h) != 0 {
                ShowWindow(h, SW_RESTORE);
            }
            // Alt-tap trick so Windows lets us take foreground.
            let mut inp: [INPUT; 2] = std::mem::zeroed();
            inp[0].r#type = INPUT_KEYBOARD;
            inp[0].Anonymous.ki.wVk = VK_MENU;
            inp[1].r#type = INPUT_KEYBOARD;
            inp[1].Anonymous.ki.wVk = VK_MENU;
            inp[1].Anonymous.ki.dwFlags = KEYEVENTF_KEYUP;
            SendInput(2, inp.as_ptr(), std::mem::size_of::<INPUT>() as i32);
            SetForegroundWindow(h);
        }
    }

    pub fn hide_window() {
        let h = HWND.load(Ordering::SeqCst) as windows_sys::Win32::Foundation::HWND;
        if !h.is_null() {
            unsafe { ShowWindow(h, SW_HIDE) };
        }
    }

    pub fn is_foreground() -> bool {
        let h = HWND.load(Ordering::SeqCst) as windows_sys::Win32::Foundation::HWND;
        unsafe { !h.is_null() && GetForegroundWindow() == h && IsWindowVisible(h) != 0 }
    }

    fn key(vk: u16, up: bool) -> INPUT {
        let mut i: INPUT = unsafe { std::mem::zeroed() };
        i.r#type = INPUT_KEYBOARD;
        i.Anonymous.ki.wVk = vk;
        i.Anonymous.ki.dwFlags = if up { KEYEVENTF_KEYUP } else { 0 };
        i
    }

    /// Copy the current selection of the foreground app via a synthetic Ctrl+C.
    /// Restores the previous clipboard text afterwards.
    pub fn grab_selection() -> Option<String> {
        let mut cb = arboard::Clipboard::new().ok()?;
        let previous = cb.get_text().ok();
        let marker = "\u{2063}txyne\u{2063}";
        let _ = cb.set_text(marker);
        // Wait until the user physically releases the hotkey modifiers (max 600 ms).
        for _ in 0..30 {
            let held = unsafe {
                (GetAsyncKeyState(VK_MENU as i32) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(VK_SHIFT as i32) as u16 & 0x8000) != 0
                    || (GetAsyncKeyState(VK_LWIN as i32) as u16 & 0x8000) != 0
            };
            if !held {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let seq = [
            key(VK_MENU, true),
            key(VK_SHIFT, true),
            key(VK_CONTROL, false),
            key(0x43, false), // C
            key(0x43, true),
            key(VK_CONTROL, true),
        ];
        unsafe {
            SendInput(
                seq.len() as u32,
                seq.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        let mut got = None;
        for _ in 0..15 {
            std::thread::sleep(std::time::Duration::from_millis(30));
            if let Ok(t) = cb.get_text() {
                if t != marker {
                    got = Some(t);
                    break;
                }
            }
        }
        match previous {
            Some(p) => {
                let _ = cb.set_text(p);
            }
            None => {
                let _ = cb.clear();
            }
        }
        got.filter(|t| !t.trim().is_empty())
    }

    /// Register our AppUserModelID under HKCU so toasts show "Txyne" as sender.
    pub fn register_toast_app() {
        let path = wide(&format!(
            "Software\\Classes\\AppUserModelId\\{TOAST_APP_ID}"
        ));
        unsafe {
            let mut hk: HKEY = std::ptr::null_mut();
            if RegCreateKeyExW(
                HKEY_CURRENT_USER,
                path.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_WRITE,
                std::ptr::null(),
                &mut hk,
                std::ptr::null_mut(),
            ) == 0
            {
                let name = wide("DisplayName");
                let val = wide("Txyne");
                RegSetValueExW(
                    hk,
                    name.as_ptr(),
                    0,
                    REG_SZ,
                    val.as_ptr() as *const u8,
                    (val.len() * 2) as u32,
                );
                RegCloseKey(hk);
            }
        }
    }

    pub fn notify(title: &str, body: &str) {
        let title = title.to_string();
        let body = body.to_string();
        std::thread::spawn(move || {
            let _ = tauri_winrt_notification::Toast::new(TOAST_APP_ID)
                .title(&title)
                .text1(&body)
                .duration(tauri_winrt_notification::Duration::Short)
                .show();
        });
    }

    /// Job object that kills every assigned process when Txyne exits (even on crash).
    pub struct KillJob(HANDLE);
    unsafe impl Send for KillJob {}
    unsafe impl Sync for KillJob {}

    impl KillJob {
        pub fn new() -> Option<Self> {
            unsafe {
                let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if job.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                Some(Self(job))
            }
        }
        pub fn assign(&self, child: &std::process::Child) {
            use std::os::windows::io::AsRawHandle;
            unsafe {
                AssignProcessToJobObject(self.0, child.as_raw_handle() as HANDLE);
            }
        }
    }

    /// Returns false if another Txyne instance is already running.
    pub fn single_instance() -> bool {
        let name = wide("Local\\Txyne.SingleInstance");
        unsafe {
            let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            !(h.is_null() || GetLastError() == ERROR_ALREADY_EXISTS)
        }
    }

    /// Ask the already running instance to show itself.
    pub fn activate_other_instance() {
        let title = wide("Txyne");
        unsafe {
            let h = FindWindowW(std::ptr::null(), title.as_ptr());
            if !h.is_null() {
                ShowWindow(h, SW_SHOW);
                SetForegroundWindow(h);
            }
        }
    }

    pub fn no_window_flag(cmd: &mut std::process::Command) {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn show_window() {}
    pub fn hide_window() {}
    pub fn is_foreground() -> bool {
        true
    }
    pub fn grab_selection() -> Option<String> {
        None
    }
    pub fn register_toast_app() {}
    pub fn notify(title: &str, body: &str) {
        log::info!("notify: {title}: {body}");
    }
    pub struct KillJob;
    impl KillJob {
        pub fn new() -> Option<Self> {
            Some(Self)
        }
        pub fn assign(&self, _c: &std::process::Child) {}
    }
    pub fn single_instance() -> bool {
        true
    }
    pub fn activate_other_instance() {}
    pub fn no_window_flag(_cmd: &mut std::process::Command) {}
}

pub use imp::*;
