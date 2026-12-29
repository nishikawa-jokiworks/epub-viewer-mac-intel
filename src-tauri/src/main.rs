// Windowsでコンソールウインドウを出さない
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    epub_viewer_lib::run()
}
