# OpenStage Capture Express

[Roadmap & Feature Requests](https://app.productbridge.io/widget/784db895-cb64-45f4-9bde-4645df4aa083?tab=roadmap)

Free, open-source Windows program that turns what a person does on screen into a clean step-by-step guide: a picture for each
step with a marker where the click was, a title already written (such as `Click "Save"`), light editing, and export. It is meant
to be straightforward to use, with no account, and no network except one request when you choose Check for updates. Licence: Apache-2.0. Written in Rust.

It is a sibling of OpenStage Capture (the recorder inside OpenStage Author) and reuses its design and code, but it is its own
small program with its own window.

## Where this stands (honest status)

**Release 1.1.0** is the current release, for Windows and, new in 1.1.0, Apple silicon Macs (macOS 13 or later). What is in it, what was checked and what was not is in `docs/release-notes/1.1.0.md`. **Release 1.0.0** is the first release that is not an alpha: the version every OpenStage app's next signed release carries (Suite 1.0). Its program does what 0.1.0-alpha.5 did, plus one fix in the PowerPoint export (a step whose text holds the characters `@IMAGE@` no longer disturbs the slide's picture). What is in it, what was checked and what was not is in `docs/release-notes/1.0.0.md`. The sections below are the history of how it was built, and still true where they are not dated.

