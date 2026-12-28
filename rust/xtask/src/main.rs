//! Workspace tasks. `cargo xtask check` is the one command to run before a commit; docs/rust/rules.md says what each
//! step proves.

mod fixture;
mod layers;

use std::ffi::OsStr;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use anyhow::{Context, bail};

/// One check: its name, and what runs it. Cheap ones first, so a slip shows before anything is built.
type Step = (&'static str, fn(&Path) -> anyhow::Result<()>);

/// The step that opens real windows. CI has no desktop with a GPU, so `check --no-windows` leaves it out.
const WINDOWS: &str = "scenarios";

const STEPS: &[Step] = &[
    ("fmt", |root| run(cargo(root).args(["fmt", "--all", "--check"]))),
    ("copy", |root| titanium_lint(root, &["lint"])),
    ("tiers", |root| titanium_lint(root, &["gen-clippy", "--check"])),
    ("layers", layers::check),
    ("deny", deny),
    ("clippy", |root| {
        // With the harness's feature, so CI compiles that too.
        run(cargo(root).args([
            "clippy",
            "-q",
            "--workspace",
            "--all-targets",
            "--features",
            "blackbird/chase",
            "--keep-going",
            "--",
            "-D",
            "warnings",
        ]))
    }),
    ("lints-fire", lints_fire),
    ("test", |root| run(cargo(root).args(["test", "-q", "--workspace", "--all-targets"]))),
    (WINDOWS, scenarios),
];

/// Every rule the app-tier fixture breaks, as clippy names it.
const APP_TIER_EXPECTED: &[&str] = &[
    "disallowed method `gpui::div`",
    "disallowed method `gpui::rgb`",
    "disallowed method `gpui::Styled::bg`",
    "disallowed method `gpui::Styled::p_4`",
    "disallowed type `gpui::Div`",
    "disallowed method `std::thread::sleep`",
    "disallowed method `std::fs::read`",
];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.split_first() {
        Some((task, names)) if task == "check" => match pick(names) {
            Ok(steps) => check(&steps),
            Err(error) => fail(&format!("{error:#}")),
        },
        Some((task, folders)) if task == "fixture" => match fake_install(folders) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => fail(&format!("{error:#}")),
        },
        _ => fail(&format!(
            "usage: cargo xtask check [--no-windows | step…]\n       cargo xtask fixture <write-to> [run-from]\nsteps: {}",
            names()
        )),
    }
}

/// Writes the fake install, once its tools are built. Its folders are Chase's, so nothing else is overwritten.
fn fake_install(folders: &[String]) -> anyhow::Result<()> {
    let to = Path::new(folders.first().context("cargo xtask fixture <write-to> [run-from]")?);
    run(cargo(&root()?).args(["build", "-q", "-p", "xtask", "--bin", "fake-tool"]))?;
    let tool = std::env::current_exe()?.with_file_name(format!("fake-tool{}", std::env::consts::EXE_SUFFIX));
    fixture::write(&tool, to, folders.get(1).map_or(to, Path::new))
}

fn names() -> String {
    STEPS.iter().map(|(name, _)| *name).collect::<Vec<_>>().join(", ")
}

/// The steps named, or all of them.
fn pick(wanted: &[String]) -> anyhow::Result<Vec<Step>> {
    if wanted == ["--no-windows"] {
        return Ok(STEPS.iter().filter(|(name, _)| *name != WINDOWS).copied().collect());
    }
    if let Some(unknown) = wanted.iter().find(|w| STEPS.iter().all(|(name, _)| name != w)) {
        bail!("there is no step `{unknown}`. Steps: {}", names());
    }
    Ok(STEPS.iter().filter(|(name, _)| wanted.is_empty() || wanted.iter().any(|w| w == name)).copied().collect())
}

