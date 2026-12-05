# Demo videos

Terminal demos are recorded with [VHS](https://github.com/charmbracelet/vhs). A
`.tape` file is the scenario: the commands, the pauses and the window. The tape
is the source of truth, so a demo can be re-recorded after a release instead of
being kept as a stale recording.

Run every tape from the repository root, in a path without spaces:

```bash
vhs documents/demos/kaseifu-setup-and-first-run.tape
```

## kaseifu-setup-and-first-run

`documents/demos/kaseifu-setup-and-first-run.tape` →
`assets/demos/kaseifu-setup-and-first-run.gif` (about 40 s).

What a viewer sees, in order:

| Beat | Command | What it shows |
|---|---|---|
| Install | `echo '# setup: brew install routeflags/tap/kaseifu'` | The install line as a caption. The install itself is not run: it takes minutes, needs Xcode and changes the machine. |
| Version | `kaseifu --version` | The binary that is on `PATH` answers, with the version the tap installs. |
| Guidance | `kaseifu` | The three first commands, the `--execute` rule and the key state. |
| Thresholds | `kaseifu config show` | The effective AUTO / REVIEW thresholds and that nothing is moved by default. |
| Repository policy | `cat .kaseifu.toml` | The rule the demo repository carries (`*.md` → `inbox/`). |
| Plan | `kaseifu organize ~/demo/kickoff-notes.md` | A dry run: rule, match, destination, `WOULD MOVE`; nothing moves. |
| Move | `kaseifu organize ~/demo/kickoff-notes.md --execute` | `MOVED` and the operation id. |
| Result | `ls inbox` | The file is in the folder the rule named. |
| Reverse | `kaseifu undo` | `restored:` and the operation id. |
| End state | `ls` | The file is back beside its policy file. |

### What is real, and what is not

- Every command runs for real against the released binary. Nothing is typed
  into a mock. Only the install line is a caption, because `brew install`
  compiles kaseifu from source and would dominate the video.
- The filing is decided by the repository policy, not by a model. That is
  documented, key-free behavior, and it keeps the recording deterministic: no
  API key, no network, no credit spent, same frames on every run.
- The model path (image classification through Jev) is deliberately absent. It
  needs an owner key, costs a request per take and its answer changes between
  runs. Add it as a second tape rather than mixing it into this one; see
  "Not recorded yet".
- `KASEIFU_NO_COMPLETION_UPDATE=1` only stops the shell completion upkeep. It
  changes nothing a viewer sees.

### Sandbox

The tape builds its workspace at `/Users/Shared/kaseifu-demo` and points `HOME`
at `/Users/Shared/kaseifu-demo/home`:

- the recording shows no user name, on the prompt or in `kaseifu undo`;
- the recorder's own journal is untouched, so the demo cannot appear in
  `kaseifu undo` on their machine;
- the tree and its journal are removed at the end. After a recording,
  `/Users/Shared/kaseifu-demo` does not exist.

The fixtures (`documents/demos/fixtures/demo`) are copied in, so the file the
video files is part of the repository.

### Constraints found while verifying the tape

1. **A relative `<FILE>` broke `undo` (fixed, issue #59).** The journal used to
   store the source path as given, so `kaseifu organize kickoff-notes.md
   --execute` followed by `kaseifu undo` failed with
   `undo failed:  is not a usable directory to restore into; nothing was changed`
   (the path in that message is empty). The journal now records absolute paths,
   so a relative target is reversible like an absolute one. The recorded tape
   still passes `~/demo/...` for two other reasons: the published recording was
   made with the binary that had the defect, and an absolute path keeps the demo
   readable without also explaining the current directory. A re-recording after
   the next release may use either spelling.
2. **A workspace under `/tmp` cannot be a destination.** The never-a-destination
   rules treat `/tmp` as a system tree, so a policy pointing at `/tmp/.../inbox`
   is refused with `destination is not a usable folder`. Keep demo workspaces
   outside `/tmp`.
3. **A tape `Type` cannot contain a double quote.** The parser ends the string
   there. Build the sandbox from separate unquoted assignments, and write
   captions with `echo '...'`: a typed `# ...` line is executed as a command
   (`zsh: command not found: #`), it is not a comment.
4. **A policy written inside the tape must use TOML literal strings.** With no
   double quotes available, `name = notes-to-inbox` is a TOML parse error
   (`invalid string`). Write `[rule]` through a heredoc with single-quoted TOML
   values (`name = 'notes-to-inbox'`) instead; it parses and the rule decides.
   Copying the fixtures, as this tape does, avoids the problem and is about
   15 s shorter.

### Verified

- Recorded with `vhs 0.12.1` on 2026-12-05 against the `kaseifu 0.16.0`
  installed by `routeflags/tap`; `assets/demos/kaseifu-setup-and-first-run.gif`
  is 960×720, 40 s, 367 KB.
- Every panel fits the window at these settings (`FontSize 14`, `Width 960`,
  `Height 720`); frames were extracted and checked at the setup, threshold,
  policy, plan, move and undo beats.
- The sandbox does not exist after the run.
- An independent recording of this tape (same commit, from a `git archive` of
  `documents/demos`, plus one `Output ... .mp4` line) reported by the marketing
  thread (`public-relations-operations`, 2026-12-05): 39.9 s, 355 KB GIF and
  338 KB MP4 at 960×720, every panel readable on the last frame, the sandbox
  removed. The length matches, so the beats and the copy approach reproduce.

### Not recorded yet

- The model path: `kaseifu organize <photo> --explain` with a real key, then
  `--execute` and `undo`. It needs an owner key, a real photo and one API
  request per take, so it belongs in its own tape.
- The agent path: `kaseifu skill show` prints the embedded skill. It is on
  `main` but not in the released binary yet, so a video cannot show it until
  the next release.

### Publishing a demo

MP4 for sites that do not accept GIF:

```bash
ffmpeg -i assets/demos/kaseifu-setup-and-first-run.gif \
  -movflags +faststart -pix_fmt yuv420p \
  assets/demos/kaseifu-setup-and-first-run.mp4
```

A GIF loops; keep it under a minute so a reader reaches the `undo` beat without
scrubbing. The README links the recording; the tape stays the source.
