// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(
    any(not(debug_assertions), feature = "dsh-companion"),
    windows_subsystem = "windows"
)]

fn main() {
    aura_translation_lib::run()
}
