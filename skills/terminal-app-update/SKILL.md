---
name: terminal-app-update
description: "Update the Terminal macOS app bundle in /Applications after fixing the terminal repository: verify tests, run scripts/install-apps.sh, confirm the signed /Applications/Terminal.app bundle, then commit and push."
---

# Update Terminal.app in /Applications

Use this after changing the Rust terminal emulator in `~/git/terminal` (or the
current checkout) so the installed macOS app matches the fixed source.

## 1. Verify the fix

From the terminal repository root:

```sh
cargo test -p terminal --test selection --test pane_render --test selection_pointer
```

Run the broader suite when the change warrants it:

```sh
cargo test --release --workspace
```

Check formatting and the working tree before installing:

```sh
cargo fmt --all -- --check
git status --short --branch
```

## 2. Build and replace the /Applications bundle

Do not copy `target/release/terminal` by hand and do not confuse this app with
macOS's built-in `/System/Applications/Utilities/Terminal.app`. Use the
repository installer, which builds release, generates `Terminal.icns`, writes
`/Applications/Terminal.app`, signs it, and refreshes Launch Services:

```sh
./scripts/install-apps.sh
```

The installer supports overrides when needed:

```sh
TERMINAL_APPLICATIONS_DIR=/Applications ./scripts/install-apps.sh
TERMINAL_CODESIGN_IDENTITY="Rust Chatbot Local Signing" ./scripts/install-apps.sh
```

If the app is currently running, its existing process keeps the old executable.
Do not kill it silently if it may contain user shells; ask before quitting, or
relaunch it after the install once authorized. The installed app can be opened
without stealing focus with:

```sh
open -g /Applications/Terminal.app
```

## 3. Verify the installed bundle

Confirm the bundle was freshly replaced, signed, and has the expected identity:

```sh
stat -f '%Sm %N' -t '%Y-%m-%d %H:%M:%S' \
  /Applications/Terminal.app/Contents/MacOS/terminal
codesign --verify --deep --strict --verbose=2 /Applications/Terminal.app
codesign -d --verbose=2 /Applications/Terminal.app 2>&1 | grep -E 'Identifier=|TeamIdentifier='
plutil -lint /Applications/Terminal.app/Contents/Info.plist
ls -l /Applications/Terminal.app/Contents/Resources/Terminal.icns
```

Expected identifier: `com.mjgil.terminal`. Do not require the raw hash of
`target/release/terminal` to equal the installed executable because `codesign`
modifies the copied Mach-O signature. If launched, verify the running
executable path:

```sh
ps -axo pid,command | grep '/Applications/Terminal.app/Contents/MacOS/terminal'
```

## 4. Commit, push, and verify CI

Review the diff and stage only files belonging to the fix and this skill:

```sh
git status --short
git diff --check
git add <changed-files>
git commit -m "<concise summary>"
git push origin main
git rev-parse HEAD origin/main
```

Confirm local `HEAD` matches `origin/main`, then verify the terminal pipeline on
the repository's self-hosted Woodpecker CI for that exact commit using the
`woodpecker-ci` skill. Report the installed app path, commit, and CI run link.
