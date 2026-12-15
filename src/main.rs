#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod cache;
mod mark;
use viro::{graph, parse};
mod layout;

mod ui;
mod watch;
use std::path::PathBuf;
fn main() -> Result<(), String> {
    let result = run();
    #[cfg(windows)]
    if let Err(message) = &result {
        use windows_sys::Win32::{
            System::Console::GetConsoleCP,
            UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK},
        };
        attach_parent_console();
        // SAFETY: both UTF-16 strings are terminated and live until the dialog closes.
        unsafe {
            if GetConsoleCP() == 0 {
                let text: Vec<u16> = message.encode_utf16().chain([0]).collect();
                let title: Vec<u16> = "Viro".encode_utf16().chain([0]).collect();
                MessageBoxW(
                    std::ptr::null_mut(),
                    text.as_ptr(),
                    title.as_ptr(),
                    MB_ICONERROR | MB_OK,
                );
            }
        }
    }
    result
}

#[cfg(windows)]
fn valid_handle(which: u32) -> bool {
    use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, System::Console::GetStdHandle};
    // SAFETY: reading a standard handle does not transfer ownership.
    let handle = unsafe { GetStdHandle(which) };
    !handle.is_null() && handle != INVALID_HANDLE_VALUE
}

fn attach_parent_console() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{
            AttachConsole, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
        };
        if !valid_handle(STD_OUTPUT_HANDLE) && !valid_handle(STD_ERROR_HANDLE) {
            // SAFETY: the parent sentinel requires no handles or buffers.
            unsafe {
                AttachConsole(ATTACH_PARENT_PROCESS);
            }
        }
    }
}

fn run() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let mut vault: Option<PathBuf> = None;
    let mut explicit_profile = false;
    let mut check = false;
    let mut profile = cache::Profile::default();
    let mut safe = false;
    while let Some(a) = args.next() {
        if a == "--space" || a == "--vault" {
            vault = Some(args.next().ok_or("Missing space path")?.into())
        } else if a == "--safe-mode" {
            safe = true;
        } else if a == "--profile" {
            explicit_profile = true;
            profile = args
                .next()
                .and_then(|s| s.into_string().ok())
                .ok_or("Missing profile name")?
                .parse()?;
        } else if a == "--check" {
            check = true
        } else {
            return Err(
                "Usage: viro [--space PATH] [--check] [--safe-mode] [--profile NAME]".into(),
            );
        }
    }

    // Without --space, the catalog's startup or most recent space wins; the
    // working directory is only a fallback.
    let explicit_vault = vault.is_some();
    let mut root =
        std::path::absolute(vault.unwrap_or_else(|| ".".into())).map_err(|e| e.to_string())?;
    let preferred = ui::catalog::startup(&mut root, explicit_vault);
    if check {
        attach_parent_console();
        let mut files = parse::Files::new();
        let report = parse::refresh_index(&root, &mut files, &[], false)?;
        for warning in &report.warnings {
            eprintln!("warning: {warning}");
        }
        graph::Graph::build(&files).report();
        return Ok(());
    }
    if !explicit_profile {
        profile = preferred;
    }
    let options = eframe::NativeOptions {
        renderer: eframe::Renderer::Wgpu,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1360., 870.])
            .with_min_inner_size([640., 360.])
            // Viro draws its own caption buttons in the tab strip, and its own
            // squircle corners on a transparent window.
            .with_decorations(false)
            .with_transparent(true)
            .with_icon(eframe::egui::IconData {
                rgba: mark::pixels(64),
                width: 64,
                height: 64,
            }),
        wgpu_options: transparent_wgpu(),
        ..Default::default()
    };
    eframe::run_native(
        "Viro",
        options,
        Box::new(move |cc| {
            ui::gpu::init(cc.wgpu_render_state.as_ref().unwrap());
            #[cfg(windows)]
            ui::chrome::square_system_frame(cc);
            Ok(Box::new(ui::App::open(root, &cc.egui_ctx, profile, safe)))
        }),
    )
    .map_err(|e| e.to_string())?;
    // "Restart now" after a self-update: the window has closed and released the
    // workspace lease, so the new binary can open the vault for writing.
    let restart = ui::update::RESTART
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    if let Some((exe, args)) = restart {
        std::process::Command::new(exe)
            .args(args)
            .spawn()
            .map_err(|e| format!("Could not restart Viro: {e}"))?;
    }
    Ok(())
}

/// DX12 presents through a DirectComposition visual, the only DX12 swapchain that
/// composes window transparency.
fn transparent_wgpu() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::egui_wgpu::{WgpuConfiguration, WgpuSetup, WgpuSetupCreateNew};
    let mut setup = WgpuSetupCreateNew::default();
    setup
        .instance_descriptor
        .backend_options
        .dx12
        .presentation_system = wgpu_types::Dx12SwapchainKind::DxgiFromVisual;
    WgpuConfiguration {
        wgpu_setup: WgpuSetup::CreateNew(setup),
        ..Default::default()
    }
}

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod fixture;
