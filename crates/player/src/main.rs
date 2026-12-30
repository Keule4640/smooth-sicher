#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    smooth_player::main(std::env::args().skip(1).collect());
}
