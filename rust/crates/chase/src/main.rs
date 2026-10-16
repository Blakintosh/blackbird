//! `chase`: see and drive a running Titanium app. See docs/rust/chase.md.
//!
//! ```text
//! chase launch story:button/kinds [--theme slate]
//! chase tree
//! chase shot ['#id'] [--out path.png]
//! chase click 'role:button "Build"'
//! chase key ctrl-b
//! chase type zm_castle
//! chase set theme light
//! chase wait
//! chase scroll ['#id'] [--by 600]
//! chase perf ['#id'] [--steps 240] [--delta 120]
//! chase hover 'role:button "Edit"'
//! chase drag '#split-reach-above' 0 60
//! chase pointer
//! chase query '#scrollbar'
//! chase run rust/scenarios/menus.chase
//! chase quit
//! ```

mod diff;
mod scenario;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, bail};
use chase::protocol::{Request, Response, Session, sessions_dir};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut out = std::io::stdout().lock();
    match run(&args) {
        Ok(text) => {
            writeln!(out, "{text}").ok();
            ExitCode::SUCCESS
        }
        Err(error) => {
            writeln!(std::io::stderr(), "chase: {error:#}").ok();
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> anyhow::Result<String> {
    let verb = args.first().map(String::as_str).unwrap_or("help");
    let rest = &args[args.len().min(1)..];
    let flag = |name: &str| rest.iter().position(|a| a == name).and_then(|i| rest.get(i + 1)).cloned();
    let positional: Vec<&String> = {
        let mut skip = false;
        rest.iter()
            .filter(|a| {
                if skip {
                    skip = false;
                    return false;
                }
                if a.starts_with("--") {
                    skip = true;
                    return false;
                }
                true
            })
            .collect()
    };
    let first = || positional.first().map(|s| s.to_string());

    match verb {
        "launch" => launch(&first().ok_or_else(|| anyhow!("launch what? e.g. story:button/kinds"))?, flag("--theme")),
        "tree" => send(Request::Tree),
        "shot" => {
            let out = flag("--out").unwrap_or_else(|| default_shot_path(first().as_deref()));
            send(Request::Shot { selector: first(), out })
        }
        "click" => send(Request::Click { selector: first().ok_or_else(|| anyhow!("click what?"))?, right: false }),
        "right" => send(Request::Click { selector: first().ok_or_else(|| anyhow!("right-click what?"))?, right: true }),
        "hover" => send(Request::Hover { selector: first().ok_or_else(|| anyhow!("hover over what?"))? }),
        "drag" => match positional.as_slice() {
            [from, dx, dy] => send(Request::Drag { from: from.to_string(), by: [dx.parse().context("dx")?, dy.parse().context("dy")?] }),
            _ => bail!("usage: chase drag <selector|x,y> <dx> <dy>"),
        },
        "key" => send(Request::Key { keys: positional.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ") }),
        "type" => send(Request::Type { text: positional.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ") }),
        "set" => match positional.as_slice() {
            [key, value] => send(Request::Set { key: key.to_string(), value: value.to_string() }),
            _ => bail!("usage: chase set <theme|story> <value>"),
        },
        "wait" => send(Request::Wait),
        "scroll" => {
            let delta = flag("--by").map(|s| s.parse()).transpose().context("--by")?.unwrap_or(600.0);
            send(Request::Scroll { selector: first(), delta })
        }
        "perf" => {
            let steps = flag("--steps").map(|s| s.parse()).transpose().context("--steps")?.unwrap_or(240);
            let delta = flag("--delta").map(|s| s.parse()).transpose().context("--delta")?.unwrap_or(120.0);
            send(Request::Perf { selector: first(), steps, delta, keys: flag("--keys") })
        }
        "pointer" => send(Request::Pointer),
        "query" => send(Request::Query { selector: first().ok_or_else(|| anyhow!("query what?"))? }),
        "quit" => send(Request::Quit),
        "run" => {
            let shots = flag("--shots").map(|d| std::env::current_dir().map(|cwd| cwd.join(d))).transpose()?;
            scenario::run(&positional.iter().map(|s| s.to_string()).collect::<Vec<_>>(), shots.as_deref(), &send)
        }
        "diff" => match positional.as_slice() {
            [baseline, actual] => diff::run(baseline.as_ref(), actual.as_ref(), flag("--out").as_deref().map(std::path::Path::new)),
            _ => bail!("usage: chase diff <baseline-dir> <actual-dir> [--out dir]"),
        },
        _ => Ok("usage: chase launch|tree|shot|click|right|hover|drag|key|type|set|wait|scroll|perf|pointer|query|run|diff|quit (see docs/rust/chase.md)".into()),
    }
}

fn default_shot_path(selector: Option<&str>) -> String {
    let name = selector
        .map(|s| s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>())
        .map(|s| s.trim_matches('-').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "window".into());
    format!("target/chase/shots/{name}.png")
}

/// Starts a target with the probe attached and waits for its first frame.
fn launch(target: &str, theme: Option<String>) -> anyhow::Result<String> {
    let exe_dir = std::env::current_exe()?.parent().map(PathBuf::from).context("locating chase")?;
    let mut command = if let Some(story) = target.strip_prefix("story:") {
        let mut c = std::process::Command::new(exe_dir.join(exe("titanium-story")));
        c.args(["--story", story]);
        c
    } else if target == "app" {
        std::process::Command::new(exe_dir.join(exe("modlauncher")))
    } else {
        bail!("unknown target {target}; try app or story:<name>");
    };
    if let Some(theme) = &theme {
        command.args(["--theme", theme]);
    }
    let started = Instant::now();
    let spawned_at = std::time::SystemTime::now();
    // The app outlives this command, so it mustn't hold this command's pipes: a caller capturing chase's output
    // (`out=$(chase launch …)`) would otherwise wait for the app to exit.
    command.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    winx::processes::keep_std_handles_private();
    let child = command.spawn().with_context(|| format!("starting {target}"))?;
    let session_file = sessions_dir().join(format!("{}.json", child.id()));
    // Windows reuses process ids, so a file left by an earlier session with the same id doesn't count: only one
    // written after this launch does.
    let fresh = |path: &std::path::Path| {
        std::fs::metadata(path).and_then(|m| m.modified()).is_ok_and(|written| written >= spawned_at - Duration::from_secs(1))
    };
    while !fresh(&session_file) {
        if started.elapsed() > Duration::from_secs(20) {
            bail!("{target} started but its probe never announced itself");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let session: Session = serde_json::from_slice(&std::fs::read(&session_file)?)?;
    std::fs::write(sessions_dir().join("current"), session.pid.to_string())?;
    request(&session, &Request::Wait)?;
    Ok(format!(
        "session {} · {target} · {} · first frame {} ms",
        session.pid,
        theme.as_deref().unwrap_or("graphite"),
        started.elapsed().as_millis()
    ))
}

fn exe(name: &str) -> String {
    if cfg!(windows) { format!("{name}.exe") } else { name.to_string() }
}

/// Sends to the session `chase launch` started last.
fn send(req: Request) -> anyhow::Result<String> {
    let dir = sessions_dir();
    let pid = std::fs::read_to_string(dir.join("current")).context("no chase session; run `chase launch` first")?;
    let bytes = std::fs::read(dir.join(format!("{}.json", pid.trim())))
        .context("the last launched session is gone; run `chase launch` again")?;
    let session: Session = serde_json::from_slice(&bytes)?;
    request(&session, &req).map_err(|error| match error.downcast_ref::<std::io::Error>() {
        Some(_) => anyhow!("session {} isn't answering (closed?); run `chase launch` again", session.pid),
        None => error,
    })
}

fn request(session: &Session, req: &Request) -> anyhow::Result<String> {
    let mut stream = TcpStream::connect(("127.0.0.1", session.port))?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    writeln!(stream, "{}", serde_json::to_string(req)?)?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    match serde_json::from_str::<Response>(&line).context("reading the probe's reply")? {
        Response::Ok { text } => Ok(text),
        Response::Err { message } => Err(anyhow!(message)),
    }
}
