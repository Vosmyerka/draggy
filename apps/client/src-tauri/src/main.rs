#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(windows)]
    {
        // Prevent VPN system proxies (e.g. Happ / Xray / Clash) and TUN FakeIP DNS
        // from intercepting or stalling WebView2's internal `tauri.localhost` UI & HUD overlay.
        if std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_none() {
            // SAFETY: called on the main thread at process startup before any threads are spawned.
            unsafe {
                std::env::set_var(
                    "WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS",
                    "--no-proxy-server --host-resolver-rules=\"MAP *.localhost 127.0.0.1\"",
                );
            }
        }
    }

    draggy_client_lib::run()
}