**Milestones M0 to M6 are built (M6 in its first cut: the whole display only, no window or area picker yet): the guide model,
editing, undo, saving, smart titles, the step builder, drawing of marks, the focused view, exports to a web page, Markdown, JSON,
a folder of pictures (PNG and JPG), an animated GIF, a PDF made by the WebView2 engine that Windows ships, a Word file and a
PowerPoint file that Express writes itself, a window, and (since 2026-11-01) real capture.** Home lists the guides in the guides
folder (`Documents\OpenStage Express\Guides`) with a search box and, once there are two guides, a Sort button that goes round newest first, oldest first, name A to Z and name Z to A (the order is remembered in the settings); each has a Rename and a Delete button (Delete asks first
and moves the guide to a `Trash` folder inside the guides folder, never erasing it), and File > Trash... lists what was deleted,
each with a Restore button. **Start capturing** turns the window into a small capture bar that stays on top
while you work in other programs; before Start you choose what to capture: the whole screen, one window (from a list of the open
windows) or an area you draw on a picture of a display (by mouse, or by typing its four numbers); each click and each field you type in becomes a step, with its picture, written to disk as it is
made. **Finish** opens the guide in the editor, where steps can be chosen (one, or several with Ctrl+click, Shift+click, Shift+Up and Down, Ctrl+A or a button, then skipped or deleted together as one undoable change), renamed, moved, skipped and deleted (Delete step, in the Step menu and the steps list's ... menu, or Ctrl+Shift+Delete), with undo
and redo, and every change is saved. Deleted steps are kept with the guide: once one is deleted a Deleted steps button opens a list
where each has a Restore button (and from two up a Restore all), and an Empty the trash button that asks first and then deletes them for good. In the editor the guide can be renamed (a box above the step details), steps can be duplicated, and marks (rectangle, oval, line, arrow, text, step number, highlight, blur,
spotlight) are added from the Add a mark menu (or the Marks menu) or drawn by dragging on the picture once a shape is chosen (a click places the usual size), listed,
moved and resized by buttons or by dragging, coloured, and deleted, each change one undo; the
whole picture is shown with the focused crop as a frame. **Export** (in the editor's navy bar, or File > Export...) offers every format in a screen of its own and makes them on a
thread of their own, each in a new folder (the folder dialog is Windows' own). **Settings** (Tools > Settings...) holds the colour scheme, how
clicks make steps, the pointer and circle, the language of step titles, the two folders, the three hotkeys (each written as words,
such as Ctrl+Shift+F7, and changed as soon as the person leaves its box; keys that would take a key from every other program are
refused with the reason), three optional cue sounds (off to begin with, each with a button to hear it) and a few delays; each
change is saved at once to `%APPDATA%\OpenStage Capture Express\settings.json`. **About and licences** shows the licence and what the program is built
from. The window has the program's icon. The program also still makes every export of a made-up guide (`EXPORT DEMO.bat`). The window
has been read back through Windows UI Automation, but not spoken by Narrator or NVDA (see below).

Run on Windows, and working:

- `BUILD EXPRESS.bat`, `TEST EXPRESS.bat`, `EXPORT DEMO.bat` and `OPEN EXPRESS.bat` ran on 2026-10-31 and 2026-11-01 on Jason's
  Windows 11 x64 PC (build 26200, Core i9-13900K), pinned to the efficiency cores, started from a shell with no keyboard
  attached rather than double-clicked. The last full run of the tests: 886 passed (274 in the core, 231 in the exports, 47 in the
  Windows crate, 334 in the app), and the rule checks said PASS. The tests use real files: guide folders were created, saved,
  locked, crashed and reopened in temporary folders.
- Capture (M6) was run for real on 2026-11-01 through the program behind `TEST EXPRESS CLICKS.bat` (`openstage-capture-express
  test-clicks`, a debug build, started from a shell). It opened a test window of known controls in a second process and, with
  `SendInput`, clicked and typed in it while the real hooks, UI Automation and Windows Graphics Capture ran. 23 of its 25 checks
  passed: a button and a check box were titled from their names (`Click "Save"`, `Click "Check me"`); the click was within two
  pixels of the pointer; text typed in the Email field was read back from the field (`Type "ann@example.org"`); a password field
  made no step with text and the password was in no file of the guide; the capture-now hotkey was heard while another program had
  the keyboard; a click on one of Express's own windows made no step; and a magenta window of Express's own showed in a picture
  until it was marked as excluded from capture and was then absent from the next one, so the capture bar and the editor stay out
  of pictures. The guide it wrote opened again with every step and no problems; each step took about 30 ms to write. Two checks
  failed. The drop-down list's step (`Select "Country"`) came out late, because Windows does not answer questions about a control
  while its list is open. And the Type step's picture showed the text a few letters short, because it was taken at the Enter. Both
  were fixed (the test now closes the list first; a Type step's picture is taken at least 120 ms after the last key).
- Capture of one window and of an area (spec C3) was run for real on 2026-11-01, in a longer run of the same click test that waited
  until the PC was quiet: **all 36 checks passed**, the 25 above (the two earlier failures now passing, 8 steps, 2 screen pictures
  thrown away as too slow to take, no step and no mouse or keyboard action lost) and 10 new ones. In window mode a step's picture was
  exactly the size of the test window's frame, the button was titled `Click "Save"`, and the click was placed inside the picture
  where the button is. After the window was moved with the program running, the pictures were still the window (same size) and the
  next click was placed correctly in them. In area mode (an area drawn around the test window) a picture was exactly the area's
  size, the click was placed inside it and titled from the button's name. No step was lost in either mode. What this run did not
  cover: choosing the window or the area with the mouse or a screen reader (the screens are tested headlessly and were drawn by the
  real program), a window dragged to another display, and menus that hang outside the window's frame (see `TESTING-TODO.md`).
- A hotkey the person changed was proved on this PC on 2026-11-01 by four more checks in the same click test (40 checks in all, all
  passed on a clean run; a first run with the new checks had the four new ones pass but four older ones fail because someone clicked
  in other windows during it, which the saved guide showed). With Ctrl+Shift+Z as the capture-now hotkey, the real `RegisterHotKey`
  heard it when it was pressed with another program holding the keyboard; the usual Ctrl+Shift+F9 was no longer heard once that set
  was replaced; the keyboard hook counted Ctrl+Shift+Z ("redo" in a field) as typing when it was not told the key is a hotkey (the
  control that makes the next check meaningful), and did not when it was told. The run is given the person's own hotkeys when it
  starts. Sixteen deliberate faults in the new code (a rule dropped, a clash not checked, the sound played whatever the setting, the
  listener not told, a cue wrong, the file's keys not checked, and others) were each caught by a test.
- The program behind `CHECK EXPRESS COMPUTER.bat` (`check-computer`) passed on this PC: Windows 11 build 26200, two displays (the
  second above the main one, at a negative place), a picture of the screen in 572 ms, UI Automation answering, the hooks and the
  three hotkeys available, 1002 GB free, WebView2 156.
- The window (M5) opened from `OPEN EXPRESS.bat` as a release build and closed cleanly. Before that it was drawn in both colour
  schemes by the real program and the pictures were looked at. Its tree of controls was read back through Windows UI Automation
  (the interface screen readers use): each button, the steps list and its options, the headings and the status line have the
  right role and name, and pressing a button that way works. The app's tests drive the same window without opening it: Tab order,
  one stop for the steps list, Up and Down, every shortcut, undo and redo, the live status line, reading order, and colour
  contrast of both schemes (text at least 4.5 to 1, outlines and the focus ring at least 3 to 1).
- The demo's output was checked with programs that are not ours: Windows' own image decoder read the GIF (800 by 450, seven
  frames, three seconds each, looping forever) and the PNGs, and a headless Microsoft Edge drew the web page, which was looked at
  (light colours; headings, contents list, pictures with marks, the blurred name, the list and the link all showed correctly).
- The PDF export ran with the real WebView2 runtime (version 156). Eleven tests in `openstage-express-windows` start the engine and
  print the demo guide: a tagged PDF with the language, headings, lists, links, every picture's alt text and bookmarks; A4 portrait
  and Letter landscape come out at those paper sizes; six layouts (cover, a page for every step, no contents list, Letter
  landscape) each have the right bookmark titles and the right number of pages; a heading in Japanese gets one bookmark; no
  working folder is left behind. The file was also read back with a separate program (pypdf) and its pages were drawn by Windows'
  own PDF renderer and looked at (Roboto text, links, pictures with their marks, "Page 1 of 4" at the bottom right).
- The Word and PowerPoint files of the demo were opened in the real Word and PowerPoint (Microsoft 365, version 16) on 2026-11-01,
  with no repair prompt. Word found the Title and heading styles, one table of contents (and, when asked to update it, produced the
  same entries), five pictures each with alt text, the footer and the A4 size, and drew the pages (looked at). PowerPoint found
  seven 16:9 slides with titles, alt text, slide numbers and speaker notes, and drew the slides (looked at). Windows' own ZIP
  reader and Python's `zipfile` read both files too.

Written and type-checked, not yet run on Windows:

- Sorting the guides on Home (spec A1): one Sort button beside "Your guides", shown from two guides up, that goes round newest first,
  oldest first, name A to Z (capitals do not matter) and name Z to A, says the new order in the status line, and is remembered in the
  settings (an unknown value in the file means newest first, never an unreadable settings file). Guides that tie keep a steady order, and
  searching, renaming, deleting and restoring all keep the chosen order. Tested through the window and on the ordering itself; nobody has
  used it by hand, and Narrator and NVDA have not read the button (its name is "Sort: newest first. Press to change the order."). Twelve
  deliberate faults were each caught.

- Deleted steps in the editor (spec E8, written and tested 2026-11-01): a "Delete step" button beside Duplicate step (before there was
  only Ctrl+Shift+Delete for one step) and, once anything is deleted, a "Deleted steps (N)" button after "Choose all steps", so a guide
  that has lost nothing has no extra Tab stop. It opens a screen of its own: each deleted step has a Restore button named for it
  ("Restore Click "Save""), and from two steps up there is "Restore all N steps". The one deleted last is first, and steps deleted
  together keep their order in the guide. Restore puts a step back where it was (substeps that moved up when it was deleted stay
  where they are), chooses it and says so; the keyboard goes to the next Restore button, or to Back when none is left, and "Back to
  the steps" returns to the list with the keyboard on the chosen step. Restore all puts the steps back in reverse order of deleting, so
  neighbours come back in order, and is one change: one Undo deletes them all again. The list is the guide's own trash, saved with the
  guide, so a step deleted in one visit can be restored in the next; a test on a real guide folder with real picture files checks that
  the picture moves to `trash` and back to `images`. An "Empty the trash" button at the foot of the list is the one thing in the program
  that cannot be undone, so it asks first ("Empty the trash for good?", with "Keep them" ready and Escape keeping them), and then
  deletes the deleted steps for good, with the pictures no remaining step uses (a copy of a step shares its picture, which stays),
  clears the undo history, and says how many steps and pictures went. The guide is saved without the steps before any picture is
  deleted, and if it cannot be saved nothing changes (a test breaks the trash file to prove it); if a picture cannot be deleted
  after that (another program has it open), the words say so and the picture stays in the folder. Pictures are deleted for good, not
  sent to the Recycle Bin (Jason's choice, 2026-11-01). Nobody has used it by hand, and Narrator and NVDA have not read it. The screens were drawn by the real program and looked at (`--screen deleted`,
  `--delete-steps`). Twenty-one deliberate faults were each caught by a test (one first slipped through, because two steps deleted in
  the same second hid it; a test that does not depend on the clock now catches it). Fifteen more deliberate faults in the emptying
  were each caught (one, the question being reset when the person leaves, is done in two places on purpose, and a test caught it
  only with both removed). Looked at in both colour schemes (`--ask-to-empty`).

- The focused view for a whole guide at once (spec E5, written and tested 2026-11-01; Jason chose it). Under the guide's title in the
  editor, a line says how many steps with a picture have the focused view ("Focused view: 6 of 6 steps with a picture. New steps start
  with the focused view on.") and two buttons, "Focused view on for every step" and "Focused view off for every step". On gives the
  usual crop to every step that has a picture and a click and no crop, keeps a crop set by hand, and leaves a step with no click whole,
  and says so; off shows every picture whole (undo brings the crops back). Each is one change and one Undo, is always pressable (so
  the keyboard is never stranded; pressing when nothing would change says so), and also sets the guide's own default for new steps
  (`focusedView`). A guide made by a capture now records the choice the capture was started with as that default. With the per-step
  tick and the Settings choice, that makes the spec's three levels. Tested through the window and in the core; nobody has used it by
  hand, and Narrator and NVDA have not read the new line and buttons. Eleven deliberate faults were each caught, and the editor was drawn
  by the real program in both colour schemes.

- Picture choices on the Export screen (spec X6 in part and the "preview first N steps" of 10.1, written and tested 2026-11-01; Jason
  said 'Yes, build it'). Between the formats and the folder there are three new sections. "How wide the pictures are": 640, 800, 1024,
  1280 (the usual), 1600 or 1920 pixels, for every format (the width is kept between 64 and 4096 whatever is asked). "Quality of the
  JPG pictures": 100, 90 (the usual), 70, 50 or another whole number from 1 to 100 typed in a box; only Pictures (JPG) uses it, and
  the other formats keep their pictures as PNG. "Try it on a few steps first": a tick, "Make a preview of the first steps only", and a
  box for how many (5 to begin with). A preview makes only the first N numbered steps (substeps count, a note stays with the step
  before it, skipped steps are not counted) and never reads or draws the pictures of the rest, so a long guide shows its look in a
  moment. It cannot be mistaken for the whole guide: the title starts with "Preview, first 5 of 12 steps - " in every format (at the
  front, because file names keep only 80 characters of a title), the run's folder ends with "(preview of 5 steps)", and the report
  says "It is a preview, not the whole guide". A preview asked for with as many steps as the guide has (or more) is the whole guide,
  is not renamed, and the report says that. Width, quality and number of steps are remembered in the settings; whether to make a
  preview is not, so a preview is never made by accident. What is typed in a box is read when Export is pressed, whatever the
  keyboard or a screen reader's "press" did, and a box that holds something that is not a number stops the export and says why; a box
  that is not in use is ignored. Typing in the quality box chooses "Another number", and typing in the steps box ticks the preview.
  The radio buttons show short words ("640", "100 (best picture)") and have longer names for a screen reader ("Picture width 640
  pixels", "JPG quality 100, best picture"). A setting that is not on offer (a hand-edited width, a quality of 9000) is shown as the
  nearest choice and never costs the other settings. Not built from spec X6, X9 and X10: WebP pictures, the watermark, and export
  templates. Tested through the window (every choice by its name
  and by keyboard, exports into real folders, the settings file) and in the export plan and the report; nobody has used it by hand,
  and Narrator and NVDA have not read the new controls. Forty-five deliberate faults were each caught by a test, and the screen was
  drawn by the real program in both colour schemes.

- JPG pictures inside the web page, Word, PowerPoint and PDF (spec X6 and X10 in part, written and tested 2026-11-01; Jason said
  'Yes, build it'). A fourth section on the Export screen, "Pictures inside the web page, Word, PowerPoint and PDF", has two radio
  buttons: PNG (every pixel kept, as before and still the choice to begin with) and JPG (smaller files). The JPG quality chosen just
  below is the quality used. The choice is remembered in the settings. The export plan makes the JPG once, from the scaled picture,
  beside the PNG; the four documents take whichever is there, so nothing else changes: the folders of pictures, Markdown, JSON and the
  GIF are byte for byte what they were (a test checks that). The web page and the print page hold `data:image/jpeg`; Word and
  PowerPoint hold `media/imageN.jpg` with a `jpg` default in their content types. A picture that cannot be made as a JPG (one taller
  than 65,535 pixels once scaled) stays a PNG in the document, with a warning, and the others are still JPG. JPG is not always
  smaller: on two screenshots of this program's own screens it came out at 40 to 50 percent of the PNG at quality 90, but the demo
  guide's flat blocks are tiny as PNG and about twice as big as JPG, and the screen says so. Checked with the real programs: the
  real PowerPoint opened the JPG presentation without asking to repair it (7 slides, every picture with its alt text), and the real
  WebView2 engine made a PDF with five JPEG image streams, the tags and the five alt texts kept. Word was already open on this PC, so
  the Office check skipped it and left it alone: the Word file has been through the package checks only. Nobody has used it by hand,
  and Narrator and NVDA have not read the new radio buttons. Thirty-one deliberate faults were each caught by a test (one more
  turned out to guard nothing, because the JPG encoder already keeps a quality between 1 and 100, so that extra guard was removed),
  and the screen was drawn by the real program in both colour schemes. 876 tests in all (274 core, 226 export, 47 Windows, 329 app).
  (It began with two radio buttons; the entry below adds a third.)

- Whichever is smaller for each picture (a third choice under "Pictures inside the web page, Word, PowerPoint and PDF", written and
  tested 2026-11-02; Jason said 'Yes, build it'). For each picture the plan makes the JPG at the quality chosen below and keeps it
  only when its file is strictly smaller than the PNG; otherwise the picture stays an exact PNG, and a tie keeps the PNG. So a
  document can hold both kinds, and it is never bigger than the PNG choice or the JPG choice would have made it. The choice is kept
  in the settings as `exportDocumentPictures` (`png`, `jpg` or `smaller`; a word this program does not know means `png` and costs no
  other setting). It replaces the earlier yes/no `exportDocumentsJpg`, which only ever existed in local builds: a settings file that
  still has it goes back to PNG once, and the old line is kept as an unknown field. A picture that cannot be made as a JPG still
  warns and stays a PNG. The folders of pictures, Markdown, JSON and the GIF are not changed by it (a test checks that). Checked with
  the real programs on the example guide with two of its screens swapped for busy pictures: the plan chose JPG, PNG, JPG, PNG, PNG;
  the real PowerPoint opened the deck without asking to repair it and passed all 7 checks (7 slides, alt text on every picture); the
  real WebView2 engine made a PDF with 5 pictures, 2 of them JPEG, and 5 alt texts; the Word package holds `image1.jpg`,
  `image2.png`, `image3.jpg`, `image4.png`, `image5.png` and the web page 2 JPEG and 3 PNG pictures. The real Word was NOT tried, because it was
  already open on this PC and the check leaves an open Word alone. Nobody has used it by hand, and Narrator and NVDA have not read
  the new radio button. Twenty-three deliberate faults were each caught by a test, and fmt, clippy and the rule checks are clean.
  886 tests in all (274 core, 231 export, 47 Windows, 334 app).

- A copy of a guide as one file, and opening one (spec A8 and P5, written and tested 2026-11-01; Jason said 'Yes, build it'). On the
  Export screen a new section, "A copy as one file", has a tick "Include the original pictures" (off) and a button "Save a copy as one
  file". It writes `Title.osguide.zip` into a `copy` folder inside the run's new folder (nothing already there is replaced), says where
  and how big, and shows the folder. Off, the copy is made to share: each picture has its marks drawn into it (blur included, so it
  cannot be undone) and the original pictures are not in the file; steps you skipped are left out. On, it is the guide exactly as it
  is with the original pictures, so a blur can be taken away by whoever opens it, and the screen says so. Deleted steps and their
  pictures are never in a copy (a test on a real folder checks the zip holds no `trash` and not the deleted picture). On Home, "Open a
  copy" (after Trash) opens a screen with a box for the file's place (quotation marks and spaces round a pasted path are removed),
  a Browse button (Windows' own file dialog: written and type-checked, not run) and "Open the copy", which makes a new guide of your
  own in the guides folder (new id, never over a folder that is there) and opens it in the editor; the file is only read. The reader
  treats the file as untrusted (`docs/guide-format.md`): unsafe names, bombs, damage, encryption, ZIP64 and oversize files are refused
  in words, a cut-short or changed file is noticed by its sizes and check numbers, and a test cuts a copy at every length and changes
  its bytes without any panic. A guide folder zipped by hand opens too. New core pieces: `read_guide` and
  `GuideFolder::create_with_pictures` (which removes its own half-made folder if anything fails), a production ZIP reader in
  `zip.rs`, and `share.rs`. Twenty deliberate faults were each caught by a test, except that taking away the check for a leading
  slash in a file name changes nothing, because a leading slash also gives an empty part, which is refused anyway (two checks for the
  same danger on purpose). Both new screens were drawn by the real program in both colour schemes. Nobody has used it by hand,
  Browse has never been run, and Narrator and NVDA have not read the new screens.

- The words on marks are real text (2026-11-01, found while building the copy). Until now the editor's picture and every export drew
  the words on text marks and the numbers on step badges with the test renderer that draws each letter as a block (a gap that was
  listed as "arrives with capture" and never closed). On Windows the program now draws them with Windows' own text drawing, which
  Capture's code already had and nobody had run: three tests in the Windows crate prove on this PC that it makes smoothed letters
  (not blocks), bold, a background, accents and other alphabets, and says when words do not fit. The program's own paths use it (the
  editor's picture, every export, a copy as one file, `EXPORT DEMO.bat`), and four tests, one for each place, fail if any of them
  goes back to blocks; four deliberate faults of exactly that kind were each caught. The exported picture of the demo's second step
  was looked at: "Start here" is in Segoe UI. The words inside the made-up demo screenshots are still blocks, because those
  screenshots are made up. The other tests keep using the block renderer on purpose, so that their pictures are the same on every
  computer. Not looked at by hand with a real guide's text marks; Segoe UI is the only font used.

- Moving and zooming the focused crop by hand (spec E5, written and tested 2026-11-01; Jason said 'Yes, build it'). When a step's
  Focused view is on, the details show where its crop is in words ("The crop shows 67 percent of the picture across: 853 by 480 of
  1280 by 720 pixels, 0 from the left and 0 from the top.") and seven buttons: Move crop left, right, up and down (a tenth of the
  crop's own size each), Zoom crop in and Zoom crop out (a quarter closer, a fifth further away, keeping the middle and the shape,
  from the whole picture down to eight times closer), and Reset crop (back to the usual crop around the click). Every press is one
  change, so one Undo takes it back; the buttons are always pressable, so the keyboard is never stranded, and at an edge the status
  line says "The crop is already at the left edge of the picture." Dragging the picture moves the crop with the pointer (the frame
  follows it, only kept as one change when the mouse is let go); a drag that starts on a mark still moves the mark, and holding Space
  moves the crop even over a mark (spec: drag with Space held to pan). The arithmetic (`core::focus::pan` and `zoom`, which keep every
  crop inside the picture) was already built and tested; this adds the editor's controls, state and words. The original picture is
  never changed. Tested through the window with simulated clicks, keys and pointer events (including Space held); nobody has done it
  by hand, so how dragging feels is unseen, and Narrator and NVDA have not read the new buttons. Sixteen deliberate faults were each caught; the editor
  was drawn by the real program in both colour schemes. Not built: the focused-view toggle for a whole guide, and a wheel or key for
  zooming.

- The installer and the program's icon (2026-11-01; `docs/installer.md`; Jason said to download Inno Setup and to use the product
  icon in the installer). `MAKE EXPRESS INSTALLER.bat` builds the program and has Inno Setup 7.1.1 (free; downloaded from its
  project's GitHub release after its Authenticode signature and SHA-256 were checked, and installed in `%USERPROFILE%\InnoSetup7`)
  make `dist\OpenStage-Capture-Express-0.1.0-x64-setup.exe` (6.5 MB) from `installer/express.iss`. The product icon is the setup
  file's own icon, is drawn into the setup wizard's pictures (the tall one on the first and last pages, a small one in the corner of
  the others), is on the program file inside the setup file and the zip (`tools/set-exe-icon.ps1` adds it with Windows' own
  resource calls, nothing downloaded), and is used by the Start menu and desktop shortcuts and the entry in Windows' list of
  installed programs. Checked on this PC by installing the built setup file silently into a scratch folder and reading back: the
  files, the installed program starting, the icon found on the setup file and on the installed program, both shortcuts' icons, the
  list entry (name, version, publisher, icon), then uninstalling: the entry, both shortcuts and the folder were gone and nothing
  of the person's was touched. Jason clicked through the wizard once (it installed, and started the program) and said it looked good;
  Narrator has not read it, and it has not been tried on another PC. It was not signed then; the setup file can be signed now (`docs/installer.md`).

- Moving and duplicating several chosen steps (spec E1, written and tested 2026-11-01). Alt+Up and Alt+Down, or the new "Move these
  steps up" and "Move these steps down" buttons, move every chosen step one place among its neighbours as one change: steps that
  sit together pass the step beside them as a block, a chosen step already at the end of its level stays (and so do the chosen
  steps packed against it), steps in different families move only inside their own family, and a step chosen together with its
  own parent is carried by the parent. "Duplicate these steps" copies them: a run of steps at one level is copied as a block straight
  after the run, steps that are apart are each copied straight after themselves, and a step chosen with its own parent is copied
  once, inside the copy of the parent. Every copy gets a new id and shares its picture file, as a single duplicate does. The copies
  become the chosen steps (the first is the one the picture and the keyboard are on), and one Undo takes back a move or all the
  copies. The move buttons are always pressable, so the keyboard is never left on a button that has just switched itself off; at
  the end they say "Cannot move these steps down any further." A single step now has "Move step up" and "Move step down" buttons
  as well (before, moving was only by Alt+Up and Alt+Down). Core: `Document::move_steps_by` and `duplicate_steps` (the single
  `duplicate_step` now shares their copying code). Tested on any computer in the core and through the window; nobody has used it by
  hand, and Narrator and NVDA have not read the new buttons. Sixteen deliberate faults were each caught (one first got through,
  because no test had two steps in different families at neighbouring places; one does now). Looked at in both colour schemes.

- Choosing several steps in the editor (Ctrl+click adds or takes out one, Shift+click or Shift+Up and Down chooses a run, Ctrl+A or the
  "Choose all steps" button chooses every step; the details give way to Skip, Put back, Delete and Choose just one, each done to all
  the chosen steps as one undo; the picture and the marks are left alone; moving and duplicating work on all of them too, see the next item): tested through
  the window with simulated clicks that hold Ctrl or Shift, and with keys. The steps list is still one stop for the Tab key however many
  are chosen (a test caught every chosen row becoming a stop). Nobody has done it with a real mouse or keyboard, a screen reader has
  not read it, and a person who cannot use Ctrl+click can use Shift+arrows, Ctrl+A and the button, but cannot pick separate steps
  by keyboard alone. Twenty deliberate faults were each caught.

- Renaming, deleting and restoring guides from Home (spec A1): the folder moves and the rename were run for real on this PC, but only
  on made-up guides in temporary folders (a moved guide is byte for byte the same, comes back whole under a free name, is never
  moved from outside the guides folder, and is refused while another running copy of Express holds its lock), and the Home and
  Trash screens are tested through the window with simulated clicks and keys (Delete asks first with "Keep it" ready; Escape and
  Enter work in the rename box). Nobody has used them on a real guide by hand, nothing has been spoken by Narrator or NVDA, and the
  guides folder being inside OneDrive on this PC (so a move is synced) has not been looked at (`TESTING-TODO.md`). Twenty deliberate
  faults in this code were each caught by a test. Home's step count now leaves out skipped steps and notes, as the editor does.

- Drawing a new shape by dragging on the picture in the editor (nine shapes; a click without a drag places the usual size; Escape
  stops it): `core::marks::drawn_mark` turns a drag into a mark (any direction, kept on the picture, a step number's circle across
  the longer side, text taking a wide drag's width) and is tested on any computer; the editor's choice of shape, the shape shown
  while it is dragged and kept as one undoable change when the mouse is let go, the choice used once, Escape, and a drawing dropped
  when another step is chosen or a change is undone are tested through the window with simulated pointer events and keys. Nobody
  has drawn with a real mouse, so the crosshair pointer and the feel of it are unseen (`TESTING-TODO.md`). The nine choices are
  folded behind one heading, so a keyboard user passes one Tab stop; every mark can still be added, moved and resized by buttons.
  Sixteen deliberate faults were each caught.

- The cue sounds (start, stop, step, problem) have never been played. They are made in the core as short quiet tones and held in memory;
  the tests check each is a well-formed WAV file, quiet, short, starts and ends in silence, and has the pitch it should, and that
  each sound plays at the right moment and only when its setting is on (a recording stand-in takes the place of the speaker, so
  nothing is heard from a test). Whether Windows' `PlaySound` plays them, and how they sound, is for a person to try with the
  four "Hear the ... sound" buttons on the Settings screen (`TESTING-TODO.md`).
- Changing a hotkey in the running program: the Settings boxes, the plain-words refusals, saving, and handing the new keys to the
  listener are tested headlessly; letting go of a set of keys and setting another with the real `RegisterHotKey` is tested
  in the Windows crate; the listener thread of the window that does this while the program runs has not been watched by a person.
- Choosing a window or an area by a person: the list of windows and the screen for drawing the area are tested headlessly (a stand-in
  desktop) and were drawn by the real program, and the capture itself ran for real (above), but nobody has used the two screens by
  mouse, keyboard or screen reader on a real desktop, and whether the list of open windows matches what a person sees (which
  windows are listed, which are left out) has not been looked at.
- The part of `TEST EXPRESS.bat` that runs the rule checker again when it stops with a Windows error code (never triggered), and
  the part that lists skipped tests (no skip has happened on this PC).
- `GET OPENSTAGE CODE.bat` downloading (its "not found" and "stop" paths were tried).
- `tools/check-office.ps1`, which repeats the Office checks: its PowerPoint half ran and passed (7 checks); its Word half has
  not run in its final form, because Word was already open when it was tried (the script skips a program that is open, so it
  cannot disturb anyone). The checks it makes were each run before, by hand, in Word.
- Narrator and NVDA with the window: neither has been run, so it is not yet known whether the Narrator and NVDA pass of M5 holds.
  The plan if it fails is Tauri (spec D5). The window letting go of its console box has been checked only in that no console
  window is left among the program's windows, not by watching a double-click. Keyboard feel, 125 to 200 percent scaling and a
  Windows contrast theme are unchecked (`TESTING-TODO.md`).
- PDF export on a computer with no WebView2 runtime: the "not installed" message and the demo's "pdf: skipped" line are tested only
  with a stand-in engine. The paper sizes A3, A5 and Legal, other margins and the header and footer lines are written and their page
  rules tested, but not printed with the real engine.

Tested on any computer (pure logic; run so far only on this Windows PC, nothing in them is Windows specific):

- The model and its round trip with unknown fields kept; every edit operation; undo and redo, with a 300-step random walk on four
  seeds; saving, the lock file, the trash and its pictures, migrations (with made-up versions, since none exists yet) and crash
  states.
- Smart titles in English, German and French; the step builder, with 40 scenario tests of rules R1 to R12.
- Every kind of mark drawn pixel by pixel on OpenStage Capture's canvas; the focused view arithmetic.
- The exports: a golden Markdown file, JSON structure, HTML structure (one heading, no skipped heading levels, alt text, no outside
  requests, the page's security rule naming its one script, every piece of the author's text escaped, colours that pass 4.5 to 1), a
  GIF encoder checked against a separate decoder, and files never replacing each other.
- The Word and PowerPoint exports (every XML part well formed, every relationship and content type resolving, headings, the contents
  field, alt text, notes, language, options, escaping of the author's words) and the ZIP writer they share (read back by a
  separate strict reader: every checksum, size and signature), with the real Word and PowerPoint checks above.
- The JPG encoder (the standard tables, quality scaling, byte stuffing, odd picture sizes, transparency over white), read back by a
  small separate decoder written for the tests, and the demo's five JPG files decoded by Windows' own imaging code (1280 by 720,
  49 to 51 dB from the PNGs at quality 90).
- The PDF's print page (paper, margins, cover, contents, page numbers, header and footer, languages, escaping of the author's
  words in the page and in its style rules, no script, no outside request, Roboto inside the page) and the check of the finished
  PDF (tags, language, bookmarks, alt text, "not a PDF"), with a stand-in for the engine.
- 25 deliberate breakages of the code were each caught by a test (one slipped through the first time and got a better test). Seven
  more were tried on the Word, PowerPoint, ZIP and shared code on 2026-11-01 (a wrong checksum, lost alt text in each, contents links
  pointing at the wrong heading, a slide title that is not a title, no speaker notes, `<` not escaped): every one was caught. Five
  more were tried on the JPG encoder (two zigzag places swapped, the cosine transform scaled wrongly, the DC change not remembered,
  a colour sign flipped, no byte stuffing): every one was caught. Five
  more were tried on the PDF export on 2026-11-01: four were caught by the portable tests and the one that switches tagging off was
  caught by the real-engine tests. Four more were tried on the window on 2026-11-01 (the status line no longer a live region, the
  chosen step no longer marked as chosen, the same message twice made identical, every step a Tab stop): each was caught by the
  test written for it. Several attempts to bring back the doubled bookmark titles (see `docs/guide-format.md`) did not
  bring them back with the Roboto page, so the real-engine bookmark test has not been seen to fail on that fault, only its
  checking function has (against the real doubled titles).

**The round of 2026-11-15** (the development list's four items, on the core's capture crates at tag `capture-v0.1.0`; the three pins moved
from OpenStage Author's commit 4c8d23f with no change to any code, checked file by file). Tested by the suite (1,008 tests) and the rule
checks; what a person has to try is in `TESTING-TODO.md`. Nineteen deliberate faults were tried in the new code (a wrong column for
the watermark, the logo left off every slide, a template that replaces another, a translation that takes the wrong argument, and others):
17 were caught by a test at once, and the two that were not (the opacity arithmetic, a second copy of the logo file) got exact tests
and are caught now.

- **Packaging (item 1).** `build.rs` writes a Windows resource file by hand (no resource compiler, nothing downloaded) with the product
  icon and the program's name and version, so `target\release\openstage-capture-express.exe` has the icon in Explorer, the taskbar and
  Properties, not only the copies in the zip and the setup file. Read back with Windows: the icon is found, Properties says OpenStage
  Capture Express 0.1.0-alpha.5. The program is now a window program, so no black console box appears. The scripts (`EXPORT DEMO.bat`,
  `CHECK EXPRESS COMPUTER.bat`, `TEST EXPRESS CLICKS.bat`, `BUILD EXPRESS.bat`) run a second, console build of the same program,
  `openstage-capture-express-cli.exe`, because a command prompt waits for a console program and for nothing else; it is not shipped.
  Run from a batch file, its exit codes and its log redirects work, and `--version` printed into a real PowerShell tab. The Export screen
  now has the options of each format (see `docs/guide-format.md`): the GIF's pace, width, title card, progress bar and loop; the paper,
  turn, margins, cover, contents, page numbers, header and footer lines and a page for each step in the PDF; the same in Word; and the
  cover, agenda, footer, slide numbers and notes of PowerPoint. They are kept in the settings.
- **Sending to other programs (item 2).** Two new formats on the Export screen. *OpenExplainer book*: the guide as the "JSON with
  images" file OpenExplainer documents, one chapter with the description, a numbered procedure with a picture on each step and the
  content blocks between procedures; imported with OpenExplainer's own code (5 pictures, 6 blocks) and saved again as a project.
  *OpenStage Author slides*: the PowerPoint file arranged for Author's PowerPoint import; Author's own deck reader read the demo's
  file (7 slides, alt text, notes). Both are made from the finished pictures, so they carry no click positions and no control names.
  Writing the capture format itself (C1) is not possible yet, because it is a format for recordings and a guide is pictures:
  `CORE-REQUESTS.md` says what the core has to settle, and what Express will do when it does.
- **The accessibility rules on the exports (item 3).** Not run: C2 is not in the core yet (priority 3, not started), and nothing of the
  kind was built here. `CORE-REQUESTS.md` says what Express needs from it (a Rust crate or a program, the findings in WCAG 2.1 AA
  terms, warn and never block). The exports' own tests, listed above, are not a rule engine and say nothing about WCAG criteria.
- **Milestone 8 (item 4).** A *watermark* (a PNG over every exported picture, nine places, opacity, size, edge room; drawn into the
  pixels, so in every format) and a *logo* in the corner of every PowerPoint slide. *Export templates*: a `.osexport` file with every
  choice on the Export screen and a small logo inside it, saved beside the settings, used again, or sent to someone and used from a
  file; never replaced or erased. *Interface languages*: English, German and French, chosen in Settings (or on the welcome page) and
  shown at once; 670 texts in each catalog, the status line translated whole, and `tools/check_rules.py` fails if a text is missing a
  translation. The words were written for this program and have not been read by someone who writes German or French as their own, and
  a few sentences that fill in a changing part (a direction, a tool's name) still carry that part in English. *First run*: a welcome
  page, once, with the language Windows uses chosen, the colours, where guides are kept and what the program does not do; a settings
  file from before there was one is not welcomed again.

Not built: capturing a window that has moved to another display, WebP pictures, JPG pictures inside Markdown and JSON, the capture
format (C1) and the accessibility rules (C2), which wait on the core.

PDFs are tagged but have not been run through an accessibility checker, and the page numbers, the header and the footer are not
tagged (the export warns about that). The Word and PowerPoint files have not been run through Word's or PowerPoint's own
accessibility checker or read with a screen reader, and Word and PowerPoint use Calibri without embedding it. Not yet run on an ARM64 PC. Not yet run by double-clicking from Explorer. The dark colour
scheme of the web page has not been seen rendered.
`TESTING-TODO.md` lists what only a person can check.

## The window's look (the OpenStage suite's, 2026-11-11)

Express now looks like the other OpenStage programs (OpenStage Author, OpenStage Recorder and OpenExplainer): the same navy bar,
pale page, white panels, icons and way of finding commands, with Express's own colour, the indigo of its icon (`#9CA5FF` on the
navy bar, a deeper `#4E57BC` for filled buttons and the chosen row, white words on it 6.2 to 1). Nothing it does changed; every
command is still there under the same name. What moved:

- **The navy bar** along the top of every screen of the whole window: the icon and the name, **Search** (Ctrl+K), and the screen's
  main buttons: **Start capturing** on Home; **Back to guides**, the guide's title (its first heading) with "Saved" or "Example,
  not saved", **Undo**, **Redo** and **Export** in the editor.
- **The menus** under it hold every command, each with its icon and its keys: **File** (Start capturing, Open a copy, Export,
  Back to guides, Trash), **Edit** (Undo, Redo, Choose all steps, Choose just one step, Deleted steps), **Step** (Add, Duplicate,
  Delete, Move up and down, the step before and after, Edit the step's title, Skip in export and Focused view, each ticked when
  it is on), **Marks** (one item for each of the nine kinds of mark, and Delete mark), **View** (the focused view for every step,
  and the colours: follow Windows, light or dark), **Tools** (Settings) and **Help** (Search for a command, Keyboard keys, About
  and licences). The four buttons Home had for Settings, About, Trash and Open a copy are in these menus now. A command that
  cannot be used now stays in its menu, dimmed and read as unavailable. **F10** goes to the menus; the arrows move along them and
  in them, a letter jumps to an item, Enter does it, Escape goes back; afterwards the keyboard goes back where it was.
- **The steps list** has an **Add** button and a **...** menu (Duplicate step, Delete step, Choose all steps, Choose just one
  step, Deleted steps) in its heading, in place of the four buttons under it. The Deleted steps button is still there under the
  list once something is deleted.
- **The details** on the right are sections that open and close (**Guide**, **Step details**, **Marks**), each a heading with a
  button that says whether it is open. The nine Add buttons for marks are one **Add a mark** menu.
- **Ctrl+K** (or Search) finds any command by its name, its menu or what it is for, with Up, Down and Enter. **Ctrl+/** (Help >
  Keyboard keys) lists every key in groups. Both close with Escape or their Close button and give the keyboard back.
- **Settings** and **Export** are white cards on the page, one for each group. The other screens have a white strip with their
  way back and their heading.
- **The capture bar** keeps its few controls, under a navy strip that says what the capture is doing (a red dot while it
  captures, the pause sign while it is paused, always with the words), with icons on its buttons.

The parts: `crates/openstage-express-app/src/ui/theme.rs` (the colours, each pairing measured by a test), `commands.rs` (every
command's words, icon, keys and menu), `menubar.rs` (the menu bar and the menu buttons, keyboard and screen reader as in the
suite), `shell.rs` (the navy bar, the screen headers, the sections, the command search and the keys list), `icon.rs` and
`uiicons_gen.rs` (the Lucide icons, made by OpenStage Author's `tools/make_ui_icons.py --express`). Tried by the window tests,
which read what a screen reader is told (358 in the window's crate, 910 in all), and in pictures of every screen at full size, at the
smallest window (900 by 560) and in both colour schemes. **Not yet tried by a person, with Narrator or NVDA, or at 200 percent
scaling on a real screen** (see `TESTING-TODO.md`). Switches for pictures: `--menu Edit`, `--search <words>`, `--keys`.

## What to do on Windows (no typing needed)

1. Double-click **`BUILD EXPRESS.bat`**. It checks that Rust is installed (and explains how to install it if not), builds the
   program, and says plainly whether it worked. The first build may ask before downloading libraries.
2. Double-click **`TEST EXPRESS.bat`**. It runs every test, then the rule checks, and says PASS or what failed. It needs Python 3
   for the rule checks. If the checker stops with a Windows error code (not a rule failing) it tries up to three times.
3. Double-click **`EXPORT DEMO.bat`**. It makes a made-up guide and exports it in every format that is built, into a new folder each
   time, and opens it. Open the web page in the `html` folder first.

The OpenStage capture code Express is built on comes from GitHub at one fixed commit (see "Layout on every computer"); the first
build fetches it with the other libraries, after asking.

4. Double-click **`OPEN EXPRESS.bat`**. It builds the program if needed (a few seconds when nothing has changed) and opens the
   window. Press Tab to move between controls and Enter to press one. The example guide ("How to submit an assignment") is a
   card under "Your guides"; opening it shows the editor. "Start capturing" opens the capture bar (see item 6 for what it does).

5. Double-click **`CHECK EXPRESS COMPUTER.bat`**. It looks at the Windows version, the displays, whether pictures of the screen arrive,
   whether the names of clicked things can be found, whether the hotkeys are free and whether there is room for guides. It clicks
   and types nothing.
6. Double-click **`TEST EXPRESS CLICKS.bat`**. It opens a test window, then clicks and types in it by itself for about thirty seconds
   (it waits until you have left the mouse and keyboard alone) while Express captures, and checks the steps. It takes real pictures
   of your screen, so close anything private first.
7. Double-click **`PACK EXPRESS.bat`**. It builds the program and makes the portable folder and zip in the folder `dist` (the program,
   its licence and notices, and a short guide). It never replaces one that is there.
8. Double-click **`MAKE EXPRESS INSTALLER.bat`**. It builds the program and makes one setup file in `dist`
   (`OpenStage-Capture-Express-<version>-x64-setup.exe`) with Inno Setup, a free program that must be installed first (see
   `docs/installer.md`). The setup file, the program file it installs, its shortcuts and its entry in Windows' list of installed
   programs all use the product icon (`assets/icon/OpenCapture_Express.ico`). It installs for one person without needing an
   administrator, and removing it never deletes guides or settings. Double-click **`MAKE SIGNED EXPRESS INSTALLER.bat`** to make the signed setup file in its own folder, `dist\<release label>`; it checks first that signing can work and that the commit is tagged with the release, and asks you to type the release label. Typing `sign` after `MAKE EXPRESS INSTALLER.bat` or `PACK EXPRESS.bat` signs those too (see `docs/installer.md`).

## Decisions

Made by Jason on 2026-10-31, when the kickoff questions were put to him:

| Question | Answer | What it changes |
|---|---|---|
| Where does it live? | A separate folder with its own git repo, not `capture-express/` inside the OpenStage repo (spec D4 is replaced) | This folder (its own repository on GitHub since 2026-11-02) |
| How does it reuse Capture's code? | A path link to the sibling clone at first; since 2026-11-13 a git dependency at one fixed commit | See "Layout on every computer" below |
| Window toolkit? | egui with AccessKit, all Rust (spec D5) | Milestone M5 includes the Narrator and NVDA pass, with Tauri as the fallback |
| First slice? | Capture, edit, **and** PDF, Word and PowerPoint (spec D6, widened) | The first version includes the formats the spec calls S2 |

Made by Jason on 2026-11-01, when asked whether to keep the spec's defaults for its open questions (4 to 12 in section 16): **yes, keep
them.** So the name stays OpenStage Capture Express, a guide stays a folder named *.osguide, typing is read from the field and never
logged key by key, descriptions are plain text with a small Markdown subset, the hotkeys are Ctrl+Shift+F7, F8 and F9, step titles come in
English, German and French, and the link to OpenStage Author, REA and signing stay later decisions. Anything the spec proposed that
the program does not yet do is still to build, not to ask about again. (Changing the hotkeys and the cue sounds were the first of
those to be built after that decision.)
Use an original design and implementation.

## Layout on every computer

The spec is `docs\capture-express\spec.md` in the OpenStage repo (`https://github.com/jasonswrench-beep/openstage-author`, branch
`feature/capture-express`). Express reads OpenStage Capture's crates (drawing, text layout, the edit types) from the shared core
(`https://github.com/jasonswrench-beep/openstage-core`, public) at one fixed tag, `capture-v0.1.0`, named in `Cargo.toml` (a git
dependency with `tag`). Until 2026-11-15 it pinned the same code in OpenStage Author's repository at commit 4c8d23f; the core's copy was
checked file by file against it (the same, line endings aside) and the three lines moved with no change to any code. A clone of this
repository anywhere builds the same capture code that was shipped, with nothing beside it. The first build fetches it with the other
libraries, after asking (`cargo-run.bat`). A change to the capture code is made in the core first and gets a new tag; to move to it,
change the tag in all three lines of `Cargo.toml`, build, run `TEST EXPRESS.bat`, and name the tag in the release notes. Choose a
folder that OneDrive does not sync, and extract each new copy into a new, empty folder.

## The Mac version (6 December 2026, not yet run on a Mac)

Express now builds for Apple-silicon Macs (`aarch64-apple-darwin`, macOS 13 or later). The program and its window are the same; what
Windows did is done by `crates/openstage-express-mac` with the Mac's own frameworks: pictures of the screen through the shared core's
ScreenCaptureKit capture, clicks and keys through a listen-only event tap, the hotkeys through Carbon's `RegisterEventHotKey`, field names
and password detection through the Accessibility API, sounds through NSSound, the folder dialog through NSOpenPanel and the update check
through NSURLSession. The app crate picks the system's crate through `src/os.rs`. Keys are written the Mac's way (Shift+Cmd+F7, Cmd+K),
the settings are kept in `~/Library/Application Support/OpenStage Capture Express/settings.json`, and Arial is read from macOS's own
fonts. The PDF export is not in the Mac version yet (it says so and offers Word). It needs Screen Recording, Accessibility and Input
Monitoring, which `openstage-capture-express check-computer` reports. **Nothing has been run on a Mac yet**: it was checked with
`cargo check` and `cargo clippy --target aarch64-apple-darwin` on Windows; what only a Mac can confirm is in `TESTING-TODO.md`. The
bundle (`OpenStage Capture Express.app`) is built by the scripts in `tools/mac`.

## How the pieces fit

```
crates/
  openstage-express-core/       the guide model, edit operations, undo, saving, smart titles, step builder, drawing, focused view
  openstage-express-export/     HTML, Markdown, JSON, pictures, GIF, the PDF's print page, Word and PowerPoint (with a small ZIP
                                writer); a made-up demo guide; the Roboto font files for the PDF (fonts/)
  openstage-express-windows/    Windows only: the PDF engine (WebView2); the mouse and keyboard hooks, UI Automation, pictures of the
                                screen, hotkeys and the capture run that ties them together; the test window and synthetic input
  openstage-express-mac/        the Mac only: the same jobs with the Mac's frameworks (event tap, Carbon hotkeys, Accessibility,
                                ScreenCaptureKit through the core, NSSound, NSOpenPanel, NSURLSession), permissions and system facts
  openstage-express-app/        the program openstage-capture-express.exe (a window program) and the console build the scripts run: the egui window (Home, the capture bar and the editor, in src/ui,
                                in the OpenStage suite's look: the navy bar, the menus and the command search),
                                the capture bar and the saving of captured steps, the computer check, the click test,
                                and the command-line export demo
docs/guide-format.md            the guide format and the exports: the source of truth, kept equal to the code
CORE-REQUESTS.md                what Express needs from the shared core and does not have yet (C1, C2)
tools/check_rules.py            licence, header, writing-style and script checks
assets/icon/                    the icon pack (SVG, PNG sizes, ICO)
TESTING-TODO.md                 what only a person can check
```

## Rules that shape the code

- Apache-2.0 only. No GPL or AGPL, no FFmpeg, no libuiohook. `tools/check_rules.py` fails the build on a dependency licence
  outside the allowed list.
- No network of its own: no HTTP client, no telemetry. The one request is Help > Check for updates, only when the person chooses
  it, made with Windows' own WinHTTP to GitHub's list of releases (`docs/update-check.md`). The checker fails on known network and
  telemetry crates, and on WinHTTP anywhere but `crates/openstage-express-windows/src/updates.rs`. Exported web pages make no
  outside requests either.
- Accessibility is not optional: every feature works by keyboard and with a screen reader, and nothing traps focus.
- A typing step says which field was typed in (`Type in "Name"`) and does not read the text, unless the person turns "Say which
  field was typed in, not what was typed" off in Settings. Then the text is read from the field when typing ends, never logged key
  by key, and never for a password field: a field that was a password field at the first key or at the end, a password check that
  fails, or focus that moved to another element during the typing all count as a password field. A step never keeps the text in
  a field of its own, and a copy made to share has no clicks, controls or program names in it (the security review of 2026-11-13).
- Nothing is erased by the software. Delete means the trash folder, and only the person's "Empty the trash" deletes files (for a
  whole guide there is no such button: it is moved to a `Trash` folder and the person deletes it in Explorer). An
  export never replaces a file that is already there.
- The format is the source of truth: change `docs/guide-format.md` in the same commit as any code that reads or writes it.
- Use original code, templates, strings, artwork and file formats.
- The words the window says are written in English in the code and go through `tr()`, `trf()`, `k()` or `tt()` (`crates/openstage-express-app/src/i18n`);
  `tools/check_rules.py` fails if a text has no German or French translation or a translation leaves out a place the English has.- Nothing in the program, its words or its documents describes it as an alternative to a named product or compares it with one.
- Anything Jason runs is a double-clickable `.bat`. Never say something works that has only compiled.

For developers, in a shell: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
`cargo test --workspace`, `python -I tools/check_rules.py`. `python -I tools/check_rules.py --write-third-party` regenerates
`THIRD-PARTY.md`. (On a PC whose processor makes Python crash unpredictably, run these pinned to the efficiency cores.)

## The icon

`assets/icon` holds the icon pack Jason supplied on 2026-10-31: a navy tile with an indigo viewfinder and a rounded lowercase e.
It replaces the earlier capital E icon, which is no longer used. The SVG's title text contains an em dash; the file is kept
exactly as supplied. The pack's `README.txt` says it was checked without a vector drawing program or Windows itself, so how the `.ico`
looks in Windows, and how the e reads at 16 pixels, are still to be checked by eye.

## Shared pieces and what counts as installed

The OpenStage and Prism apps follow one rule for finding things on the computer:

- **Shared pieces live in one fixed folder each, directly under `%ProgramData%`** (found with Windows' known-folder call, not from the environment): the GPU Voice Pack in `%ProgramData%\GPU Voice Pack`, and voice models (speech recognition, voice detection, speaker models and voices) in `%ProgramData%\Voice Models`. Every app and both hubs (OpenStage Hub and Prism Hub) look for them there and nowhere else. A piece counts as installed only when its files are there and its folder can be changed only by the account that installed it, SYSTEM and the Administrators.
- **Apps are found where they are installed**: in Windows' installed apps list, or in the app's own per-user folder (`%LOCALAPPDATA%\<app name>`). Never on `PATH`.
- **Runtimes ship inside the app's own installer** (Node.js, Python, a speech engine). Nothing has to be installed separately, and an installed app never falls back to a copy it finds on `PATH`.

OpenStage Capture Express uses no shared pieces and needs no runtime beyond Windows' own WebView2.

## Licence

Apache License 2.0. See `LICENSE` and `NOTICE`.
