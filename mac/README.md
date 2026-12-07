# Double-click scripts for a Mac

The Mac versions of the scripts you would run yourself on a Mac (the owner's choice 8a, 2026-12-06): open the app from this
folder, and run its tests. Building the release `.dmg` is done by GitHub (`.github/workflows/mac.yml`), so there is no build
script here.

- **Open Express.command** makes an unsigned app in `target/mac` with `tools/mac/make_app.sh`, as GitHub's Mac does, and opens
  it. An unsigned copy is asked about its permissions again after every new build; the installed app from the `.dmg` keeps them.
- **Test Express.command** runs the project's rule checks and every test, as GitHub's Mac does.

Each needs Apple's command line tools (the script asks the Mac to install them; they bring Python 3 for the rule checks) and Rust
(rustup.rs), and says what is missing. The first run takes several minutes.

If the Mac says a script "cannot be opened", Control-click it in the Finder, choose Open, then Open again. That happens when
the folder came from a downloaded ZIP; a folder fetched with git is not asked about.

Not yet run on a real Mac.
