use std::collections::HashMap;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GetWindow, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTEXT,
};
use windows::core::{BOOL, HSTRING};

use crate::instance::Client;

const PLAIN: &str = "Roblox";
const LONGEST_WAIT_MS: u32 = 250;

#[derive(Default)]
pub struct Titles(HashMap<u32, String>);

impl Titles {
    pub fn given_to(&self, clients: &[Client]) -> HashMap<u32, String> {
        let open = |process_id: &u32| clients.iter().any(|it| it.process_id == *process_id);
        let given = self.0.iter().filter(|(process_id, _)| open(process_id));
        given.map(|(id, title)| (*id, title.clone())).collect()
    }

    pub fn apply(&mut self, wanted: &HashMap<u32, String>) {
        if wanted.is_empty() && self.0.is_empty() {
            return;
        }
        for (window, process_id) in windows() {
            let given = self.0.get(&process_id);
            let title = title_of(window);
            // a crash or update message of the client keeps its own title
            if title != PLAIN && Some(&title) != given {
                continue;
            }
            match wanted.get(&process_id) {
                Some(name) if *name != title => rename(window, name),
                None if given.is_some() => rename(window, PLAIN),
                _ => {}
            }
        }
        self.0.clone_from(wanted);
    }
}

pub fn windows() -> Vec<(HWND, u32)> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        unsafe {
            let owned = GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.is_invalid());
            if IsWindowVisible(window).as_bool() && !owned {
                let mut process_id = 0;
                GetWindowThreadProcessId(window, Some(&mut process_id));
                (*(list.0 as *mut Vec<(HWND, u32)>)).push((window, process_id));
            }
        }
        true.into()
    }
    let mut found = Vec::new();
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut found as isize)) };
    found
}

fn title_of(window: HWND) -> String {
    let mut text = [0u16; 256];
    let length = unsafe { GetWindowTextW(window, &mut text) };
    String::from_utf16_lossy(&text[..length.max(0) as usize])
}

fn rename(window: HWND, title: &str) {
    let title = HSTRING::from(title);
    unsafe {
        SendMessageTimeoutW(
            window,
            WM_SETTEXT,
            WPARAM(0),
            LPARAM(title.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            LONGEST_WAIT_MS,
            None,
        );
    }
}
