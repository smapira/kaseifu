//! issue #23: the Discovery scope reaches `watch` and the user configuration.
//!
//! Two different things are pinned here, and they are easy to confuse:
//!
//! * **what is watched** - exactly the `--path` directories, unchanged;
//! * **where the search looks** - `--roots`, else `[discovery] roots`, else the
//!   home directory.
//!
//! Every child process runs with an isolated `HOME` and temporary directories,
//! and `mdfind` / `mdls` are injected through `PATH`, so nothing here reads or
//! writes the developer's home, index or configuration.

use std::path::{Path, PathBuf};
use std::process::{Child, Command as ProcessCommand, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

fn temp_dir(name: &str) -> PathBuf {
    let mut dir = std::env::temp_dir();
    dir.push(format!("kaseifu-v135-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp directory");
    dir
}

fn executable(path: &Path) {
    std::fs::set_permissions(
        path,
        <std::fs::Permissions as std::os::unix::fs::PermissionsExt>::from_mode(0o755),
    )
    .expect("executable bit");
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Run the binary once with an isolated HOME and no key or network.
fn run(home: &Path, args: &[&str]) -> Output {
    let mut child = ProcessCommand::new(env!("CARGO_BIN_EXE_kaseifu"))
        .args(args)
        .current_dir(home)
        .env("HOME", home)
        .env("KASEIFU_KEY_SOURCE", "env")
        .env("KASEIFU_NO_COMPLETION_UPDATE", "1")
        .env("NO_COLOR", "1")
        .env_remove("JEV_API_KEY")
        .env_remove("JEV_API_URL")
        .env_remove("JEV_API_BASE_URL")
        .env_remove("JEV_MODEL")
        .env_remove("KASEIFU_DEBUG")
        .env_remove("KASEIFU_COMPLETION_DIR")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("kaseifu spawns");
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        match child.try_wait().expect("try_wait") {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let output = child.wait_with_output().expect("collect output");
                panic!(
                    "kaseifu {args:?} exceeded its deadline: {}{}",
                    stdout_of(&output),
                    stderr_of(&output)
                );
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    child.wait_with_output().expect("collect output")
}

/// One watched run: isolated HOME, fake `mdfind`/`mdls`, temporary trees.
struct WatchFixture {
    root: PathBuf,
    home: PathBuf,
    watched: PathBuf,
    fake_bin: PathBuf,
    search_log: PathBuf,
}

impl WatchFixture {
    fn new(name: &str) -> Self {
        let root = temp_dir(name);
        let home = root.join("home");
        let watched = root.join("watched");
        let fake_bin = root.join("bin");
        for folder in [&home, &watched, &fake_bin] {
            std::fs::create_dir_all(folder).expect("fixture folder");
        }
        let search_log = root.join("mdfind.log");
        let fixture = Self {
            root,
            home,
            watched,
            fake_bin,
            search_log,
        };
        fixture.write_fake_mdfind();
        fixture.write_fake_mdls();
        fixture
    }

    /// `mdfind` records its own argument vector and never reads an index.
    fn write_fake_mdfind(&self) {
        let log = self.search_log.display();
        let script = format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{log}'\nexit 0\n");
        let path = self.fake_bin.join("mdfind");
        std::fs::write(&path, script).expect("fake mdfind");
        executable(&path);
    }

    /// `mdls` prints nothing: Observe tolerates missing metadata, and the real
    /// index must stay out of the test.
    fn write_fake_mdls(&self) {
        let path = self.fake_bin.join("mdls");
        std::fs::write(&path, "#!/bin/sh\nexit 0\n").expect("fake mdls");
        executable(&path);
    }

    fn config_path(&self) -> PathBuf {
        self.home
            .join("Library")
            .join("Application Support")
            .join("kaseifu")
            .join("config.toml")
    }

    /// Write the user TOML file (creating its directory).
    fn write_config(&self, body: &str) {
        let path = self.config_path();
        std::fs::create_dir_all(path.parent().expect("config parent")).expect("config dir");
        std::fs::write(&path, body).expect("config file");
    }

    /// A directory that exists only to be named as a search scope.
    fn scope_dir(&self, name: &str) -> PathBuf {
        let dir = self.root.join(name);
        std::fs::create_dir_all(&dir).expect("scope dir");
        dir
    }

    fn spawn_watch(&self, extra_args: &[&str]) -> Running {
        let path = format!(
            "{}:{}",
            self.fake_bin.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut command = ProcessCommand::new(env!("CARGO_BIN_EXE_kaseifu"));
        command
            .args(["watch", "--path", self.watched.to_str().expect("utf-8")])
            .args(extra_args)
            .current_dir(&self.root)
            .env("HOME", &self.home)
            .env("PATH", path)
            .env("KASEIFU_KEY_SOURCE", "env")
            .env("JEV_API_KEY", "test-key-not-a-secret-0123456789")
            .env("JEV_API_URL", "http://127.0.0.1:9")
            .env("KASEIFU_NO_COMPLETION_UPDATE", "1")
            .env("NO_COLOR", "1")
            .env_remove("JEV_API_BASE_URL")
            .env_remove("JEV_MODEL")
            .env_remove("KASEIFU_DEBUG")
            .env_remove("KASEIFU_COMPLETION_DIR")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().expect("watch spawns");
        let stdout = child.stdout.take().expect("piped stdout");
        let lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&lines);
        std::thread::spawn(move || {
            let mut reader = std::io::BufReader::new(stdout);
            let mut line = String::new();
            while std::io::BufRead::read_line(&mut reader, &mut line).unwrap_or(0) > 0 {
                sink.lock()
                    .expect("lines")
                    .push(line.trim_end().to_string());
                line.clear();
            }
        });
        Running {
            child,
            lines,
            search_log: self.search_log.clone(),
            watched: self.watched.clone(),
        }
    }
}

/// A running `watch` child plus the collected lines of its stdout.
struct Running {
    child: Child,
    lines: Arc<Mutex<Vec<String>>>,
    search_log: PathBuf,
    watched: PathBuf,
}

impl Running {
    /// Wait until the loop reports a detected file in the watched tree.
    ///
    /// A new file is created every two seconds until one is reported: the
    /// FSEvents stream needs a moment after the start banner, and an event
    /// that arrives before then would otherwise be lost. Each file keeps its
    /// own fingerprint, so creating the next one never resets the stability
    /// gate of the previous one; the debounce (500 ms) plus stability (1 s)
    /// gates make one detection take about two seconds.
    fn wait_for_detection(&self) -> String {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut created: usize = 0;
        let mut last_created: Option<Instant> = None;
        loop {
            if let Some(line) = self
                .lines()
                .into_iter()
                .find(|line| line.starts_with("detected"))
            {
                return line;
            }
            if last_created.is_none_or(|at| at.elapsed() >= Duration::from_secs(2)) {
                let path = self.watched.join(format!("note-{created}.txt"));
                std::fs::write(&path, "hello").expect("watched file");
                created += 1;
                last_created = Some(Instant::now());
            }
            assert!(
                Instant::now() < deadline,
                "watch never reported a detected file: {:?}",
                self.lines()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The `mdfind` argument vectors the run produced.
    ///
    /// The `detected` line is printed before the pipeline runs, so the search
    /// log is polled until the first call landed.
    fn search_calls(&self) -> String {
        let deadline = Instant::now() + Duration::from_secs(25);
        loop {
            let calls = std::fs::read_to_string(&self.search_log).unwrap_or_default();
            if calls.contains("-onlyin") {
                return calls;
            }
            assert!(
                Instant::now() < deadline,
                "no scoped search ran: {calls:?} / {:?}",
                self.lines()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn lines(&self) -> Vec<String> {
        self.lines.lock().expect("lines").clone()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Give the reader one moment to drain what the child printed before it
        // was killed, so `lines()` never loses the line the test waited for.
        std::thread::sleep(Duration::from_millis(100));
    }
}

// ---------------------------------------------------------------------------
// Precedence: `--roots` > `[discovery] roots` > the home directory
// ---------------------------------------------------------------------------

#[test]
fn v135_the_scope_precedence_is_cli_then_config_then_home() {
    let cli = vec![PathBuf::from("/scope/cli")];
    let configured = vec![PathBuf::from("/scope/config")];
    let home = || vec![PathBuf::from("/scope/home")];

    assert_eq!(
        kaseifu::discovery::resolve_scope_with(&cli, &configured, home),
        cli,
        "a scope named on the command line wins"
    );
    assert_eq!(
        kaseifu::discovery::resolve_scope_with(&[], &configured, home),
        configured,
        "the configured scope is next"
    );
    assert_eq!(
        kaseifu::discovery::resolve_scope_with(&[], &[], home),
        home(),
        "and nothing named means the home directory, exactly as before"
    );
}

#[test]
fn v135_only_the_named_directories_are_searched() {
    // An external volume or a shared folder is never picked up implicitly: the
    // scope is the list, not the list plus whatever else is mounted.
    let configured = vec![PathBuf::from("/Volumes/Archive")];
    let scope = kaseifu::discovery::resolve_scope_with(&[], &configured, Vec::new);
    assert_eq!(scope, configured);
    assert!(
        !scope.contains(&PathBuf::from("/Volumes/Other")),
        "nothing is added to the scope: {scope:?}"
    );
}

// ---------------------------------------------------------------------------
// The configuration key
// ---------------------------------------------------------------------------

#[test]
fn v135_the_discovery_section_is_read_and_validated() {
    let parsed = kaseifu::config::parse_toml(
        "[discovery]\nroots = [\"/Volumes/Archive\", \"/Users/shared\"]\n",
    )
    .expect("the [discovery] section parses");
    assert_eq!(
        parsed.discovery.roots,
        vec![
            PathBuf::from("/Volumes/Archive"),
            PathBuf::from("/Users/shared")
        ]
    );
    kaseifu::config::validate(&parsed).expect("absolute roots are valid");

    let relative = kaseifu::config::parse_toml("[discovery]\nroots = [\"Photos\"]\n")
        .expect("the section parses so the value can be named");
    let error = kaseifu::config::validate(&relative).expect_err("a relative root is refused");
    assert!(
        error.to_string().contains("invalid discovery.roots"),
        "{error}"
    );
}

#[test]
fn v135_an_unknown_key_inside_the_section_is_still_rejected() {
    let error = kaseifu::config::parse_toml("[discovery]\nscoep = []\n")
        .expect_err("a typo stays an error");
    assert!(
        error.to_string().contains("parse configuration TOML"),
        "{error}"
    );
}

#[test]
fn v135_a_configuration_without_the_section_keeps_the_default() {
    // Every user file written before the key existed must still load, and it
    // must mean "no configured scope" rather than an error.
    let parsed = kaseifu::config::parse_toml("[operations]\ndry_run = true\n")
        .expect("an existing user file keeps loading");
    assert!(parsed.discovery.roots.is_empty());
}

#[test]
fn v135_config_set_writes_and_show_reports_the_roots() {
    let dir = temp_dir("config-set");
    let home = dir.join("home");
    std::fs::create_dir_all(&home).expect("home");

    let output = run(
        &home,
        &[
            "config",
            "set",
            "discovery.roots",
            "/Volumes/Archive, /Users/shared",
        ],
    );
    assert!(output.status.success(), "{}", stderr_of(&output));

    let shown = run(&home, &["--format", "json", "config", "show"]);
    assert!(shown.status.success(), "{}", stderr_of(&shown));
    let json: serde_json::Value =
        serde_json::from_str(stdout_of(&shown).trim()).expect("config show JSON");
    assert_eq!(
        json["discovery"]["roots"],
        serde_json::json!(["/Volumes/Archive", "/Users/shared"]),
        "a comma-separated value becomes a list"
    );

    let text = run(&home, &["config", "show"]);
    assert!(text.status.success(), "{}", stderr_of(&text));
    assert!(
        stdout_of(&text).contains("roots = /Volumes/Archive, /Users/shared"),
        "{}",
        stdout_of(&text)
    );

    // A relative root is refused: it would mean a different directory for
    // every shell the next command happens to run in.
    let refused = run(&home, &["config", "set", "discovery.roots", "Photos"]);
    assert!(!refused.status.success(), "a relative root is refused");
    assert!(
        stderr_of(&refused).contains("invalid discovery.roots"),
        "{}",
        stderr_of(&refused)
    );

    // An empty value clears the setting; the default is stated, not shown as
    // an empty list that could look broken.
    let cleared = run(&home, &["config", "set", "discovery.roots", ""]);
    assert!(cleared.status.success(), "{}", stderr_of(&cleared));
    let shown = run(&home, &["--format", "json", "config", "show"]);
    let json: serde_json::Value =
        serde_json::from_str(stdout_of(&shown).trim()).expect("config show JSON");
    assert_eq!(json["discovery"]["roots"], serde_json::json!([]));
}

// ---------------------------------------------------------------------------
// `watch`: the scope reaches the search, and the watched paths do not change
// ---------------------------------------------------------------------------

#[test]
fn v135_watch_searches_the_home_when_nothing_is_named() {
    let fixture = WatchFixture::new("default");
    let running = fixture.spawn_watch(&[]);
    let detected = running.wait_for_detection();
    assert!(
        detected.contains("note-"),
        "the watched file was reported: {detected}"
    );

    let calls = running.search_calls();
    let home = fixture.home.display().to_string();
    assert!(
        calls.contains(&format!("-onlyin {home}")),
        "the default scope is the home directory: {calls}"
    );
}

#[test]
fn v135_watch_searches_the_configured_roots() {
    let fixture = WatchFixture::new("configured");
    let archive = fixture.scope_dir("archive");
    fixture.write_config(&format!(
        "[discovery]\nroots = [\"{}\"]\n",
        archive.display()
    ));
    // A file in the scope but outside every watched tree must not be processed:
    // the scope decides where the search looks, not what is watched.
    std::fs::write(archive.join("decoy.txt"), "hello").expect("scope decoy");

    let running = fixture.spawn_watch(&[]);
    running.wait_for_detection();

    let calls = running.search_calls();
    assert!(
        calls.contains(&format!("-onlyin {}", archive.display())),
        "the configured root is the scope: {calls}"
    );
    let home = fixture.home.display().to_string();
    assert!(
        !calls.contains(&format!("-onlyin {home}")),
        "the home is not searched when a scope is configured: {calls}"
    );
    let lines = running.lines();
    assert!(
        !lines.iter().any(|line| line.contains("decoy.txt")),
        "only --path directories are watched: {lines:?}"
    );
}

#[test]
fn v135_watch_prefers_the_cli_roots_over_the_configuration() {
    let fixture = WatchFixture::new("cli-wins");
    let archive = fixture.scope_dir("archive");
    let named = fixture.scope_dir("named");
    fixture.write_config(&format!(
        "[discovery]\nroots = [\"{}\"]\n",
        archive.display()
    ));

    let running = fixture.spawn_watch(&["--roots", named.to_str().expect("utf-8")]);
    running.wait_for_detection();

    let calls = running.search_calls();
    assert!(
        calls.contains(&format!("-onlyin {}", named.display())),
        "the command line wins: {calls}"
    );
    assert!(
        !calls.contains(&format!("-onlyin {}", archive.display())),
        "the configured root is not searched as well: {calls}"
    );
}
