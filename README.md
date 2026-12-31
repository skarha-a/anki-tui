# anki-tui (fork)

Study, edit and search your **real Anki collection** from the terminal. Scheduling, undo,
templates and sync are done by Anki's own library; this program draws them with Rust and
[ratatui](https://ratatui.rs).

This is a fork of [kenis1108/anki-tui](https://github.com/kenis1108/anki-tui), which provided the
base: official scheduler, deck list, reviews, statistics and AnkiWeb sync. Its original documentation is in
[English](docs/README.upstream.en.md) and [Chinese](docs/README.upstream.zh.md).

> [!WARNING]
> - **It works on your real cards.** Make a backup first: in Anki, *File › Export › Anki
>   Collection Package (.colpkg)*.
> - **Anki and anki-tui cannot be open together.** The collection allows one program at a time. If Anki
>   is open, anki-tui offers to close it.
> - **The interface is in English and Italian.** It follows the system language; you can choose one
>   in the settings (`,`). Rare technical errors are only in English.
> - It is a personal project, written with the help of an AI assistant (Claude), developed and used on
>   **Linux, KDE Plasma and Konsole**. Other setups are untested.

## Contents

[What it looks like](#what-it-looks-like) ·
[What this fork changes](#what-this-fork-changes) ·
[Install](#install) ·
[Settings](#settings) ·
[How to use it](#how-to-use-it) ·
[How it is made](#how-it-is-made) ·
[Limits](#limits) ·
[Troubleshooting](#troubleshooting) ·
[Development](#development) ·
[Credits and licence](#credits-and-licence)

## What it looks like

These are real screenshots, taken with a small invented collection. Font, colours and transparency come from the
terminal's profile, so on your computer it takes the look of your own terminal. Click a picture to see it larger.

**Decks**, with today's cards and the review heatmap:

![Deck list with new, learning and review counts, and the review heatmap below it](docs/screenshots/decks.webp)

**Study.** Only the card is on screen. Clozes open one at a time, then come the four answers with their intervals:

| Question | Answer |
|---|---|
| ![A cloze card with a picture and one gap still covered](docs/screenshots/question.webp) | ![The same card with the answer, the extra field, the tags and Again, Hard, Good, Easy](docs/screenshots/answer.webp) |

**Deck options.** Press `o`: Anki's own options, each with its explanation. `F10` has the commands for presets and FSRS:

| Options | Commands |
|---|---|
| ![The options of a deck by section, with the explanation of the chosen row at the bottom](docs/screenshots/options.webp) | ![A menu over the options: save, optimize the FSRS parameters, new, copy and rename preset, default value](docs/screenshots/options-menu.webp) |

**Collection and card history.** Press `c` in the deck list, `i` while studying:

| Collection | Card info |
|---|---|
| ![Menu with import, backup, restore, and the checks of database, media and empty cards](docs/screenshots/collection.webp) | ![Dates, interval, stability and difficulty of a card, then the list of its reviews](docs/screenshots/card-info.webp) |

**Editor.** Press `e` while studying: the note opens in a second window, here placed beside the first by a tiling window manager:

![On the left the card being studied, on the right the editor with formatting bar, fields, picture and tags](docs/screenshots/editor.webp)

**Browser.** Search, sidebar, sortable columns and the note ready to edit:

![Browser with menus, sidebar, list of cards and editor of the selected note](docs/screenshots/browser.webp)

**FSRS menu**, inside the browser:

![The FSRS menu open, with easy days, reschedule, break, postpone and advance](docs/screenshots/fsrs.webp)

## What this fork changes

| | Original | This fork |
|---|---|---|
| **Collection** | Its own copy, kept equal through AnkiWeb | Can open the desktop profile directly: same cards, same history, no second copy |
| **Edit and add** | A form inside the program | A separate terminal window with formatting, colours, lists, cloze, pictures, audio, formulas, HTML, tags, fields, card templates and preview |
| **Search** | A list with search | A separate window modelled on Anki's browser: menus, sidebar, sortable columns, built-in editor, multiple selection, right click |
| **Several windows** | One | As many as you like; they share data and undo, and a change in one appears in the others |
| **Cards** | Drawn from the top, with a title and frames | Only the card on screen. It moves inside the middle of the screen at every question, to spare OLED panels |
| **Cloze** | Shown all together | Revealed one at a time, if you want |
| **Pictures** | Kitty protocol | Also full resolution in Konsole; enlarged under the mouse, full screen with a click |
| **Mouse** | – | Everywhere |
| **Undo** | – | `Ctrl+Z`, Anki's own undo |
| **New cards today** | Permanent deck limit | Also one more or one less, only for today and for that deck |
| **Deck options** | New cards and reviews per day | Anki's options, with its own names and explanations: presets, limits, steps, order, burying, FSRS with its optimizer, easy days |
| **While studying** | – | Suspend, bury, flag, mark, delete, and the history of the card |
| **Import, backups, checks** | – | `.apkg`, `.colpkg` and text files; make and restore backups; check database, media and empty cards |
| **AnkiConnect** | – | Scripts keep working while anki-tui is open, if you have the add-on |
| **FSRS Helper** | – | Its tools in a menu, if you have the add-on |
| **Review heatmap** | – | Under the deck list |
| **Language** | English | English or Italian, like the system or chosen by you |

Two keys were removed from the deck list on purpose, `f` (reset cards) and `d` (delete deck):
they are easy to press by mistake, above all with a controller. Deleting is now `Delete`.

## Install

### What you need

| | Why |
|---|---|
| **Linux** | The windows talk through a Unix socket, and the installer follows Linux folders |
| **Rust** (`cargo`) | To build it: [rustup.rs](https://rustup.rs) |
| **Python 3** with the **`anki`** library | The real Anki engine. Same version as your Anki |
| **PyQt6** for that Python | Copy and paste with other programs. Optional |
| **Konsole** | The separate windows. Without it they open one at a time in the same terminal |
| **mpv** | Audio on cards and answer sounds. Optional |
| **PipeWire** (`pw-record`) and **ffmpeg** | Recording audio in the editor. Optional |

Several distributions ship Anki with the system's Python, and then the library is already there. Check:

```sh
python3 -c 'from anki.collection import Collection; print("ok")'
```

### Steps

1. Open Anki, read its version in *Help › About*, make a backup, and **close it**.
2. Download and install:

   ```sh
   git clone https://github.com/skarha-a/anki-tui
   cd anki-tui
   ./install.sh
   ```

   If the check above failed (for example with the Anki from the official website or from Flatpak),
   let the installer put the library in a private folder, in the version of your Anki:

   ```sh
   ./install.sh --venv 25.9.2     # your version here
   ```

   With more than one profile, or a profile in an unusual place, name it:

   ```sh
   ./install.sh --profile ~/.local/share/Anki2/Name
   ```

   The two options can be used together.
3. Run it:

   ```sh
   anki-tui            # in the terminal you are in
   anki-tui --window   # in a full-screen Konsole of its own
   ```

   `--window` is also in the application menu as **anki-tui**. On a scaled Wayland screen it is the
   better choice: pictures stay sharp.

> [!IMPORTANT]
> Use an `anki` library with the **same version** as your Anki. A newer one can upgrade the
> collection to a format that the older program no longer opens.

### What gets installed

| File | |
|---|---|
| `~/.local/lib/anki-tui/` | The program, and the private Python library with `--venv` |
| `~/.local/bin/anki-tui` | The launcher |
| `~/.local/share/applications/anki-tui.desktop` | The menu entry |
| `~/.config/anki-tui/config.sh` | Your settings; updates never change it |

**Update:** `git pull && ./install.sh` (add `--venv VERSION` again if you used it).
**Remove:** `./install.sh --uninstall`. Your cards and settings stay.

## Settings

### Language

anki-tui starts in Italian on an Italian system and in English on any other. To choose, press `,` in the
deck list, or open the last menu of the browser (*Help › Language*): *Same as the system*,
*Italiano* or *English*. It changes at once, in the other open windows too, and the choice is kept in
`~/.config/anki-tui/language`. The undo history starts again when the language changes, because Anki reads its own texts when
it opens the collection.

The system language is the one of the variables `LC_ALL`, `LC_MESSAGES`, `LANG` and `LANGUAGE`, in the usual order.

### Everything else

The other settings are in `~/.config/anki-tui/config.sh`, one `NAME=value` per line.

| Name | Meaning | Default |
|---|---|---|
| `ANKI_TUI_PROFILE` | Anki profile: the folder with `collection.anki2`. Empty = a separate collection, as in the original | found by the installer |
| `ANKI_TUI_PYTHON` | Python that has the `anki` library | found by the installer |
| `ANKI_TUI_IMG` | Brightness of the pictures, 0.05–1 | `1` |
| `ANKI_TUI_ZOOM` | Size of the pictures, 0.25–8 | `1`; with `--window`, the screen scale |
| `ANKI_TUI_SOUNDS` | Folder with the subfolders `again`, `hard`, `good`, `easy`, `graduate`, `suspended`, `finish.deck`. After an answer it plays a random file from the right one | none |
| `ANKI_TUI_COLORS` | Text colours of the editor, `Name=#rrggbb,Name=#rrggbb` | six colours |
| `ANKI_TUI_FSRS` | Folder of the FSRS Helper add-on | `addons21/759844606` beside the profile |
| `ANKI_TUI_CONNECT` | Folder of the AnkiConnect add-on. Empty = off | `addons21/2055492159` beside the profile |
| `ANKI_TUI_SCALA` | Screen scale used by `--window` | from `kscreen-doctor` |

Font, text colour, background and transparency come from your terminal profile.

## How to use it

### Decks

| Key | |
|---|---|
| `↑` `↓` | Choose a deck |
| `←` `→` | Close / open its subdecks |
| `Enter`, `Enter` | Open the deck, then study |
| `Ctrl+↑` `Ctrl+↓` | One more / one less new card, only today and only in this deck |
| `a` | Add notes (window) |
| `b` | Search the cards (window) |
| `s` | Statistics |
| `o` | All the options of the deck: presets, limits, steps, order, FSRS, easy days… see [below](#deck-options) |
| `c` | Collection: import `.apkg` `.colpkg` `.csv`, backups, checks; see [below](#collection) |
| `n` / `r` / `Delete` | New deck / rename / delete |
| `y` | Sync with AnkiWeb |
| `Ctrl+Z` | Undo |
| `,` | Settings: language |
| `?` / `q` | Help / quit |

### Study

| Key | |
|---|---|
| `→` / `←` | Reveal the next cloze / cover it again |
| `Space` or `Enter` | Show the answer; again, answer *Good* |
| `1` `2` `3` `4` | *Again*, *Hard*, *Good*, *Easy* |
| `↑` `↓` or wheel | Scroll a long card |
| Mouse over a picture | Enlarge it; a click shows it full screen |
| `Ctrl+Z` or `u` | Undo the last answer |
| `e` | Edit this note (window) |
| `b` | Show this card in the browser (window) |
| `Ctrl+↑` `Ctrl+↓` | One more / one less new card today |
| `m` | Play the audio again |
| `s` / `-` | Suspend / bury the card until tomorrow (`!` / `=`: the whole note) |
| `f` / `*` | Flag / mark the note |
| `i` | History of the card |
| `Delete` | Delete the note, after a question |
| `d` or `Esc` | Back to the decks |

`f` opens the list of flags; the same flag again removes it. What you suspend, bury or delete comes back with `Ctrl+Z`.

### Deck options

`o` in the deck list. They are Anki's own options, saved where Anki keeps them; the timers and audio settings at the
end only have an effect in Anki. A dot marks what you changed.

| Key | |
|---|---|
| `↑` `↓`, `Page Up` `Page Down` | Choose a row |
| `Tab` / `Shift+Tab` | Next / previous section |
| `←` `→` or `Space` | Change a choice or a switch; `Enter` lists the choices |
| Typing | Changes numbers and texts. Learning steps are written like `30s 10m 2h 1d` |
| `F1` | Explanation of the row |
| `F10` | Save, save for the subdecks too, optimize FSRS parameters, make, copy, rename or delete a preset, back to the default value |
| `Ctrl+S` | Save and close |
| `Esc` | Close; with unsaved changes it asks first |

A preset is shared: a change counts for **every deck that uses it**, and the first row says how many they are. The limits
marked *this deck* and *today only* are not shared. `Ctrl+Z` in the deck list undoes a save, unless you deleted a preset.

### Collection

`c` in the deck list.

| Entry | |
|---|---|
| **Import a file** | Decks (`.apkg`), whole collections (`.colpkg`) and text (`.csv`, `.tsv`, `.txt`). `↓` chooses among the files found in your download, desktop and document folders. For text you choose note type, deck, separator, and which column goes in which field |
| **Make a backup now** | In the profile's `backups` folder, like Anki's |
| **Restore a backup** | Puts the whole collection back as it was. The present one is saved first |
| **Check the database** | Anki's own check and repair |
| **Check images and audio** | Unused and missing files. Unused ones go to Anki's trash, from which they can be put back |
| **Look for empty cards** | Shows how many there are, and deletes them if you confirm |

> [!IMPORTANT]
> Importing a `.colpkg` and restoring a backup **replace everything**, reviews too. After that anki-tui does not sync until
> you restart it; do the first sync from Anki, which asks which copy to keep.

### Editing and adding notes

Changes to an existing note are saved by themselves, also when the terminal is closed abruptly.
Every button of the bar can be clicked.

| Key | |
|---|---|
| `Tab` / `Shift+Tab` | Next / previous field, then tags |
| `Ctrl+B` `Ctrl+I` `Ctrl+U` | Bold, italic, underline |
| `Alt+↑` / `Alt+↓` | Superscript / subscript |
| `F7` / `F8` | Last text colour / choose one |
| `Ctrl+R` | Remove the formatting |
| `Alt+C` / `Alt+S` | Cloze with a new number / with the same number |
| `F3` / `F5` | Attach a file / record audio |
| `Ctrl+T` | Formulas (MathJax, LaTeX) |
| `Alt+H` | HTML of the field |
| `Alt+P` | Preview |
| `Ctrl+L` | Card templates |
| `Ctrl+Z` | Undo |
| `Esc` | Save and close |

Only while adding: `Ctrl+S` or `Ctrl+Enter` adds the note, `Ctrl+N` chooses the note type, `Ctrl+D`
the deck, `F9` keeps a field after adding, `Ctrl+H` shows what you added.

### Browser

Type a search as in Anki (`deck:History is:due`), then `Enter`. `F10` opens the menus, a right click
the card menu, `F1` the list of all keys. A click on the sidebar searches, `Ctrl`+click adds to the
search; a click on a column title sorts.

| Menu | What is inside |
|---|---|
| **Edit** | Undo, redo, select all, select notes, invert, filtered deck, save this search |
| **Notes** | Add, copy, duplicate, export, add and remove tags, mark, change note type, find duplicates, find and replace, delete |
| **Cards** | Change deck, set due date, grade now, reset, reposition, suspend, bury, flags, card info |
| **Go** | Search, sidebar, list, note, previous and next card |
| **View** | Cards or notes, columns, preview, show or hide sidebar and editor |
| **FSRS** | See below |
| **Help** | Keys and search syntax, language |

### FSRS menu

It needs [FSRS Helper](https://ankiweb.net/shared/info/759844606) installed in Anki, except for the
first entry. `Ctrl+Z` undoes the changes to the cards.

| Entry | |
|---|---|
| **Easy days of the week** | Easy days of each preset: *Normal*, *Reduced*, *Minimum* |
| **Easy days on specific dates** | Move cards away from chosen dates, such as an exam |
| **Apply easy days now** | Move the cards already scheduled, too |
| **Reschedule…** | Recent cards, all of them, or the selected ones |
| **Schedule a break** | Move reviews after a break and spread them |
| **Postpone / Advance** | Move some cards later / bring them forward |
| **Limit reviews per day** | Move reviews above a daily maximum (*Flatten*) |
| **Spread sibling cards** | Keep cards of the same note apart |

Easy days and Anki's load balancer work during normal reviews without any of this: answers go
through Anki's own scheduler.

### Sync

Press `y`. The first time it asks for your AnkiWeb account; the password goes to Anki's login and
only the key it returns is stored, in anki-tui's data folder. Once signed in, it also syncs when it starts and before it
closes. With a desktop profile, a full upload or download has to be done from Anki.

## How it is made

```
 anki-tui            anki-tui --browser     anki-tui --modifica      Rust windows, one
 (decks, study)      (search)               (editor)                 terminal each
        │                   │                      │
        └──────── JSON lines on a Unix socket ─────┘
                            │
                  one Python process                                 Anki's `anki` library
                            │
                  collection.anki2 + media                           your Anki profile
```

- **One owner.** The first window starts a Python process, which is the only one to open the collection. The
  others connect to its socket in `$XDG_RUNTIME_DIR/anki-tui/`. When the last window closes, the
  process ends and the collection is free for Anki.
- **Anki does the work.** Queues, answers, intervals, templates, search, undo and sync are calls to
  Anki's library, never SQL that rewrites cards.
- **Changes travel.** Windows ask the process several times a second whether something changed, and redraw if so.
- **Text without losses.** The editor reads a field's HTML into pieces and writes back what it does not
  know unchanged, so opening and closing a note does not alter it.
- **Add-on code is not copied.** The FSRS menu runs the add-on you have installed, with stand-ins for its desktop
  windows; AnkiConnect works the same way.

| File | |
|---|---|
| `src/main.rs`, `src/ui/mod.rs` | Start-up, main loop |
| `src/ui/decks.rs`, `study.rs`, `face.rs` | Decks, reviews, drawing of the card |
| `src/ui/preset.rs`, `tools.rs` | Deck options; import, backups and checks |
| `src/ui/window.rs` | The separate windows |
| `src/ui/editor.rs`, `rich.rs`, `clipboard.rs` | Editor, formatted text, clipboard |
| `src/ui/browser.rs`, `widgets.rs` | Browser; menus and forms |
| `src/lang.rs` | Language: every text has its two versions side by side in the code |
| `src/media_view.rs`, `white.rs`, `labels.rs` | Pictures and audio; white paper made transparent and names placed on the picture, for cards with columns |
| `src/anki_backend.rs` | Connection to the Python process |
| `scripts/anki_backend.py`, `anki_windows.py`, `anki_options.py`, `anki_tools.py` | The Python process |
| `packaging/`, `install.sh` | Launcher, settings, menu entry, installer |

The Python scripts are compiled into the program: at run time only the `anki` library is needed.

## Limits

- Card CSS is not a web page in a terminal: fonts, sizes, animations and JavaScript are not shown.
  Formulas appear as source text.
- Cloze-by-cloze reveal and the moving card work with any note type; the finest layout was made
  for cards with one main text and an extra field.
- No image occlusion editor. AnkiConnect, if you have the add-on, answers while anki-tui is open too, except for
  sync and the commands that move Anki's windows.
- No statistics graphs and no custom study. Filtered decks can be made from the browser, but not rebuilt or emptied.
- FSRS Helper's automatic actions (after a sync, after each review) and its statistics are not run.
- `Ctrl+Shift+C` belongs to Konsole, so cloze is `Alt+C`.
- Undo history does not pass between Anki and anki-tui.

## Troubleshooting

| Problem | |
|---|---|
| *“Anki is open…”* | Anki is using the collection: press `Enter` and anki-tui closes it, then goes on. Without the AnkiConnect add-on, close it yourself. If it is already closed, look for a window of anki-tui still open |
| `No module named 'anki'` | `./install.sh --venv VERSION`, then set `ANKI_TUI_PYTHON="$HOME/.local/lib/anki-tui/venv/bin/python3"` in `config.sh` if the file already existed |
| Pictures are made of blocks | Your terminal shows no pictures. Konsole, Kitty and WezTerm do. Inside `tmux` they do not work, and the start takes about three seconds: wait for the deck list before pressing keys |
| Pictures are blurred on a scaled screen | Start it with `anki-tui --window` |
| Paste brings nothing from other programs | Install PyQt6 for the Python in `ANKI_TUI_PYTHON` |
| No FSRS tools | Install FSRS Helper in Anki, or set `ANKI_TUI_FSRS` to its folder |

## Development

```sh
cargo test
python3 -m unittest discover -s scripts -p 'test_*.py'
```

Never try things on your own cards. Copy the profile and point to the copy:

```sh
cp -r ~/.local/share/Anki2/Name /tmp/anki-test
ANKI_TUI_PROFILE=/tmp/anki-test cargo run --release
```

## Credits and licence

- [kenis1108/anki-tui](https://github.com/kenis1108/anki-tui): the original program.
- [Anki](https://github.com/ankitects/anki), by Ankitects and contributors, does the real work. This project
  is not affiliated with Anki. The `anki` library is a separate dependency under its own licence (AGPL-3.0-or-later).
- [FSRS Helper](https://github.com/open-spaced-repetition/fsrs4anki-helper): used if installed, not
  included.

The original project declares the **MIT** licence in `Cargo.toml` and has no separate licence file. The
changes made here are offered under the same licence.
