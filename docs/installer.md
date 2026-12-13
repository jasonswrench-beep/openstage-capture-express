# The installer

OpenStage Capture Express has two ways to be given to someone: the portable zip (`PACK EXPRESS.bat`, spec A6) and a setup file
(`MAKE EXPRESS INSTALLER.bat`). Both put the product icon, `assets/icon/OpenCapture_Express.ico`, on the program file. Both can
be signed (see Signing, below).

## Making it

Double-click `MAKE EXPRESS INSTALLER.bat`. It builds the program, then runs `tools/make-installer.ps1`, which

1. copies the built program into a temporary folder and adds the product icon to that copy (`tools/set-exe-icon.ps1`, which uses
   Windows' own resource calls and downloads nothing), so the program in `target/` is never changed;
2. adds `LICENSE`, `NOTICE`, `THIRD-PARTY.md` and a `START-HERE.txt` written for the installed program;
3. draws the setup wizard's pictures from the product icon (a tall picture for the first and last pages in three sizes, for screens
   set to 100, 150 and 200 percent, and a small picture for the corner of the other pages);
4. has Inno Setup's compiler make `dist/OpenStage-Capture-Express-<version>-x64-setup.exe` from `installer/express.iss`, and writes
   its SHA-256 beside it (`...-setup.exe.sha256.txt`).

It never replaces a setup file that is already there; move the old one away first, or make the new one in another folder (`tools/make-installer.ps1 -OutDir dist\0.1.0-alpha.5`):
its name holds the version in `Cargo.toml`, not the release label. The full log is `installer-log.txt`.

## Making a release

A release is built from a commit that is tagged first, so its tag names the exact source the setup file was made from.

1. Set the release label in `installer/release.txt` (for example `1.0.1`). Commit everything, the label included, so that
   `git status --porcelain` shows nothing. Commit first, then build: the alpha 5 program was built about three minutes before the
   commit that named its label.
2. Tag that commit `v<release label>` (for example `git tag v1.0.1`).
3. Only then build: double-click `MAKE SIGNED EXPRESS INSTALLER.bat` (see Signing, below). It refuses unless everything is committed and
   the commit carries that tag. The two release builds (`MAKE EXPRESS INSTALLER.bat`, `PACK EXPRESS.bat`) use `cargo build --locked`,
   so a build fails if `Cargo.lock` would change. Update the lock in a commit of its own first; the capture code from the core is
   named by its tag in `Cargo.toml` and fixed by its exact commit in `Cargo.lock`, so a build cannot pick up a moved tag.
4. If the build then needs a change, make a new commit and a new tag (a new release label). A tag that has been pushed or used for a
   release never moves.
5. The GitHub release carries only the signed setup file. Its SHA-256 goes in the release notes. The `.sha256.txt` that is made beside
   the setup file in `dist`, and the portable zip, stay on this computer.

## Inno Setup

