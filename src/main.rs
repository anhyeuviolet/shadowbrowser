#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use eframe::egui;
use shadowbrowser::settings::Settings;
use shadowbrowser::ui::App;
use shadowbrowser::{logging, selftest, vss};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::HSTRING;

fn main() -> ExitCode {
    logging::install_panic_hook();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |name: &str| {
        args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(PathBuf::from)
    };
    if args.iter().any(|a| a == "--self-test") {
        let (text, ok) = selftest::run(value("--work"), args.iter().any(|a| a == "--allow-existing"));
        print!("{text}");
        // The release build has no console, so the result also goes to a file.
        let out = value("--out").unwrap_or_else(|| "shadowbrowser-selftest.txt".into());
        let _ = std::fs::write(out, format!("\u{feff}{text}"));
        return if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }

    let glow = args.iter().any(|a| a == "--opengl");
    let Err(e) = run(if glow { eframe::Renderer::Glow } else { eframe::Renderer::Wgpu }) else {
        return ExitCode::SUCCESS;
    };
    logging::write(&format!("window failed (opengl: {glow}): {e}"));
    // Some remote desktops and virtual machines lack Direct3D 12. An event loop cannot be
    // created twice in one process, so the second attempt is a new process.
    if !glow
        && let Ok(exe) = std::env::current_exe()
        && std::process::Command::new(exe).arg("--opengl").spawn().is_ok()
    {
        return ExitCode::SUCCESS;
    }
    let text = HSTRING::from(format!(
        "Không mở được cửa sổ / Could not open the window:\n{e}\n\n{}",
        logging::path().display()
    ));
    // SAFETY: both strings are NUL terminated and outlive the call.
    unsafe { MessageBoxW(None, &text, &HSTRING::from("ShadowBrowser"), MB_OK | MB_ICONERROR) };
    ExitCode::FAILURE
}

fn run(renderer: eframe::Renderer) -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png"))
        .unwrap_or_default();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ShadowBrowser")
            .with_inner_size([1180.0, 740.0])
            .with_min_inner_size([860.0, 480.0])
            .with_icon(Arc::new(icon)),
        renderer,
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "ShadowBrowser",
        options,
        Box::new(|cc| {
            Ok(Box::new(App::new(&cc.egui_ctx, Arc::new(vss::list), Settings::load(), true)))
        }),
    )
}
