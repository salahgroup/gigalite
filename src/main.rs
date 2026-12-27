#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use gigalite::ui::{App, setup::Setup};
use gigalite::window;

fn main() {
    if let Err(e) = start() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn start() -> Result<(), String> {
    let arg = std::env::args_os().nth(1);
    let named = std::env::current_exe().ok().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_lowercase().contains("installation"))).unwrap_or(false);
    let remove = arg.as_ref().is_some_and(|a| a == "--desinstaller");
    if arg.as_ref().is_some_and(|a| a == "--installer" || a == "--desinstaller") && std::env::args_os().nth(2).is_some_and(|a| a == "--silencieux") {
        use gigalite::install::{Options, Places, install, uninstall};
        let done = Places::system().and_then(|p| if remove { uninstall(&p) } else { install(&p, &Options { desktop: false, associate: true }).map(|_| ()) });
        std::process::exit(i32::from(done.is_err()));
    }
    if remove || arg.as_ref().is_some_and(|a| a == "--installer") || arg.is_none() && named {
        return window::run(view().with_inner_size([560.0, 300.0]).with_resizable(false), move |_| Box::new(Setup::new(remove)));
    }
    if arg.is_some() {
        gigalite::lang::choose(&gigalite::ui::Settings::load().lang);
    }
    let cli = gigalite::cli::parse(std::env::args_os().skip(1));
    if let Some(code) = gigalite::cli::batch(&cli) {
        std::process::exit(code);
    }
    window::run(view().with_inner_size([1360.0, 860.0]).with_min_inner_size([820.0, 520.0]), move |ctx| {
        let mut a = App::new(ctx);
        a.start();
        a.command_line(cli);
        Box::new(a)
    })
}

fn view() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default().with_title("GigaLite").with_app_id("gigalite").with_icon(egui::IconData { rgba: gigalite::install::icon_rgba(64), width: 64, height: 64 })
}
