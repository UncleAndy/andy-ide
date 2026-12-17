//! The andy-ide application: window, panels and the editor.

mod agent;
mod app;
mod credits;
mod editor;
mod git;
#[cfg(test)]
mod gui_tests;
#[cfg(test)]
mod image_gui_tests;
#[cfg(test)]
mod image_tests;
mod images;
mod log;
mod lsp;
#[cfg(test)]
mod markdown_image_tests;
mod markdown_images;
mod mcp;
mod notify;
mod rename;
mod state;
mod terminals;
#[cfg(test)]
mod test_serial;
mod ui;

use std::path::PathBuf;

/// What `--help` prints.
///
/// A window is not the only thing a program is asked for: a package script asks which version it is,
/// and a person who has just unpacked an archive asks what to type. Both answers have to come without
/// a display and without a window.
const HELP: &str = "\
andy-ide — an editor in a window, with a terminal, git and an agent beside the text.

Usage: andy-ide [--project <dir>] [--file <path>]

  --project <dir>   the project to open; the directory the command was given in otherwise
  --file <path>     a file to open in the editor
  -h, --help        this text
  -V, --version     the version, and the commit the build was made from

Started in the home — which is where a desktop launcher puts every program it starts — the window
opens the newest project of the recent list that no other window has, and keeps one of its own under
<home>/andy-ide/projects/default when every one of them is open already. One project, one window: a
project another window has open is not opened again (config.toml: `default_project`).

The window keeps its settings in $XDG_CONFIG_HOME/andy-ide/config.toml (~/.config/andy-ide), the
project's own in <project>/.andy-ide/, and its log in $XDG_STATE_HOME/andy-ide/andy-ide.log.
";

/// The line `--version` prints: the number, and the commit the build was made from.
fn version_line() -> String {
    format!(
        "andy-ide {} ({})",
        env!("CARGO_PKG_VERSION"),
        env!("ANDY_IDE_COMMIT")
    )
}

/// Command line of the application.
#[derive(Debug, Default)]
struct Args {
    project: Option<PathBuf>,
    file: Option<PathBuf>,
    help: bool,
    version: bool,
}

impl Args {
    /// Parses `--project <path>`, `--file <path>`, `--help` and `--version`; unknowns are ignored.
    ///
    /// Ignoring an unknown argument is deliberate: the window is started from launchers, from menus and
    /// from scripts written for other editors, and a flag nobody recognises is a worse reason to refuse
    /// to open than a flag nobody needed.
    fn parse<I: IntoIterator<Item = String>>(args: I) -> Self {
        let mut parsed = Args::default();
        let mut iter = args.into_iter();
        while let Some(arg) = iter.next() {
            match arg.as_str() {
                "--project" => parsed.project = iter.next().map(PathBuf::from),
                "--file" => parsed.file = iter.next().map(PathBuf::from),
                "-h" | "--help" => parsed.help = true,
                "-V" | "--version" => parsed.version = true,
                _ => {}
            }
        }
        parsed
    }
}

/// The window the native backend is asked for.
///
/// Whether it opens maximized is read from the configuration before the window
/// exists: the window manager has to know on the first frame, and asking for it
/// afterwards means the window is seen at its old size first.
fn options(config: &ide_core::Config) -> eframe::NativeOptions {
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1280.0, 800.0])
        // The title carries the build: which commit the window in front of a person was made from.
        // `ANDY_IDE_COMMIT` comes from `build.rs`; see the note there for why it is worth a title.
        .with_title(format!(
            "andy-ide {} ({})",
            env!("CARGO_PKG_VERSION"),
            env!("ANDY_IDE_COMMIT")
        ))
        .with_maximized(config.window_maximized)
        // The icon of the window is the icon of the application: a task bar, a window list and
        // an alt-tab switcher show whatever the window carries, and a program with no icon of
        // its own is a grey square in all three. The file is the same one the packaging turns
        // into `.ico` and `.icns`, so there is one picture of this program everywhere.
        .with_icon(load_icon());
    // The window's own menu row is the title bar (see `ui::titlebar`): no desktop frame outside
    // macOS, and macOS keeps its traffic lights over a full-size content view.
    let viewport = if cfg!(target_os = "macos") {
        viewport
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
    } else {
        viewport.with_decorations(false)
    };
    eframe::NativeOptions {
        viewport,
        ..Default::default()
    }
}

/// The window's icon, read from the PNG the packaging starts from.
///
/// It is baked into the binary rather than looked for beside it: an installed program has no
/// `assets/` directory next to it, and an icon that is missing at run time is a grey square —
/// silently, which is the one way this can go wrong without anyone noticing.
fn load_icon() -> egui::IconData {
    let bytes = include_bytes!("../../../assets/andy-ide.png");
    let image = image::load_from_memory(bytes)
        .expect("the application icon in assets/ is a PNG this build can read")
        .to_rgba8();
    let (width, height) = image.dimensions();
    egui::IconData {
        rgba: image.into_raw(),
        width,
        height,
    }
}

