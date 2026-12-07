#!/bin/bash
# Double-click in the Finder to build OpenStage Capture Express from this folder and open it (the Mac version of OPEN EXPRESS.bat).
# It makes an unsigned app in target/mac, the same way GitHub's Mac does, and opens it. Needs Apple's command line tools and Rust.
cd "$(dirname "$0")/.." || exit 1
finish() { echo; read -n 1 -s -r -p "Press any key to close this window."; echo; exit "$1"; }
if ! xcode-select -p >/dev/null 2>&1; then
  echo "Apple's command line tools are not installed. A window will ask to install them: say Install, wait for it to finish, then double-click this again."
  xcode-select --install >/dev/null 2>&1
  finish 1
fi
[ -x "$HOME/.cargo/bin/cargo" ] && export PATH="$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null 2>&1 || { echo "Rust is not installed. Get it from rustup.rs (it shows one line to paste in Terminal), then double-click this again."; finish 1; }
echo "OpenStage Capture Express: build and open from this folder. The first time takes several minutes."
echo
bash tools/mac/make_app.sh || { echo; echo "THE APP DID NOT BUILD. Copy the text above and send it to the AI assistant."; finish 1; }
echo
echo "Opening OpenStage Capture Express. This copy is not signed, so the Mac asks again for its permissions"
echo "after every new build. The installed app from the .dmg keeps them."
open "target/mac/OpenStage Capture Express.app"
finish $?
