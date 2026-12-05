# kaseifu: setup and a first real run
#
# Scenario and recording notes: documents/demos/README.md
# Record from the repository root:  vhs documents/demos/kaseifu-setup-and-first-run.tape
#
# Type lines cannot hold a double quote (the tape parser ends the string
# there), so the sandbox is built with separate, unquoted assignments.
Output assets/demos/kaseifu-setup-and-first-run.gif

Set Shell "zsh"
Set FontSize 14
Set Width 960
Set Height 720
Set Padding 14
Set Theme "Dracula"
Set TypingSpeed 50ms
Set CursorBlink false

# The sandbox lives at /Users/Shared/kaseifu-demo: no user name appears on
# screen, and the isolated HOME keeps the recorder's journal untouched. The
# tree is recreated here and removed at the end. Run from a repository path
# without spaces, because these lines pass $PWD through unquoted.
Hide
Type "export REPO=$PWD"
Enter
Type "export DATA=/Users/Shared/kaseifu-demo"
Enter
Type "rm -rf $DATA"
Enter
Type "mkdir -p $DATA/home"
Enter
Type "export HOME=$DATA/home"
Enter
Type "export KASEIFU_NO_COMPLETION_UPDATE=1"
Enter
Type "unset JEV_API_KEY KASEIFU_KEY_SOURCE"
Enter
Type "cp -R $REPO/documents/demos/fixtures/demo $HOME/demo"
Enter
Type "mkdir -p $HOME/demo/inbox"
Enter
Type "cd $HOME/demo"
Enter
Type "clear"
Enter
Show

Sleep 800ms
Type "echo '# setup: brew install routeflags/tap/kaseifu'"
Enter
Sleep 600ms
Type "kaseifu --version"
Enter
Sleep 1500ms
Type "kaseifu"
Enter
Sleep 3000ms

Hide
Type "clear"
Enter
Show
Sleep 500ms
Type "echo '# the thresholds kaseifu applies by default'"
Enter
Sleep 600ms
Type "kaseifu config show"
Enter
Sleep 3000ms

Hide
Type "clear"
Enter
Show
Sleep 500ms
Type "echo '# a repository can pin where its files go'"
Enter
Sleep 600ms
Type "cat .kaseifu.toml"
Enter
Sleep 1500ms
Type "kaseifu organize ~/demo/kickoff-notes.md"
Enter
Sleep 2500ms
Type "kaseifu organize ~/demo/kickoff-notes.md --execute"
Enter
Sleep 2500ms
Type "ls inbox"
Enter
Sleep 1500ms
Type "kaseifu undo"
Enter
Sleep 2000ms
Type "ls"
Enter
Sleep 2500ms

# Leave nothing behind: the demo tree and its isolated journal are removed.
Hide
Type "cd /"
Enter
Type "rm -rf $DATA"
Enter
Type "clear"
Enter
Show
Sleep 800ms
