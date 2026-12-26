#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
//! Aim Lens: a light mouse-aim recorder and coach for Windows.

use aimlens::files;
#[allow(unused_imports)]
use aimlens::{analysis, calibrate, games, rec, report, store, synth};
#[cfg(windows)]
mod win;

use std::path::PathBuf;

fn base_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let base = base_dir();
    let no_open = args.iter().any(|a| a == "--no-open");
    let result = match args.first().map(|s| s.as_str()) {
        Some("--report") => match args.get(1) {
            Some(f) => Some(files::make_report(&base, std::path::Path::new(f), false)),
            None => Some(Err("usage: AimLens --report <file.aimrec>".to_string())),
        },
        Some("--demo") => Some(files::make_demo(&base, args.get(1).map(|s| s.as_str()).filter(|s| !s.starts_with("--")).unwrap_or("high_sens"))),
        _ => None,
    };
    match result {
        Some(Ok(p)) => {
            println!("{}", p.display());
            #[cfg(windows)]
            if !no_open {
                let w = win::wide(&p.to_string_lossy());
                let op = win::wide("open");
                unsafe {
                    windows_sys::Win32::UI::Shell::ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), w.as_ptr(), std::ptr::null(), std::ptr::null(), 1);
                }
            }
            let _ = no_open;
        }
        Some(Err(e)) => {
            eprintln!("{}", e);
            std::process::exit(1);
        }
        None => {
            #[cfg(windows)]
            win::run(base, !args.iter().any(|a| a == "--tray"));
            #[cfg(not(windows))]
            eprintln!("Aim Lens runs on Windows. On this system use --demo [profile] or --report <file.aimrec>.");
        }
    }
}
