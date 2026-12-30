use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::sleep;
use std::time::Duration;

use windows::Win32::Foundation::{E_OUTOFMEMORY, GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::core::{Error, HSTRING, Result};

const UNICODE_TEXT: u32 = 13;
const SECRET_LIFETIME: Duration = Duration::from_secs(60);
const NOTHING: u32 = 0;
static SECRET: AtomicU32 = AtomicU32::new(NOTHING);
const HIDDEN_FROM: [&str; 3] = [
    "ExcludeClipboardContentFromMonitorProcessing",
    "CanIncludeInClipboardHistory",
    "CanUploadToCloudClipboard",
];

struct Clipboard;

impl Clipboard {
    fn open() -> Result<Self> {
        let mut outcome = Ok(());
        for _ in 0..20 {
            outcome = unsafe { OpenClipboard(None) };
            if outcome.is_ok() {
                return Ok(Self);
            }
            sleep(Duration::from_millis(15));
        }
        outcome.map(|()| Self)
    }

    fn put(&self, format: u32, bytes: &[u8]) -> Result<()> {
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let target = GlobalLock(memory);
            if target.is_null() {
                let _ = GlobalFree(Some(memory));
                return Err(Error::from_hresult(E_OUTOFMEMORY));
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), target.cast(), bytes.len());
            let _ = GlobalUnlock(memory);
            if let Err(error) = SetClipboardData(format, Some(HANDLE(memory.0))) {
                let _ = GlobalFree(Some(memory));
                return Err(error);
            }
        }
        Ok(())
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

pub fn copy(text: &str, secret: bool) -> Result<()> {
    let clipboard = Clipboard::open()?;
    unsafe { EmptyClipboard()? };
    let units: Vec<u8> = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    clipboard.put(UNICODE_TEXT, &units)?;
    if secret {
        for name in HIDDEN_FROM {
            let format = unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) };
            clipboard.put(format, &0u32.to_le_bytes())?;
        }
    }
    drop(clipboard);
    let copied = unsafe { GetClipboardSequenceNumber() };
    SECRET.store(if secret { copied } else { NOTHING }, Ordering::Relaxed);
    if secret {
        std::thread::spawn(move || {
            sleep(SECRET_LIFETIME);
            if SECRET.load(Ordering::Relaxed) == copied {
                clear_secret();
            }
        });
    }
    Ok(())
}

pub fn clear_secret() {
    let secret = SECRET.swap(NOTHING, Ordering::Relaxed);
    if secret != NOTHING
        && unsafe { GetClipboardSequenceNumber() } == secret
        && let Ok(_clipboard) = Clipboard::open()
    {
        let _ = unsafe { EmptyClipboard() };
    }
}
pub fn read() -> Option<String> {
    let _clipboard = Clipboard::open().ok()?;
    unsafe {
        let memory = HGLOBAL(GetClipboardData(UNICODE_TEXT).ok()?.0);
        let source = GlobalLock(memory).cast::<u16>();
        if source.is_null() {
            return None;
        }
        let units = std::slice::from_raw_parts(source, GlobalSize(memory) / 2);
        let end = units.iter().position(|&unit| unit == 0);
        let text = String::from_utf16_lossy(&units[..end.unwrap_or(units.len())]);
        let _ = GlobalUnlock(memory);
        Some(text)
    }
}