fn main() -> eframe::Result<()> {
    let args = Args::parse(std::env::args().skip(1));

    // Asked before anything is opened: a `--version` that starts a log file, a notification probe and a
    // window is a `--version` that hangs a packaging script.
    if args.help {
        print!("{HELP}");
        return Ok(());
    }
    if args.version {
        println!("{}", version_line());
        return Ok(());
    }

    // The log of the window: a file that is rotated at ten megabytes, and the standard error.
    log::init();

    if std::env::var_os("ANDY_IDE_NOTIFY_PROBE").is_some() {
        crate::notify::probe();
    }

    let config_dir = state::config_dir();
    let config = ide_core::Config::load_or_default(&config_dir.join("config.toml"));

    // What this launch opens is decided before there is a window: a project another window already
    // has must not open one at all, and one rule answers every way of starting the program.
    let recent = ide_core::Recent::load(&config_dir.join("recent.json"));
    let home = ide_core::launch::home();
    let house = config
        .default_project
        .clone()
        .or_else(|| ide_core::launch::house(home.as_deref()));
    let answer = ide_core::launch::decide(
        args.project.clone(),
        std::env::current_dir().ok(),
        recent.list(),
        house.as_deref(),
        home.as_deref(),
    );
    let (project, lock, how) = match answer {
        ide_core::launch::Answer::Show { project, how, lock } => {
            // One form of the path for everything that compares them: the lock, the recent list and
            // the project itself have to speak of the same directory.
            let project = std::fs::canonicalize(&project).unwrap_or(project);
            (Some(project), lock, Some(how))
        }
        ide_core::launch::Answer::Busy { project } => {
            // No window at all: a second one on the same tree is two windows writing one file. From
            // the launcher there is no terminal to read a reason in, so the desk is told as well.
            use crate::notify::{Surface, System};
            eprintln!("andy-ide: {} is open in another window", project.display());
            tracing::warn!(
                project = %project.display(),
                "the project is open in another window"
            );
            let body = format!("{} уже открыт в другом окне", project.display());
            if let Err(error) = System.show("andy-ide уже открыт", &body) {
                tracing::warn!(%error, "the desk refused the notice");
            }
            std::process::exit(1);
        }
        ide_core::launch::Answer::Nothing => (None, None, None),
    };

    // Who this window is and which desk it can reach, said once at the start. A notification the
    // desk takes and never shows is otherwise a mystery: the id it answers with says a daemon heard,
    // and only the address says whether that daemon is the one drawing the screen in front of the
    // person. When the two disagree, this line is where the disagreement is legible.
    tracing::info!(
        project = ?project,
        how = ?how,
        file = ?args.file,
        uid = %std::env::var("UID").unwrap_or_default(),
        user = %std::env::var("USER").unwrap_or_default(),
        bus = %std::env::var("DBUS_SESSION_BUS_ADDRESS").unwrap_or_default(),
        display = %std::env::var("DISPLAY").unwrap_or_default(),
        wayland = %std::env::var("WAYLAND_DISPLAY").unwrap_or_default(),
        "starting andy-ide"
    );

    let options = options(&config);

    eframe::run_native(
        "Andy IDE",
        options,
        Box::new(move |_cc| {
            Ok(Box::new(app::App::new(
                project.clone(),
                args.file.clone(),
                lock,
            )))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::{Args, options};
    use std::path::PathBuf;

    #[test]
    fn the_window_carries_the_application_icon() {
        // A window with no icon of its own is a grey square in the task bar, and nothing says so:
        // the picture is what the task bar draws, not something this program can look at.
        let icon = super::load_icon();
        assert_eq!(
            (icon.width, icon.height),
            (512, 512),
            "the icon is not the 512 square of assets/andy-ide.png"
        );
        assert_eq!(
            icon.rgba.len(),
            512 * 512 * 4,
            "the icon's pixels and its size disagree"
        );
        // And it is a picture rather than a transparent square: the middle of the mark is drawn.
        let middle = (256 * 512 + 256) * 4;
        assert!(
            icon.rgba[middle + 3] > 0,
            "the middle of the icon is transparent"
        );
    }

    #[test]
    fn the_window_uses_the_application_title_bar() {
        let viewport = options(&ide_core::Config::default()).viewport;
        if cfg!(target_os = "macos") {
            assert_eq!(viewport.titlebar_shown, Some(false));
            assert_eq!(viewport.title_shown, Some(false));
            assert_eq!(viewport.fullsize_content_view, Some(true));
        } else {
            assert_eq!(
                viewport.decorations,
                Some(false),
                "the desktop still draws a title bar over the application's menu row"
            );
        }
    }

    #[test]
    fn the_window_opens_the_way_it_was_left() {
        let mut config = ide_core::Config::default();
        assert_eq!(
            options(&config).viewport.maximized,
            Some(false),
            "a fresh install opens in a window"
        );

        config.window_maximized = true;
        assert_eq!(
            options(&config).viewport.maximized,
            Some(true),
            "the window was left maximized and the backend was not told"
        );
    }

    #[test]
    fn the_command_line_answers_what_and_which() {
        // The two flags a release is asked for: a package script reads `--version`, a person reads
        // `--help`, and neither may need a display.
        let version = Args::parse(["--version"].iter().map(|s| s.to_string()));
        assert!(version.version && !version.help);

        let help = Args::parse(["-h"].iter().map(|s| s.to_string()));
        assert!(help.help && !help.version);

        assert!(
            super::HELP.contains("--project") && super::HELP.contains("--file"),
            "the help text does not name the flags it has"
        );
        let line = super::version_line();
        assert!(
            line.starts_with("andy-ide ") && line.contains(env!("CARGO_PKG_VERSION")),
            "the version line does not carry the version: {line}"
        );
        assert!(
            line.contains('(') && line.ends_with(')'),
            "the version line does not carry the commit: {line}"
        );
    }

    #[test]
    fn parses_project_and_file() {
        let args = Args::parse(
            ["--project", "/tmp/p", "--file", "/tmp/p/a.rs"]
                .iter()
                .map(|s| s.to_string()),
        );
        assert_eq!(args.project, Some(PathBuf::from("/tmp/p")));
        assert_eq!(args.file, Some(PathBuf::from("/tmp/p/a.rs")));
    }

    #[test]
    fn ignores_unknown_arguments() {
        let args = Args::parse(["--verbose".to_string()]);
        assert!(args.project.is_none());
        assert!(args.file.is_none());
    }
}
