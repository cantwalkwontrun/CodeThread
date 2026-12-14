//! Keep Git helpers and encoder launchers in a private job for cancellation.
use std::process::Child;
pub struct Job {
    #[cfg(windows)]
    handle: Option<std::os::windows::io::OwnedHandle>,
}
impl Job {
    pub fn new(child: &Child) -> Self {
        #[cfg(not(windows))]
        let _ = child;
        Self {
            #[cfg(windows)]
            handle: assign(child),
        }
    }
    pub fn terminate(&self, child: &mut Child) {
        #[cfg(windows)]
        if let Some(job) = &self.handle {
            use std::os::windows::io::AsRawHandle;
            // SAFETY: owned live handle to the unnamed job assigned at spawn.
            unsafe {
                windows_sys::Win32::System::JobObjects::TerminateJobObject(job.as_raw_handle(), 1);
            }
        }
        // Also covers platforms without jobs and denied job assignments.
        let _ = child.kill();
    }
}
#[cfg(windows)]
fn assign(child: &std::process::Child) -> Option<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW};
    // SAFETY: the job is unnamed and has default security. Its only handle
    // transfers to OwnedHandle and the borrowed child is live for assignment.
    unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if handle.is_null() {
            return None;
        }
        let job = OwnedHandle::from_raw_handle(handle);
        (AssignProcessToJobObject(handle, child.as_raw_handle()) != 0).then_some(job)
    }
}
