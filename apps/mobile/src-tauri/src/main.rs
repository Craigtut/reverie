// Desktop entry for running the viewer shell on a Mac during development.
// Phones and tablets start through `run` in lib.rs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    reverie_mobile_lib::run();
}
