use std::fmt;

#[cfg(not(windows))]
pub(crate) fn write(message: fmt::Arguments<'_>) {
    eprintln!("{message}");
}

#[cfg(windows)]
pub(crate) fn write(message: fmt::Arguments<'_>) {
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::PathBuf;

    let result = (|| {
        let root = std::env::var_os("LOCALAPPDATA").ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, "LOCALAPPDATA not set")
        })?;
        let dir = PathBuf::from(root).join("mpc-app");
        fs::create_dir_all(&dir)?;
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("mpc-app.log"))?;
        let timestamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
        let message = message
            .to_string()
            .replace('\r', "\\r")
            .replace('\n', "\\n");
        file.write_all(format!("{timestamp} {message}\n").as_bytes())
    })();
    if let Err(error) = result {
        eprintln!("mpc-app: could not write log ({error}): {message}");
    }
}

pub(crate) fn report_error(message: fmt::Arguments<'_>) {
    write(format_args!("mpc-app: {message}"));
    #[cfg(windows)]
    {
        use std::ptr::null_mut;
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

        let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<_>>();
        let text = wide(&message.to_string().replace('\0', "�"));
        let title = wide("MPC-HC Rust error");
        // SAFETY: both UTF-16 strings are NUL-terminated and live until the call returns.
        unsafe {
            MessageBoxW(
                null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR,
            )
        };
    }
}
