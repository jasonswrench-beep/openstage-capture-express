#!/bin/bash
# Double-click in the Finder to run every test of OpenStage Capture Express on this Mac, then the project's rule checks, as GitHub's
# Mac does (the Mac version of TEST EXPRESS.bat). Nothing of yours is changed. Needs Apple's command line tools and Rust.
cd "$(dirname "$0")/.." || exit 1
finish() { echo; read -n 1 -s -r -p "Press any key to close this window."; echo; exit "$1"; }
if ! xcode-select -p >/dev/null 2>&1; then
  echo "Apple's command line tools are not installed. A window will ask to install them: say Install, wait for it to finish, then double-click this again."
  xcode-select --install >/dev/null 2>&1
  finish 1
fi
[ -x "$HOME/.cargo/bin/cargo" ] && export PATH="$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null 2>&1 || { echo "Rust is not installed. Get it from rustup.rs (it shows one line to paste in Terminal), then double-click this again."; finish 1; }
echo "OpenStage Capture Express: run all the tests. Leave the mouse and keyboard alone for a few minutes."
echo
failed=""
echo "Step 1 of 2: the project's rules (no FFmpeg, no web libraries, licences)."
python3 -I tools/check_rules.py || failed="$failed rules"
echo
echo "Step 2 of 2: every test (the first time builds everything, which takes several minutes)."
cargo test --workspace --no-fail-fast || failed="$failed tests"
echo
if [ -n "$failed" ]; then
  echo "SOME CHECKS FAILED:$failed. Copy the text above and send it to the AI assistant."
  finish 1
fi
echo "ALL GOOD. Every test and rule check passed on this Mac."
finish 0
