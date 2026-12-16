// No console window in release builds. Debug builds keep one for stdout logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    interlude_lib::run();
}
