#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    draggy_client_lib::prepare_webview2_env();
    draggy_client_lib::run()
}
