use crate::rpc::UserEvent;
use tao::event_loop::EventLoopProxy;

pub const APP_MUTEX_NAME: &str = "Local\\ClipForge_SingleInstance_App_Mutex_2026";
pub const MARKER_PROP_NAME: &str = "ClipForge_SingleInstance_Marker";
pub const RESTORE_MSG_NAME: &str = "ClipForge_RestoreWindow_Message";

#[cfg(windows)]
mod platform {
    use super::*;
    use crate::win::to_wide;
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, WPARAM,
    };
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, EnumWindows, FindWindowW, GetPropW, PostMessageW, RegisterWindowMessageW,
        RemovePropW, SetForegroundWindow, SetPropW, ShowWindow, SW_RESTORE, SW_SHOW, WM_NCDESTROY,
    };

    const SUBCLASS_ID: usize = 0xCF01;

    pub struct SingleInstanceGuard {
        handle: HANDLE,
    }

    unsafe impl Send for SingleInstanceGuard {}
    unsafe impl Sync for SingleInstanceGuard {}

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }
    }

    struct SearchContext {
        target_hwnd: HWND,
        marker_prop: Vec<u16>,
    }

    unsafe extern "system" fn enum_windows_callback(hwnd: HWND, lparam: LPARAM) -> i32 {
        let ctx = &mut *(lparam as *mut SearchContext);
        let val = GetPropW(hwnd, ctx.marker_prop.as_ptr());
        if !val.is_null() {
            ctx.target_hwnd = hwnd;
            return 0;
        }
        1
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        subclass_id: usize,
        ref_data: usize,
    ) -> isize {
        if ref_data != 0 {
            let (proxy, custom_msg_id) = &*(ref_data as *const (EventLoopProxy<UserEvent>, u32));
            if msg == *custom_msg_id {
                let _ = proxy.send_event(UserEvent::RestoreWindow);
                return 0;
            }
            if msg == WM_NCDESTROY {
                let _ = Box::from_raw(ref_data as *mut (EventLoopProxy<UserEvent>, u32));
                let prop_name = to_wide(MARKER_PROP_NAME);
                RemovePropW(hwnd, prop_name.as_ptr());
                RemoveWindowSubclass(hwnd, Some(subclass_proc), subclass_id);
            }
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    pub fn check_single_instance() -> Option<SingleInstanceGuard> {
        let mutex_name = to_wide(APP_MUTEX_NAME);
        let handle = unsafe { CreateMutexW(std::ptr::null(), 1, mutex_name.as_ptr()) };
        let last_error = unsafe { GetLastError() };

        if !handle.is_null() && last_error == ERROR_ALREADY_EXISTS {
            let mut ctx = SearchContext {
                target_hwnd: std::ptr::null_mut(),
                marker_prop: to_wide(MARKER_PROP_NAME),
            };
            unsafe {
                EnumWindows(Some(enum_windows_callback), &mut ctx as *mut _ as LPARAM);
            }

            let mut hwnd = ctx.target_hwnd;
            if hwnd.is_null() {
                let title = to_wide("ClipForge");
                hwnd = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
            }

            if !hwnd.is_null() {
                unsafe {
                    let msg_name = to_wide(RESTORE_MSG_NAME);
                    let msg_id = RegisterWindowMessageW(msg_name.as_ptr());
                    if msg_id != 0 {
                        PostMessageW(hwnd, msg_id, 0, 0);
                    }
                    ShowWindow(hwnd, SW_RESTORE);
                    ShowWindow(hwnd, SW_SHOW);
                    BringWindowToTop(hwnd);
                    SetForegroundWindow(hwnd);
                }
            }

            unsafe {
                CloseHandle(handle);
            }
            return None;
        }

        Some(SingleInstanceGuard { handle })
    }

    pub fn register_main_window(window: &tao::window::Window, proxy: EventLoopProxy<UserEvent>) {
        use tao::platform::windows::WindowExtWindows;
        let hwnd = window.hwnd() as HWND;
        if !hwnd.is_null() {
            unsafe {
                let prop_name = to_wide(MARKER_PROP_NAME);
                SetPropW(hwnd, prop_name.as_ptr(), 1isize as HANDLE);

                let msg_name = to_wide(RESTORE_MSG_NAME);
                let msg_id = RegisterWindowMessageW(msg_name.as_ptr());

                let proxy_box = Box::new((proxy, msg_id));
                let ref_data = Box::into_raw(proxy_box) as usize;
                SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, ref_data);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn test_mutex_already_exists() {
        let test_mutex_name = to_wide("Local\\ClipForge_Test_Mutex_12345");
        let h1 = unsafe { CreateMutexW(std::ptr::null(), 1, test_mutex_name.as_ptr()) };
        assert!(!h1.is_null());

        let h2 = unsafe { CreateMutexW(std::ptr::null(), 1, test_mutex_name.as_ptr()) };
        assert!(!h2.is_null());
        let err = unsafe { GetLastError() };
        assert_eq!(err, ERROR_ALREADY_EXISTS);

        unsafe {
            CloseHandle(h1);
            CloseHandle(h2);
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub struct SingleInstanceGuard;

    pub fn check_single_instance() -> Option<SingleInstanceGuard> {
        Some(SingleInstanceGuard)
    }

    pub fn register_main_window(_window: &tao::window::Window, _proxy: EventLoopProxy<UserEvent>) {}
}

pub use platform::{check_single_instance, register_main_window};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_to_wide_null_terminated() {
        #[cfg(windows)]
        {
            let wide = crate::win::to_wide("Test");
            assert_eq!(wide.len(), 5);
            assert_eq!(wide[4], 0);
            assert_eq!(wide[0], 'T' as u16);
        }
    }

    #[test]
    fn test_mutex_creation_and_already_exists() {
        #[cfg(windows)]
        platform::test_mutex_already_exists();
    }

    #[test]
    fn test_marker_and_msg_names() {
        #[cfg(windows)]
        {
            let marker = crate::win::to_wide(MARKER_PROP_NAME);
            let msg = crate::win::to_wide(RESTORE_MSG_NAME);
            assert_eq!(*marker.last().unwrap(), 0);
            assert_eq!(*msg.last().unwrap(), 0);
        }
    }
}
