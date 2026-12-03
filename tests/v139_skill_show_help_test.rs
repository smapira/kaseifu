//! Issue #58: the embedded agent skill is reachable from CLI help.
//!
//! `kaseifu -h`, `--help`, `help` and `skill --help` name
//! `kaseifu skill show`; the command prints the same bytes that
//! `skill install --write` places, and neither help nor `show` writes anything.
//! The no-write checks run with the completion refresh enabled, and a control
//! command proves the sandbox can observe a write.

use std::path::{Path, PathBuf};
use std::process::{Command as ProcessCommand, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Every sandbox gets its own directory: the test binary runs its tests in
/// parallel, and the sandboxes are removed when their test ends.
static RUN_SEQUENCE: AtomicUsize = AtomicUsize::new(0);

/// The canonical skill file this binary embeds and `skill install` places.
fn canonical_skill() -> Vec<u8> {
    std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/skill/kaseifu/SKILL.md"))
        .expect("the canonical skill file")
}

/// The repository's distributed copy of the same file.
fn distributed_skill() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(".github/skills/kaseifu/SKILL.md")
}

fn stdout_bytes(output: &Output) -> Vec<u8> {
    output.stdout.clone()
}

fn stdout_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Spawn one command with stdin closed and collect it inside a deadline.
fn wait_for(mut command: ProcessCommand) -> Output {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("kaseifu spawns");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match child.try_wait().expect("try_wait") {
            Some(_) => break,
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                panic!("kaseifu exceeded the deadline");
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    child.wait_with_output().expect("collect output")
}

/// One temp sandbox: a working directory plus an isolated HOME, deleted when
/// the test ends.
struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    fn new(name: &str) -> Self {
        let unique = RUN_SEQUENCE.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "kaseifu-skill-help-{name}-{}-{unique}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("home")).expect("sandbox");
        Self { dir }
    }

    fn work(&self) -> PathBuf {
        self.dir.join("work")
    }

    fn home(&self) -> PathBuf {
        self.dir.join("home")
    }

    fn completion_script(&self) -> PathBuf {
        self.dir.join("completions/_kaseifu")
    }

    /// Run kaseifu with the completion upkeep disabled: the default shape of an
    /// ordinary test run.
    fn run(&self, args: &[&str]) -> Output {
        self.command(true, args)
    }

    /// Run kaseifu with the completion upkeep *enabled*, pointed at a directory
    /// inside the sandbox, to observe what a command writes on its own.
    fn run_with_refresh(&self, args: &[&str]) -> Output {
        self.command(false, args)
    }

    fn command(&self, disable_refresh: bool, args: &[&str]) -> Output {
        std::fs::create_dir_all(self.work()).expect("working directory");
        std::fs::create_dir_all(self.dir.join("completions")).expect("completion directory");
        let mut command = ProcessCommand::new(env!("CARGO_BIN_EXE_kaseifu"));
        command
            .current_dir(self.work())
            .env("HOME", self.home())
            .env("KASEIFU_KEY_SOURCE", "env")
            .env("KASEIFU_COMPLETION_DIR", self.dir.join("completions"))
            .env_remove("JEV_API_KEY")
            .args(args);
        if disable_refresh {
            command.env("KASEIFU_NO_COMPLETION_UPDATE", "1");
        } else {
            command.env_remove("KASEIFU_NO_COMPLETION_UPDATE");
        }
        wait_for(command)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// True when the directory holds no entry at all (the HOME and work trees are
/// the places a stray write would appear first).
fn is_empty(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .expect("directory listing")
        .next()
        .is_none()
}

// ---------------------------------------------------------------------------
// Help names the skill file and the way to read it
// ---------------------------------------------------------------------------

#[test]
fn v139_top_level_help_names_show_and_the_install_path() {
    let sandbox = Sandbox::new("top-help");
    for args in [vec!["-h"], vec!["--help"], vec!["help"]] {
        let output = sandbox.run(&args);
        assert!(
            output.status.success(),
            "{args:?} must exit 0: {}",
            stderr_of(&output)
        );
        let text = stdout_of(&output);
        assert!(text.is_ascii(), "{args:?} must stay ASCII:\n{text}");
        for needle in [
            "Agent skill:",
            "another repository's agent reads to call kaseifu",
            "`kaseifu skill show`",
            "print it (writes nothing)",
            "`kaseifu skill install --to <DIR> --write`",
            "`.github/skills/kaseifu/SKILL.md`",
        ] {
            assert!(
                text.contains(needle),
                "{args:?} must name {needle}:\n{text}"
            );
        }
    }
}

#[test]
fn v139_skill_help_names_show_and_its_contract() {
    let sandbox = Sandbox::new("skill-help");
    for args in [vec!["skill", "--help"], vec!["help", "skill"]] {
        let output = sandbox.run(&args);
        assert!(
            output.status.success(),
            "{args:?} must exit 0: {}",
            stderr_of(&output)
        );
        let text = stdout_of(&output);
        assert!(text.is_ascii(), "{args:?} must stay ASCII:\n{text}");
        assert!(
            text.contains("show")
                && text.contains("Print the embedded skill file (writes nothing)"),
            "{args:?} must list show:\n{text}"
        );
        assert!(
            text.contains("install") && text.contains("check"),
            "{args:?} must keep the existing verbs:\n{text}"
        );
    }

    for args in [
        vec!["skill", "show", "--help"],
        vec!["help", "skill", "show"],
    ] {
        let output = sandbox.run(&args);
        assert!(
            output.status.success(),
            "{args:?} must exit 0: {}",
            stderr_of(&output)
        );
        let text = stdout_of(&output);
        assert!(
            text.contains("Print the embedded skill file (writes nothing)")
                && text.contains("exactly what `install --write` places")
                && text.contains("--format does not apply"),
            "{args:?} must state the show contract:\n{text}"
        );
    }
}

// ---------------------------------------------------------------------------
// show prints the same bytes install places
// ---------------------------------------------------------------------------

#[test]
fn v139_show_prints_the_canonical_skill_byte_for_byte() {
    let sandbox = Sandbox::new("show-bytes");
    let output = sandbox.run(&["skill", "show"]);
    assert!(output.status.success(), "{}", stderr_of(&output));
    assert!(stderr_of(&output).is_empty(), "{}", stderr_of(&output));

    let shown = stdout_bytes(&output);
    assert_eq!(
        shown,
        canonical_skill(),
        "show must print the canonical skill byte for byte"
    );
    assert_eq!(
        shown,
        std::fs::read(distributed_skill()).expect("the distributed copy"),
        "the repository copy is the same file"
    );
    assert!(
        is_empty(&sandbox.work()),
        "show must not create a file in the working directory"
    );
    assert!(is_empty(&sandbox.home()), "show must not write into HOME");
}

#[test]
fn v139_show_and_install_write_the_same_file() {
    let sandbox = Sandbox::new("show-install");
    let repo = sandbox.work().join("repo");
    std::fs::create_dir_all(&repo).expect("repo");

    let shown = sandbox.run(&["skill", "show"]);
    assert!(shown.status.success(), "{}", stderr_of(&shown));

    let installed = sandbox.run(&["skill", "install", "--to", "repo", "--write"]);
    assert!(installed.status.success(), "{}", stderr_of(&installed));

    let placed =
        std::fs::read(repo.join(".github/skills/kaseifu/SKILL.md")).expect("the installed copy");
    assert_eq!(
        placed,
        stdout_bytes(&shown),
        "install must place exactly what show prints"
    );
    assert_eq!(placed, canonical_skill());

    let checked = sandbox.run(&[
        "skill",
        "check",
        "--path",
        "repo/.github/skills/kaseifu/SKILL.md",
    ]);
    assert!(checked.status.success(), "{}", stderr_of(&checked));
    assert!(
        stdout_of(&checked).contains("status: match"),
        "{}",
        stdout_of(&checked)
    );
}

#[test]
fn v139_an_edited_copy_does_not_change_show() {
    let sandbox = Sandbox::new("show-edited");
    let copy = sandbox.work().join("repo/.github/skills/kaseifu/SKILL.md");
    std::fs::create_dir_all(copy.parent().expect("parent")).expect("repository");
    std::fs::write(&copy, b"edited by hand\n").expect("edited copy");

    let output = sandbox.run(&["skill", "show"]);
    assert!(output.status.success(), "{}", stderr_of(&output));
    assert_eq!(
        stdout_bytes(&output),
        canonical_skill(),
        "show must not read a repository copy"
    );
}

#[test]
fn v139_format_does_not_alter_the_shown_file() {
    let sandbox = Sandbox::new("show-format");
    let plain = sandbox.run(&["skill", "show"]);
    assert!(plain.status.success(), "{}", stderr_of(&plain));

    for format in ["json", "rich"] {
        let formatted = sandbox.run(&["--format", format, "skill", "show"]);
        assert!(formatted.status.success(), "{}", stderr_of(&formatted));
        assert_eq!(
            stdout_bytes(&formatted),
            stdout_bytes(&plain),
            "--format {format} must not wrap the file"
        );
    }
}

// ---------------------------------------------------------------------------
// Help and show write nothing
// ---------------------------------------------------------------------------

#[test]
fn v139_help_display_writes_nothing() {
    let sandbox = Sandbox::new("help-quiet");
    for args in [
        vec!["-h"],
        vec!["--help"],
        vec!["help"],
        vec!["skill", "--help"],
        vec!["help", "skill"],
        vec!["skill", "show", "--help"],
        vec!["help", "skill", "show"],
    ] {
        let output = sandbox.run_with_refresh(&args);
        assert!(
            output.status.success(),
            "{args:?} must exit 0: {}",
            stderr_of(&output)
        );
        assert!(
            !sandbox.completion_script().exists(),
            "{args:?} must not write the completion script"
        );
        assert!(
            is_empty(&sandbox.home()),
            "{args:?} must not write into HOME"
        );
        assert!(
            is_empty(&sandbox.work()),
            "{args:?} must not write into the working directory"
        );
    }

    // The control proves the sandbox observes a write: an ordinary command
    // refreshes the completion script.
    let ordinary = sandbox.run_with_refresh(&["config", "show"]);
    assert!(ordinary.status.success(), "{}", stderr_of(&ordinary));
    assert!(
        sandbox.completion_script().is_file(),
        "an ordinary command must refresh the completion script"
    );
}

#[test]
fn v139_show_writes_nothing() {
    let sandbox = Sandbox::new("show-quiet");
    let output = sandbox.run_with_refresh(&["skill", "show"]);
    assert!(output.status.success(), "{}", stderr_of(&output));
    assert!(
        !sandbox.completion_script().exists(),
        "show must not write the completion script"
    );
    assert!(
        !sandbox
            .home()
            .join("Library/Application Support/kaseifu/kaseifu.db")
            .exists(),
        "show must not create the journal"
    );
    assert!(is_empty(&sandbox.home()), "show must not write into HOME");
    assert!(
        is_empty(&sandbox.work()),
        "show must not write into the working directory"
    );
}

// ---------------------------------------------------------------------------
// Usage
// ---------------------------------------------------------------------------

#[test]
fn v139_show_rejects_arguments() {
    let sandbox = Sandbox::new("show-usage");
    let output = sandbox.run(&["skill", "show", "extra"]);
    assert_eq!(
        output.status.code(),
        Some(2),
        "show takes no arguments: {}",
        stderr_of(&output)
    );
    assert!(
        stdout_bytes(&output).is_empty(),
        "a usage error must not print the skill"
    );
    assert!(
        stderr_of(&output).contains("unexpected argument 'extra'"),
        "{}",
        stderr_of(&output)
    );
}
