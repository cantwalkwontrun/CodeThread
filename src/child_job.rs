//! Keep Git helpers and encoder launchers in a private job for cancellation.
use std::process::Command;

// The Windows test binary has no console. Without CREATE_NO_WINDOW each
// fixture can ask Windows Terminal for a separate, empty window.
#[cfg(test)]
pub(crate) fn fixture_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    let command = std::process::Command::new(program);
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        let mut hidden = command;
        hidden.creation_flags(0x08000000);
        hidden
    };
    command
}

// A launcher can immediately create descendants that inherit our pipes.
// Let the job wrapper own startup and cancellation together. Fail the launch
// if membership cannot be guaranteed, even inside a restricted parent job.
#[cfg(windows)]
pub fn spawn(command: Command) -> std::io::Result<Box<dyn process_wrap::std::ChildWrapper>> {
    use process_wrap::std::{CommandWrap, CreationFlags, JobObject};
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;
    CommandWrap::from(command)
        .wrap(CreationFlags(CREATE_NO_WINDOW))
        .wrap(JobObject)
        .spawn()
}

#[cfg(not(windows))]
pub fn spawn(mut command: Command) -> std::io::Result<std::process::Child> {
    command.spawn()
}

#[cfg(windows)]
#[test]
fn cancellation_includes_fast_launcher_descendants() {
    use std::{
        process::Stdio,
        time::{Duration, Instant},
    };
    const MODE: &str = "CODETHREAD_JOB_TEST";
    let mut cmd = fixture_command(std::env::current_exe().unwrap());
    cmd.args([
        "--exact",
        "child_job::cancellation_includes_fast_launcher_descendants",
    ])
    .stdout(Stdio::null());
    match std::env::var(MODE).as_deref() {
        Ok("worker") => {
            std::fs::write(std::env::var_os("CODETHREAD_JOB_READY").unwrap(), b"ready").unwrap();
            std::thread::sleep(Duration::from_secs(10));
        }
        Ok("launcher") => {
            // Intentionally exit first. The parent job must retain the worker.
            drop(cmd.env(MODE, "worker").spawn().unwrap());
        }
        _ => {
            let dir = tempfile::tempdir().unwrap();
            let ready = dir.path().join("ready");
            cmd.env(MODE, "launcher")
                .env("CODETHREAD_JOB_READY", &ready);
            let mut child = spawn(cmd).unwrap();
            let start = Instant::now();
            while !ready.exists() && start.elapsed() < Duration::from_secs(4) {
                std::thread::sleep(Duration::from_millis(10));
            }
            let pending = child.try_wait().unwrap().is_none();
            child.kill().unwrap();
            assert!(pending && ready.exists());
            assert!(child.try_wait().unwrap().is_some());
            assert!(start.elapsed() < Duration::from_secs(6));
        }
    }
}
