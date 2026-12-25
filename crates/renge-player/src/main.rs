#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[global_allocator]
static ALLOC: renge_core::profiler::alloc::CountingAlloc = renge_core::profiler::alloc::CountingAlloc;

fn main() -> eframe::Result<()> {
    renge_core::profiler::alloc::CountingAlloc::mark_installed();
    renge_player::player_app::run()
}
