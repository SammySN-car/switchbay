#![forbid(unsafe_code)]

//! `switchbayd` — Switchbay background session daemon.

fn main() {
    // `04 §6`: clear any inherited `ignore Ctrl+C` flag before spawning ConPTY children.
    sb_pty::reset_inherited_ctrl_c_ignore();
}