/// Runs every step, even after one fails, so one run shows everything there is to fix.
fn check(steps: &[Step]) -> ExitCode {
    let root = match root() {
        Ok(root) => root,
        Err(error) => return fail(&format!("{error:#}")),
    };
    let mut failed = Vec::new();
    for (name, step) in steps {
        let start = Instant::now();
        let result = step(&root);
        let took = start.elapsed().as_secs_f32();
        match result {
            Ok(()) => say(&format!("ok    {name} ({took:.1} s)")),
            Err(error) => {
                say(&format!("FAIL  {name} ({took:.1} s): {error:#}"));
                failed.push(*name);
            }
        }
    }
    if failed.is_empty() { ExitCode::SUCCESS } else { fail(&format!("failed: {}", failed.join(", "))) }
}

fn say(text: &str) {
    writeln!(std::io::stdout(), "{text}").ok();
}

fn fail(text: &str) -> ExitCode {
    say(text);
    ExitCode::FAILURE
}

/// The workspace `cargo xtask` was called in. Asked for now and not compiled in: checkouts that share a build folder
/// share this binary, and it would go on checking the one that built it.
fn root() -> anyhow::Result<PathBuf> {
    let own = std::env::var_os("CARGO_MANIFEST_DIR").context("run this with `cargo xtask`")?;
    Path::new(&own).parent().map(Path::to_path_buf).context("xtask has no workspace around it")
}

fn cargo(root: &Path) -> Command {
    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.current_dir(root);
    cargo
}

fn run(command: &mut Command) -> anyhow::Result<()> {
    let status = command.status().with_context(|| format!("couldn't start {}", name(command.get_program())))?;
    if !status.success() {
        bail!("{} ended with {status}", name(command.get_program()));
    }
    Ok(())
}

fn name(program: &OsStr) -> String {
    Path::new(program).file_stem().unwrap_or(program).to_string_lossy().into_owned()
}

/// The kit's own lints, at the kit revision this workspace pins.
fn titanium_lint(root: &Path, args: &[&str]) -> anyhow::Result<()> {
    let mut all = vec!["--root".to_string(), root.display().to_string()];
    all.extend(args.iter().map(ToString::to_string));
    if titanium_lint::run(all) != ExitCode::SUCCESS {
        bail!("see above");
    }
    Ok(())
}

fn deny(root: &Path) -> anyhow::Result<()> {
    if !cargo(root).args(["deny", "--version"]).output().is_ok_and(|out| out.status.success()) {
        if std::env::var_os("CI").is_some() {
            bail!("cargo-deny isn't installed, or doesn't run");
        }
        say("      SKIPPED: cargo-deny isn't installed. CI checks this one");
        return Ok(());
    }
    run(cargo(root).args(["deny", "check"]))
}

/// The app-tier clippy rules still fire. A GPUI bump that renames a method would otherwise switch its rule off quietly.
fn lints_fire(root: &Path) -> anyhow::Result<()> {
    let fixture = root.join("lint-fixtures/app-tier");
    // The workspace's own lockfile, so the fixture gets the GPUI that is already built.
    std::fs::copy(root.join("Cargo.lock"), fixture.join("Cargo.lock")).context("copying Cargo.lock")?;
    let output = cargo(root)
        .args(["clippy", "--quiet", "--manifest-path"])
        .arg(fixture.join("Cargo.toml"))
        .output()
        .context("running clippy on the fixture")?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let missing: Vec<&str> = APP_TIER_EXPECTED.iter().copied().filter(|rule| !stderr.contains(rule)).collect();
    if !missing.is_empty() {
        bail!("these rules didn't fire on the fixture:\n  {}\n\nclippy said:\n{stderr}", missing.join("\n  "));
    }
    Ok(())
}

/// The real app against the fake install, driven through its real input path. It opens windows.
fn scenarios(root: &Path) -> anyhow::Result<()> {
    run(cargo(root).args(["build", "-q", "-p", "blackbird", "-p", "chase", "--features", "blackbird/chase"]))?;
    run(Command::new(root.join("target/debug/chase")).args(["check", "--built"]).current_dir(root))
}
