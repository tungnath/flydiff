#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
mod brand;
mod pane;
mod theme;
mod ui;
use std::{path::PathBuf, time::Instant};

fn main() -> eframe::Result {
    let launched = Instant::now();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "FlyDiff — native comparison\n\nflydiff [LEFT RIGHT]\nflydiff --folder LEFT RIGHT\nflydiff --merge BASE LOCAL REMOTE [--output PATH]\nflydiff --smoke REPORT.json [--frames 180] [LEFT RIGHT]\n\nGit: git config --global mergetool.flydiff.cmd 'flydiff --merge \"$BASE\" \"$LOCAL\" \"$REMOTE\" --output \"$MERGED\"'"
        );
        return Ok(());
    }
    let mut launch = ui::Launch::default();
    let mut positional = Vec::new();
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--folder" => launch.folder = true,
            "--merge" => launch.merge = true,
            "--light" => launch.light = true,
            "--output" | "--smoke" | "--edit-smoke" | "--idle-smoke" | "--frames" => {
                let flag = &args[index];
                index += 1;
                let Some(value) = args.get(index) else {
                    eprintln!("Missing value for {flag}");
                    std::process::exit(2);
                };
                match flag.as_str() {
                    "--output" => launch.output = Some(PathBuf::from(value)),
                    "--smoke" => launch.smoke = Some(PathBuf::from(value)),
                    "--edit-smoke" => {
                        launch.smoke = Some(PathBuf::from(value));
                        launch.edit = true;
                    }
                    "--idle-smoke" => {
                        launch.smoke = Some(PathBuf::from(value));
                        launch.idle = true;
                    }
                    _ => launch.frames = value.parse().unwrap_or(180).max(30),
                }
            }
            value if value.starts_with('-') => {
                eprintln!("Unknown option: {value}");
                std::process::exit(2);
            }
            value => positional.push(PathBuf::from(value)),
        }
        index += 1;
    }
    if !positional.is_empty() && positional.len() != if launch.merge { 3 } else { 2 } {
        eprintln!("Expected two paths, or three paths with --merge. See --help.");
        std::process::exit(2);
    }
    launch.paths = positional;
    let mut options = native_options(launch.smoke.is_none());
    if launch.idle {
        // eframe 0.33 has a Windows event-loop bug for invisible windows:
        // https://github.com/emilk/egui/issues/7776
        // Measure the normal visible-window event loop without showing or
        // activating a window on the user's desktop.
        options.viewport = options
            .viewport
            .with_visible(true)
            .with_active(false)
            .with_maximized(false)
            .with_position(eframe::egui::pos2(-10_000.0, -10_000.0));
    }
    eframe::run_native(
        "FlyDiff",
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, launch, launched)))),
    )
}

fn native_options(visible: bool) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("FlyDiff — Compare with clarity")
            .with_icon(brand::icon())
            .with_maximized(true)
            .with_inner_size([1240.0, 800.0])
            .with_min_inner_size([1100.0, 540.0])
            .with_visible(visible),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn desktop_window_starts_maximized_with_flydiff_branding() {
        let options = super::native_options(false);
        assert_eq!(options.viewport.maximized, Some(true));
        assert_eq!(
            options.viewport.title.as_deref(),
            Some("FlyDiff — Compare with clarity")
        );
        assert_eq!(options.viewport.icon.unwrap().width, 256);
    }
}