The installer is made with **Inno Setup** (free; <https://jrsoftware.org/isinfo.php>), version 7.1.1 on this PC, installed in
`%USERPROFILE%\InnoSetup7` (the build looks there, then in the usual Program Files places, or in the full path given in the
environment variable `EXPRESS_ISCC`). Its licence (`license.txt` in its folder) allows use "for any purpose, including commercial
applications", and the installers it makes carry no licence conditions beyond keeping Inno Setup's own copyright notices in the setup
file, which it does by itself. Its authors ask commercial users to buy a licence and anyone to donate; that is a request, not a
condition. The download was checked before it was run: its Authenticode signature is valid and names Pyrsys B.V. (the publisher the
Inno Setup site says to expect), and its SHA-256 matches the hash on the project's immutable GitHub release
(`8a5a6711c3766a6e5fb74f280ba0e3551e719ce94538d901fdbd1f8f9920b3f0` for `innosetup-7.1.1-x64.exe`).

Inno Setup is a build tool, not part of the program: nothing in `Cargo.lock` or `THIRD-PARTY.md` changes. The setup file itself
contains Inno Setup's setup program, so `NOTICE` acknowledges it.

## What the setup file does

* Installs for the person using it, with no administrator rights, into `%LOCALAPPDATA%\Programs\OpenStage Capture Express`. The
  person may choose "install for all users" (Windows then asks for administrator rights) or another folder.
* Needs Windows 10 version 2004 or later (build 19041), 64-bit. It is also allowed on Windows 11 for Arm, where x64 programs run in
  emulation; that has not been tried.
* Puts the program, `LICENSE`, `NOTICE`, `THIRD-PARTY.md`, `START-HERE.txt` and `OpenCapture_Express.ico` in the install folder.
* Makes a Start menu shortcut and a desktop shortcut. The desktop one is ticked unless the person unticked it at an earlier install,
  so a quiet install (OpenStage Hub's) makes it too, as the suite's other installers do. Both use the product icon.
* Writes one registry entry: the program's entry in Windows' list of installed programs (the person's own `HKCU` side), which shows
  the product icon. No file types, no context menu, no startup entry, no network.
* Offers to open the program when it finishes.
* If the program is running, asks to close it first.
* The wizard shows the product icon in its first and last pages, the small version in the corner of the others, and the setup file's
  own icon is the product icon.

Removing it (Settings, Apps, or the uninstaller in the install folder) deletes only what the setup file put there. Guides, exports
and settings are never deleted, and the program says so when it finishes. A newer setup file installs over the old program; the id in `installer/express.iss` (`AppId`) must never change, or Windows would treat a new version
as a second program.

For a quiet install by a person who manages computers: `setup.exe /VERYSILENT /CURRENTUSER /NORESTART` (add `/DIR="C:\Some folder"`
to choose the folder, `/TASKS=""` to leave out the desktop shortcut, and `/LOG="C:\file.txt"` for a log).

## Signing

Double-click `MAKE SIGNED EXPRESS INSTALLER.bat` to make the signed setup file. It first runs `python tools/sign_windows.py --ready`
(so a missing sign-in is found in seconds, before the program is built) and checks the release: `git status --porcelain` must show
nothing and `git describe --exact-match --tags HEAD` must print `v<release label>`, so the program is built from the tagged commit
(see Making a release, above). It then shows the label and the commit and waits for the label to be typed; anything else, or no
input at all, builds and signs nothing. Signing is the owner's step, started in person at the keyboard, and `az logout` afterwards
ends the sign-in. Only then does it run `MAKE EXPRESS INSTALLER.bat sign` with the folder
`dist\<release label>` (the label is in `installer/release.txt`, for example `dist\0.1.0-alpha.5`). The folder is named after the
label because the setup file's own name holds only the version from `Cargo.toml` (all the 0.1.0 alphas had the same name), and nothing in `dist` is ever replaced, so
each release needs a folder of its own. Typing `MAKE EXPRESS INSTALLER.bat sign` (or `tools/make-installer.ps1 -Sign`) does the same
into `dist` itself, or into the folder named in the `EXPRESS_OUTDIR` setting. Signing signs the program, then the uninstaller and the
setup file, with Azure Artifact Signing, each signature timestamped by Microsoft's timestamp service (`tools/sign_windows.py`). The program is
signed after its icon is added, because changing a program file breaks its signature, and the SHA-256 is worked out last, so it is
the hash of the signed setup file. `python tools/sign_windows.py --ready` says what signing needs: the three `OPENSTAGE_SIGN_`
settings (account, profile and endpoint, kept in the person's own Windows environment and never in the repository), SignTool from
Windows SDK 10.0.22621 or later, Microsoft's signing library (`Azure.CodeSigning.Dlib.dll`), the .NET 8 runtime, and `az login`.
The wizard's first page then says the program is signed, and that SmartScreen may still warn at first, because the file is new.
Without `sign`, nothing is signed and that page says so.

None of the scripts in this repository signs without the release check. `tools/make-installer.ps1 -Sign` and `tools/pack.ps1 -Sign` both run
`tools/check-release-commit.ps1` before anything is signed (it only reads git, and says why it stops: changes not committed, or the
commit not tagged `v<release label>`), so `MAKE EXPRESS INSTALLER.bat sign`, `PACK EXPRESS.bat sign` and the scripts run by hand are
held to it too, and the two `.bat` files run it before the build as well. `tools/check_rules.py` fails if a signing script stops
calling it first. What it does not cover: `tools/sign_windows.py` run by hand on a file (it is shared with other OpenStage tools),
Inno Setup's compiler run by hand with a sign tool, and builds made without `sign` (never uploaded, so never a release). The typed
label is a reminder, not proof that a person is at the keyboard, since a program can type it; what really ends the ability to sign is
`az logout`, so run it after each signing session.

Sign only through the `.bat` files (`MAKE SIGNED EXPRESS INSTALLER.bat`, or `MAKE EXPRESS INSTALLER.bat sign` and `PACK EXPRESS.bat sign`).
They build the program first, from the commit that was just checked. `tools/make-installer.ps1 -Sign` and `tools/pack.ps1 -Sign` run by
hand check the commit but then sign whatever is in `target\release`, even a program built earlier from another commit.

`PACK EXPRESS.bat sign` (or `tools/pack.ps1 -Sign`) signs the program in the portable zip the same way, after its icon is added, and
the `START-HERE.txt` in the zip says so. Without `sign` the program in the zip is unsigned and `START-HERE.txt` says that.

## Not done

* No automatic update (spec A6: none).
* English only.
* The installer has been run, but not by hand through its screens: see `TESTING-TODO.md`.
