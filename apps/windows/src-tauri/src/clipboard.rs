use argo_core::{ArgoEngine, MAX_CLIPBOARD_BYTES};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
pub struct SystemClipboard {
    last_written_text: Arc<Mutex<Option<String>>>,
}

impl SystemClipboard {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            last_written_text: Arc::new(Mutex::new(None)),
        })
    }

    pub fn read_text(&self, skip_sensitive: bool) -> Result<Option<String>, String> {
        read_os_clipboard_text(skip_sensitive)
    }

    pub fn write_text(&self, text: &str) -> Result<(), String> {
        {
            *self.last_written_text.lock().unwrap() = Some(text.to_string());
        }
        write_os_clipboard_text(text)
    }

    pub fn spawn_watcher(self: Arc<Self>, engine: Arc<ArgoEngine>) {
        #[cfg(windows)]
        {
            tauri::async_runtime::spawn(async move {
                let mut last_seq = clipboard_sequence_number();
                let mut ticker = tokio::time::interval(Duration::from_millis(350));
                loop {
                    ticker.tick().await;
                    let seq = clipboard_sequence_number();
                    if seq == last_seq {
                        continue;
                    }
                    last_seq = seq;

                    let self_c = self.clone();
                    let read_res =
                        tauri::async_runtime::spawn_blocking(move || self_c.read_text(true)).await;
                    let Ok(Ok(Some(text))) = read_res else {
                        continue;
                    };
                    if text.is_empty() || text.len() > MAX_CLIPBOARD_BYTES {
                        continue;
                    }
                    let is_echo = {
                        self.last_written_text
                            .lock()
                            .unwrap()
                            .as_deref()
                            .map(|prev| prev == text)
                            .unwrap_or(false)
                    };
                    if is_echo {
                        continue;
                    }
                    if let Err(e) = engine.push_clipboard(text, None, true).await {
                        tracing::debug!("Auto clipboard push skipped/failed: {e}");
                    }
                }
            });
        }
        #[cfg(not(windows))]
        {
            let _ = engine;
        }
    }
}

#[cfg(windows)]
const CF_UNICODETEXT: u32 = 13;

#[cfg(windows)]
fn clipboard_sequence_number() -> u32 {
    unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

#[cfg(windows)]
struct ClipboardGuard;

#[cfg(windows)]
impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::System::DataExchange::CloseClipboard();
        }
    }
}

#[cfg(windows)]
fn open_clipboard_with_retry() -> Result<ClipboardGuard, String> {
    for attempt in 0..5 {
        let ok = unsafe {
            windows_sys::Win32::System::DataExchange::OpenClipboard(std::ptr::null_mut())
        };
        if ok != 0 {
            return Ok(ClipboardGuard);
        }
        if attempt < 4 {
            std::thread::sleep(Duration::from_millis(15));
        }
    }
    Err("Clipboard is currently locked by another application".into())
}

#[cfg(windows)]
fn wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn is_sensitive_clipboard_open() -> bool {
    use windows_sys::Win32::System::DataExchange::{
        GetClipboardData, IsClipboardFormatAvailable, RegisterClipboardFormatW,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    unsafe {
        let excl_name = wide_null("ExcludeClipboardContentFromMonitorProcessing");
        let excl_fmt = RegisterClipboardFormatW(excl_name.as_ptr());
        if excl_fmt != 0 && IsClipboardFormatAvailable(excl_fmt) != 0 {
            return true;
        }

        let hist_name = wide_null("CanIncludeInClipboardHistory");
        let hist_fmt = RegisterClipboardFormatW(hist_name.as_ptr());
        if hist_fmt != 0 && IsClipboardFormatAvailable(hist_fmt) != 0 {
            let handle = GetClipboardData(hist_fmt);
            if !handle.is_null() {
                let size = GlobalSize(handle);
                if size >= 4 {
                    let ptr = GlobalLock(handle) as *const u32;
                    if !ptr.is_null() {
                        let allowed = *ptr;
                        GlobalUnlock(handle);
                        if allowed == 0 {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

#[cfg(windows)]
fn read_os_clipboard_text(skip_sensitive: bool) -> Result<Option<String>, String> {
    use windows_sys::Win32::System::DataExchange::{GetClipboardData, IsClipboardFormatAvailable};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    let _guard = open_clipboard_with_retry()?;

    if skip_sensitive && is_sensitive_clipboard_open() {
        return Ok(None);
    }

    unsafe {
        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
            return Ok(None);
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        if handle.is_null() {
            return Ok(None);
        }
        let byte_len = GlobalSize(handle);
        if byte_len < 2 {
            return Ok(None);
        }
        let ptr = GlobalLock(handle) as *const u16;
        if ptr.is_null() {
            return Err("Failed to lock clipboard memory".into());
        }
        let max_u16 = byte_len / 2;
        let slice = std::slice::from_raw_parts(ptr, max_u16);
        let nul_pos = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        let text = String::from_utf16_lossy(&slice[..nul_pos]);
        GlobalUnlock(handle);
        if text.is_empty() {
            Ok(None)
        } else {
            Ok(Some(text))
        }
    }
}

#[cfg(windows)]
fn write_os_clipboard_text(text: &str) -> Result<(), String> {
    use windows_sys::Win32::Foundation::GlobalFree;
    use windows_sys::Win32::System::DataExchange::{EmptyClipboard, SetClipboardData};
    use windows_sys::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE,
    };

    let utf16 = wide_null(text);
    let byte_len = utf16.len() * std::mem::size_of::<u16>();
    let _guard = open_clipboard_with_retry()?;

    unsafe {
        if EmptyClipboard() == 0 {
            return Err("Failed to clear Windows clipboard".into());
        }
        let hmem = GlobalAlloc(GMEM_MOVEABLE, byte_len);
        if hmem.is_null() {
            return Err("Failed to allocate clipboard memory".into());
        }
        let dst = GlobalLock(hmem) as *mut u16;
        if dst.is_null() {
            GlobalFree(hmem);
            return Err("Failed to lock allocated clipboard memory".into());
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), dst, utf16.len());
        GlobalUnlock(hmem);

        if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
            GlobalFree(hmem);
            return Err("SetClipboardData failed".into());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn read_os_clipboard_text(_skip_sensitive: bool) -> Result<Option<String>, String> {
    Ok(None)
}

#[cfg(not(windows))]
fn write_os_clipboard_text(_text: &str) -> Result<(), String> {
    Ok(())
}
