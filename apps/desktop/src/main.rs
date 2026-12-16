#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    patchwork_app::start_trace(std::time::Instant::now());
    let code = patchwork_app::run();
    if code != 0 {
        std::process::exit(code);
    }
}
