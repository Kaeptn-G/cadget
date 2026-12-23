//! On Windows `cadget` is built as a GUI program, so starting the app opens no console window.
//! A GUI program gets no console of its own: it attaches to the one it was started from, if any,
//! so `--help`, `cadget mcp` and error messages still reach a terminal. Standard handles that a
//! parent redirected (an MCP client's pipes) stay as they are.

/// Attaches to the parent's console when there is one; does nothing elsewhere.
#[cfg(windows)]
pub fn attach_parent() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = u32::MAX;
    // SAFETY: plain Win32 call without pointers; failure (no parent console) is harmless.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

#[cfg(not(windows))]
pub fn attach_parent() {}

/// Shows a startup error where the user sees it: in a dialog on Windows, where a program started
/// from Explorer has no console, and on stderr everywhere.
pub fn report_error(message: &str) {
    eprintln!("cadget: {message}");
    #[cfg(windows)]
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Cadget")
        .set_description(message)
        .show();
}
