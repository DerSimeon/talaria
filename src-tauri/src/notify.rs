//! Tells the desktop about new mail.

/// `clicked` runs on another thread, as long as Talaria is still open.
#[cfg(windows)]
pub fn show(app_id: &str, title: &str, text: &str, clicked: impl Fn() + Send + 'static) {
    use tauri_winrt_notification::Toast;
    // Windows only takes notifications from installed apps. Development builds borrow a name.
    let from = if cfg!(debug_assertions) {
        Toast::POWERSHELL_APP_ID
    } else {
        app_id
    };
    let toast = Toast::new(from)
        .title(title)
        .text1(text)
        .on_activated(move |_| {
            clicked();
            Ok(())
        });
    // Notifications may be switched off in Windows. The mail is in the list either way.
    let _ = toast.show();
}

// ponytail: only Windows is built and tested for now. macOS and Linux need notify-rust here.
#[cfg(not(windows))]
pub fn show(_: &str, _: &str, _: &str, _: impl Fn() + Send + 'static) {}
