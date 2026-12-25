#!/bin/sh
# Build anki-tui and install it for the current user. Nothing outside your home is touched.
#
#   ./install.sh                          find the Anki profile, use the system's `anki` library
#   ./install.sh --profile DIR            use this profile folder (the one with collection.anki2)
#   ./install.sh --venv [ANKI_VERSION]    put the `anki` library in a private virtualenv
#   ./install.sh --uninstall              remove the program (your cards and settings stay)
set -eu
cd "$(dirname "$0")"
bin="$HOME/.local/bin/anki-tui"
lib="$HOME/.local/lib/anki-tui"
desktop="${XDG_DATA_HOME:-$HOME/.local/share}/applications/anki-tui.desktop"
config="${XDG_CONFIG_HOME:-$HOME/.config}/anki-tui/config.sh"
data="${XDG_DATA_HOME:-$HOME/.local/share}/Anki2"
fail() { echo "install.sh: $*" >&2; exit 1; }

profile="" venv="" version=""
while [ $# -gt 0 ]; do
    case "$1" in
        --profile) [ $# -gt 1 ] || fail "--profile needs a folder"; profile=${2%/}; shift 2 ;;
        --venv) venv=1; shift
            case "${1:-}" in [0-9]*) version="==$1"; shift ;; esac ;;
        --uninstall)
            rm -f "$bin" "$desktop" "$lib/anki-tui"
            rm -rf "$lib/venv"
            rmdir "$lib" 2>/dev/null || true
            echo "Removed. Settings are still in $config"
            exit 0 ;;
        *) fail "unknown option: $1 (see the top of this file)" ;;
    esac
done

command -v cargo >/dev/null || fail "Rust is missing: https://rustup.rs"
command -v python3 >/dev/null || fail "Python 3 is missing"

if [ -z "$profile" ] && [ ! -f "$config" ]; then
    found=0
    for file in "$data"/*/collection.anki2; do
        [ -f "$file" ] || continue
        found=$((found + 1))
        profile=${file%/collection.anki2}
    done
    [ "$found" -ne 0 ] || fail "no Anki profile in $data: open Anki once, or use --profile DIR"
    if [ "$found" -gt 1 ]; then
        echo "More than one Anki profile; choose one with --profile:" >&2
        for file in "$data"/*/collection.anki2; do echo "  ${file%/collection.anki2}" >&2; done
        exit 1
    fi
fi
[ -z "$profile" ] || [ -f "$profile/collection.anki2" ] || fail "no collection.anki2 in $profile"
case "$profile" in *\'*) fail "the profile path contains a quote, which config.sh cannot hold" ;; esac

python=$(command -v python3)
if [ -n "$venv" ]; then
    mkdir -p "$lib"
    python3 -m venv "$lib/venv"
    "$lib/venv/bin/pip" install --quiet "anki$version" PyQt6
    python="$lib/venv/bin/python3"
fi
"$python" -c 'from anki.collection import Collection' 2>/dev/null ||
    fail "$python has no 'anki' library: run ./install.sh --venv VERSION, with the version of your Anki"
echo "anki library: $("$python" -c 'from importlib.metadata import version as v
try: print(v("anki"))
except Exception:
    from anki.buildinfo import version; print(version)')  (it should match your Anki)"
"$python" -c 'import PyQt6.QtGui' 2>/dev/null ||
    echo "note: PyQt6 is missing, so copy and paste will not reach other programs"

cargo build --release --locked
mkdir -p "$lib" "$(dirname "$bin")" "$(dirname "$desktop")" "$(dirname "$config")"
install -m755 target/release/anki-tui "$lib/anki-tui"
install -m755 packaging/anki-tui "$bin"
if [ -f "$config" ]; then
    echo "Settings kept: $config"
    [ -z "$profile" ] || echo "note: --profile does not change them; edit ANKI_TUI_PROFILE there"
else
    sed -e "s|@PROFILE@|$(printf '%s' "$profile" | sed 's/[&|\\]/\\&/g')|" \
        -e "s|@PYTHON@|$python|" packaging/config.sh > "$config"
    echo "Settings: $config"
fi
sed "s|@BIN@|$bin|" packaging/anki-tui.desktop > "$desktop"
echo "Installed. Close Anki, then run: anki-tui"
case ":$PATH:" in *":$HOME/.local/bin:"*) ;; *) echo "note: add ~/.local/bin to your PATH" ;; esac
