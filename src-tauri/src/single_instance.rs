//! Opening the launcher a second time shows the one that is already running.

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};

    type Handle = *mut c_void;

    const WAIT_OBJECT_0: u32 = 0;
    const WAIT_ABANDONED: u32 = 0x80;
    const INFINITE: u32 = u32::MAX;
    const ASFW_ANY: u32 = u32::MAX;
    /// Longer than the shutdown of a launcher that is still saving a server.
    const HAND_OVER_TRIES: u32 = 300;

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(attributes: *const c_void, owner: i32, name: *const u16) -> Handle;
        fn CreateEventW(
            attributes: *const c_void,
            manual_reset: i32,
            initial: i32,
            name: *const u16,
        ) -> Handle;
        fn SetEvent(event: Handle) -> i32;
        fn WaitForSingleObject(handle: Handle, millis: u32) -> u32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn AllowSetForegroundWindow(process: u32) -> i32;
    }

    static ENDING: AtomicBool = AtomicBool::new(false);

    fn wide(text: String) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// False when another launcher took over the request, so this one should end.
    pub fn claim(identifier: &str, on_opened_again: impl Fn() + Send + 'static) -> bool {
        // SAFETY: plain Win32 calls with null-terminated names; both handles live until exit.
        let (mutex, event) = unsafe {
            (
                CreateMutexW(
                    std::ptr::null(),
                    0,
                    wide(format!("Local\\{identifier}.running")).as_ptr(),
                ),
                CreateEventW(
                    std::ptr::null(),
                    0,
                    0,
                    wide(format!("Local\\{identifier}.show")).as_ptr(),
                ),
            )
        };
        // For example started as another user: work as if it were alone.
        if mutex.is_null() || event.is_null() {
            return true;
        }
        let owned = |millis| {
            matches!(
                unsafe { WaitForSingleObject(mutex, millis) },
                WAIT_OBJECT_0 | WAIT_ABANDONED
            )
        };
        if !owned(0) {
            unsafe { AllowSetForegroundWindow(ASFW_ANY) };
            let mut mine = false;
            for _ in 0..HAND_OVER_TRIES {
                unsafe { SetEvent(event) };
                if owned(100) {
                    mine = true;
                    break;
                }
                // Nobody took the signal: the other launcher is just ending, so wait for it.
                if unsafe { WaitForSingleObject(event, 0) } != WAIT_OBJECT_0 {
                    return false;
                }
            }
            if !mine {
                return true;
            }
            // Left over from asking the launcher that has ended.
            unsafe { WaitForSingleObject(event, 0) };
        }
        let event = event as usize;
        std::thread::spawn(move || loop {
            let signalled = unsafe { WaitForSingleObject(event as Handle, INFINITE) };
            if signalled != WAIT_OBJECT_0 {
                return;
            }
            if ENDING.load(Ordering::SeqCst) {
                unsafe { SetEvent(event as Handle) };
                return;
            }
            on_opened_again();
        });
        true
    }

    /// From now on a second launcher waits for this one to end instead of handing over to it.
    pub fn ending() {
        ENDING.store(true, Ordering::SeqCst);
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn claim(_identifier: &str, _on_opened_again: impl Fn() + Send + 'static) -> bool {
        true
    }
    pub fn ending() {}
}

pub use imp::{claim, ending};
