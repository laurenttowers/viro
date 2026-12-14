mod cache;
mod mark;
use viro::{graph, parse};
mod layout;

mod ui;
mod watch;
use std::path::PathBuf;
fn main() -> Result<(), String> {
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
            // Viro draws its own caption buttons in the tab strip.
            .with_decorations(false)
            .with_icon(eframe::egui::IconData {
                rgba: mark::pixels(64),
                width: 64,
                height: 64,
            }),
        ..Default::default()
    };
    eframe::run_native(
        "Viro",
        options,
        Box::new(move |cc| {
            ui::gpu::init(cc.wgpu_render_state.as_ref().unwrap());
            #[cfg(windows)]
            ui::chrome::round_corners(cc);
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

#[cfg(test)]
#[path = "../tests/common/mod.rs"]
mod fixture;
