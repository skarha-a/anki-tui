# ruff: noqa: F821
"""Second half of the helper (joined to anki_backend.py): the shared server, the browser and
editor windows, and what some desktop add-ons do (daily scores file, heatmap)."""

import importlib.util
import os
import selectors
import socket
import types
from collections import Counter

from anki.collection import SearchNode
from anki.utils import ids2str

FLAGS = (
    ["Nessuna", "Rossa", "Arancione", "Verde", "Blu", "Rosa", "Turchese", "Viola"],
    ["None", "Red", "Orange", "Green", "Blue", "Pink", "Turquoise", "Purple"],
)


def flags() -> list[str]:
    return FLAGS[0] if italian() else FLAGS[1]


# ------------------------------------------------------------------ daily scores (add-on)


class Scores:
    """Runs the user's own `anki_plasma_stats` add-on code, so the formula exists only once.
    Folder in ANKI_TUI_STATS; without it nothing is written."""

    def __init__(self, col, path: str):
        self.module = None
        self.due = None  # when to write
        self.full = False
        folder = os.environ.get("ANKI_TUI_STATS", "")
        if not folder or not Path(folder, "__init__.py").is_file():
            return

        class Anything:
            """Stands for hooks and timers: accepts every call."""

            def __init__(self, *_):
                pass

            def __getattr__(self, _name):
                return Anything()

            def __call__(self, *_args, **_kwargs):
                return Anything()

        aqt = types.ModuleType("aqt")
        aqt.gui_hooks = Anything()
        aqt.mw = types.SimpleNamespace(col=col, pm=types.SimpleNamespace(name=Path(path).parent.name))
        qt = types.ModuleType("aqt.qt")
        qt.QTimer = Anything
        sys.modules["aqt"], sys.modules["aqt.qt"] = aqt, qt
        try:
            spec = importlib.util.spec_from_file_location("anki_plasma_stats", f"{folder}/__init__.py")
            module = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(module)
            self.module = module
            self.soon(True)
        except Exception as error:
            print("scores:", repr(error), file=sys.stderr)

    def soon(self, full: bool) -> None:
        if self.module:
            self.full = self.full or full
            self.due = time.monotonic() + 1.5

    def write(self, closing: bool = False) -> None:
        if self.module and (self.due is not None or closing):
            full, self.full, self.due = self.full, False, None
            try:
                self.module.export(full=full, fp=closing, check=full)
            except Exception as error:
                print("scores:", repr(error), file=sys.stderr)


# ------------------------------------------------------------------ AnkiConnect (add-on)


class Connect:
    """Answers on AnkiConnect's port with the user's own add-on code, so scripts and the MCP
    server work the same with Anki or with this program open. Folder in ANKI_TUI_CONNECT.
    The parts that move Anki's windows are refused."""

    def __init__(self, server):
        self.addon, self.timers, self.retry = None, [], 0.0
        self.server = server
        folder = Path(os.environ.get("ANKI_TUI_CONNECT") or "/nonexistent")
        if not (folder / "web.py").is_file():
            return
        meta = folder / "meta.json"
        meta = json.loads(meta.read_text()) if meta.is_file() else {}
        if meta.get("disabled"):
            return
        config = {**json.loads((folder / "config.json").read_text()), **(meta.get("config") or {})}
        if os.environ.get("ANKI_TUI_CONNECT_PORT"):
            config["webBindPort"] = int(os.environ["ANKI_TUI_CONNECT_PORT"])
        from anki.buildinfo import version

        connect = self

        class Window:
            """What the add-on needs of Anki's main window."""

            reviewer, state = None, "deckBrowser"
            pm = types.SimpleNamespace(name=Path(server.path).parent.name)
            addonManager = types.SimpleNamespace(
                getConfig=lambda _name: dict(config), writeConfig=lambda *_: None
            )
            col = property(lambda _self: server.col)

            def reset(self):
                pass

        class Timer:
            def __init__(self):
                self.timeout = types.SimpleNamespace(connect=lambda _call: None)

            def start(self, _delay):
                pass  # the server's own loop calls `advance`

            @staticmethod
            def singleShot(delay, call):
                connect.timers.append((time.monotonic() + delay / 1000, call))

        def module(name, **values):
            made = types.ModuleType(name)
            made.__dict__.update(values)
            return made

        box = types.SimpleNamespace(critical=lambda *_: None)
        self.fakes = {
            "aqt": module(
                "aqt", appVersion=version, mw=Window(),
                gui_hooks=types.SimpleNamespace(profile_will_close=[]),
                dialogs=types.SimpleNamespace(_dialogs={}),
            ),
            "aqt.qt": module("aqt.qt", Qt=None, QTimer=Timer, QMessageBox=box, QCheckBox=None),
            "aqt.editor": module("aqt.editor"),
            "aqt.operations": module("aqt.operations", on_op_finished=lambda *_: None),
        }
        self.fakes["aqt"].editor = self.fakes["aqt.editor"]
        self.fakes["aqt"].operations = self.fakes["aqt.operations"]
        self.fakes["aqt"].qt = self.fakes["aqt.qt"]
        name = "anki_connect_addon"
        spec = importlib.util.spec_from_file_location(
            name, folder / "__init__.py", submodule_search_locations=[str(folder)]
        )
        package = importlib.util.module_from_spec(spec)
        sys.modules[name] = package
        try:
            self.inside(lambda: spec.loader.exec_module(package))
        except Exception as error:
            print("connect:", repr(error), file=sys.stderr)
            return
        self.addon = package.ac
        answer, permission = self.addon.handler_async, self.addon.permission

        def refuse_windows(request, *args, **kwargs):
            action = request.get("action") if isinstance(request, dict) else None
            if isinstance(action, str) and (action.startswith("gui") or action in ("sync", "loadProfile")):
                error = (
                    f"{action}: non disponibile con anki-tui aperto (per sincronizzare: tasto y)"
                    if italian() else f"{action}: not available while anki-tui is open (to sync: key y)"
                )
                return package.completed({"result": None, "error": error})
            return answer(request, *args, **kwargs)

        self.addon.handler_async = self.addon.server.handler = refuse_windows
        self.addon.permission = lambda origin, allowed: (
            permission(origin, True) if allowed else {"permission": "denied"}
        )

    def inside(self, call):
        """The add-on imports `aqt` while it runs; other add-ons here have their own."""
        before = {name: sys.modules.get(name) for name in self.fakes}
        sys.modules.update(self.fakes)
        try:
            return call()
        finally:
            for name, old in before.items():
                if old is None:
                    del sys.modules[name]
                else:
                    sys.modules[name] = old

    @property
    def socket(self):
        return self.addon.server.sock if self.addon and self.addon.timer else None

    def wait(self):
        """Seconds until there is something to do; None: only when somebody connects."""
        if not self.addon:
            return None
        if self.addon.server.clients:
            return 0.005
        if self.timers:
            return max(0.0, min(t for t, _ in self.timers) - time.monotonic())
        return None if self.addon.timer else 5.0

    def advance(self) -> None:
        if not self.addon:
            return
        if not self.addon.timer:  # the port was taken
            if time.monotonic() > self.retry:
                self.retry = time.monotonic() + 5
                self.inside(self.addon.startWebServer)
            return
        self.inside(self.steps)

    def steps(self) -> None:
        self.addon.server.advance()
        now = time.monotonic()
        ready = [call for t, call in self.timers if t <= now]
        self.timers = [entry for entry in self.timers if entry[0] > now]
        for call in ready:
            try:
                call()
            except Exception as error:
                print("connect:", repr(error), file=sys.stderr)

    def close(self) -> None:
        if self.addon:
            self.addon.server.close()


# ------------------------------------------------------------------ shared server


class Client:
    def __init__(self, sock):
        self.sock = sock
        self.pending = b""
        self.changed = False
        self.note = 0  # note open in this window, and the X11 id of its terminal
        self.window = 0


def bring_forward(window: int) -> None:
    """Give the focus to a terminal window (X11/XWayland), as a task bar does."""
    import ctypes

    x11 = ctypes.CDLL("libX11.so.6")
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XInternAtom.restype = ctypes.c_ulong
    x11.XInternAtom.argtypes = [ctypes.c_void_p, ctypes.c_char_p, ctypes.c_int]
    x11.XDefaultRootWindow.restype = ctypes.c_ulong
    x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
    x11.XSendEvent.argtypes = [
        ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_long, ctypes.c_void_p,
    ]
    x11.XCloseDisplay.argtypes = [ctypes.c_void_p]

    class Message(ctypes.Structure):
        _fields_ = [
            ("type", ctypes.c_int), ("serial", ctypes.c_ulong), ("send_event", ctypes.c_int),
            ("display", ctypes.c_void_p), ("window", ctypes.c_ulong), ("message", ctypes.c_ulong),
            ("format", ctypes.c_int), ("data", ctypes.c_long * 5), ("room", ctypes.c_long * 24),
        ]

    display = x11.XOpenDisplay(None)
    if display:
        message = Message(type=33, window=window, format=32)
        message.message = x11.XInternAtom(display, b"_NET_ACTIVE_WINDOW", 0)
        message.data[0] = 2
        root = x11.XDefaultRootWindow(display)
        x11.XSendEvent(display, root, 0, (1 << 19) | (1 << 20), ctypes.byref(message))
        x11.XCloseDisplay(display)


# They change only what the window itself shows.
QUIET = {"select_deck", "set_collapsed", "browser_state", "browser_search", "browser_rows", "create_backup"}


class Server:
    """The only process that opens the collection. All windows talk to it (one JSON object per
    line), so they share data and undo. It ends when the last window is closed."""

    def __init__(self, path: str, address: str):
        self.path = path
        self.address = address
        self.col = None
        self.scores = None
        self.clients: dict = {}
        self.released_by = None
        self.connect = None

    def open(self):
        if self.col is None:
            self.col = Collection(self.path)
            # Same rotating backups as Anki Desktop (interval/limits from its preferences).
            backups = Path(self.path).parent / "backups"
            if backups.is_dir():
                self.col.create_backup(
                    backup_folder=str(backups), force=False, wait_for_completion=False
                )
            self.scores = Scores(self.col, self.path)
            if self.connect is None:
                self.connect = Connect(self)
        return self.col

    def close(self) -> None:
        if self.col is not None:
            self.scores.write(closing=True)
            self.col.close()
            self.col = self.scores = None

    def listen(self) -> bool:
        os.makedirs(os.path.dirname(self.address), mode=0o700, exist_ok=True)
        probe = socket.socket(socket.AF_UNIX)
        try:
            probe.connect(self.address)
            return False  # another server is already there
        except OSError:
            pass
        finally:
            probe.close()
        if os.path.exists(self.address):
            os.unlink(self.address)
        self.listener = socket.socket(socket.AF_UNIX)
        os.umask(0o077)
        self.listener.bind(self.address)
        self.listener.listen()
        return True

    def run(self) -> None:
        if not self.listen():
            return
        selector = selectors.DefaultSelector()
        selector.register(self.listener, selectors.EVENT_READ)
        started, served = time.monotonic(), False
        try:
            while True:
                due = self.scores.due if self.scores else None
                timeout = max(0.0, due - time.monotonic()) if due is not None else None
                door = self.connect.socket if self.connect else None
                if door is not None and door not in selector.get_map():
                    selector.register(door, selectors.EVENT_READ)
                wait = self.connect.wait() if self.connect else None
                if wait is not None:
                    timeout = wait if timeout is None else min(timeout, wait)
                if not served:
                    timeout = 1.0
                for key, _ in selector.select(timeout):
                    if key.fileobj is self.listener:
                        sock, _ = self.listener.accept()
                        self.clients[sock] = Client(sock)
                        selector.register(sock, selectors.EVENT_READ)
                        served = True
                    elif key.fileobj is door:
                        pass
                    elif not self.read(self.clients[key.fileobj]):
                        selector.unregister(key.fileobj)
                        gone = self.clients.pop(key.fileobj)
                        if self.released_by is gone:
                            self.take_back()
                        gone.sock.close()
                if served and not self.clients:
                    return
                if self.connect:
                    self.advance_connect()
                if not served and time.monotonic() - started > 10:
                    return
                if self.scores and self.scores.due is not None and time.monotonic() >= self.scores.due:
                    self.scores.write()
        finally:
            if self.connect:
                self.connect.close()
            self.close()
            self.listener.close()
            if os.path.exists(self.address):
                os.unlink(self.address)

    def advance_connect(self) -> None:
        """One step for AnkiConnect; windows and scores learn of what it changed."""
        if self.released_by is None:
            self.open()
        before = self.col.db.scalar("select mod from col") if self.col else None
        self.connect.advance()
        if self.col and self.col.db.scalar("select mod from col") != before:
            for other in self.clients.values():
                other.changed = True
            self.scores.soon(True)

    def read(self, client: Client) -> bool:
        try:
            data = client.sock.recv(1 << 20)
        except OSError:
            data = b""
        if not data:
            return False
        client.pending += data
        while b"\n" in client.pending:
            line, _, client.pending = client.pending.partition(b"\n")
            try:
                response = {"ok": True, "result": self.answer(client, json.loads(line))}
            except Exception as error:
                response = {"ok": False, "error": f"{type(error).__name__}: {error}"}
            try:
                client.sock.sendall(json.dumps(response, ensure_ascii=False).encode() + b"\n")
            except OSError:
                return False
        return True

    def take_back(self) -> None:
        self.released_by = None
        for client in self.clients.values():
            client.changed = True

    def answer(self, client: Client, request: dict):
        action, args = request["action"], request.get("args", {})
        if action == "poll":
            changed, client.changed = client.changed and self.released_by is None, False
            return {"changed": changed}
        if action == "register":
            client.note, client.window = int(args["note_id"]), int(args["window"])
            return None
        if action == "focus":  # is this note already open in a window?
            for other in self.clients.values():
                if other.note and other.note == int(args["note_id"]):
                    if other.window:
                        bring_forward(other.window)
                    return True
            return False
        if action == "bye":
            # Closed before answering: the caller may then start Anki or a sync.
            if len(self.clients) == 1:
                self.close()
            return None
        if action == "release":  # a sync process needs the collection for itself
            self.close()
            self.released_by = client
            return None
        if action == "language":
            if args["code"] != LANGUAGE:
                # Anki decides the language of its texts (columns, undo) when it opens.
                self.close()
                set_language(args["code"])
                for other in self.clients.values():
                    other.changed = True
            return None
        if action == "take_back":
            self.take_back()
            return None
        if self.released_by is not None:
            raise RuntimeError("sincronizzazione in corso, riprova tra poco" if italian() else "sync in progress, try again shortly")
        if action == "tool" and args["step"].startswith("replace:"):
            result = replace_collection(self, args["step"].partition(":")[2])
            self.scores.soon(True)
            return result
        col = self.open()
        before = col.db.scalar("select mod from col")
        try:
            return run_action(col, action, args)
        finally:
            if action not in QUIET and col.db.scalar("select mod from col") != before:
                for other in self.clients.values():
                    other.changed = other.changed or other is not client
                self.scores.soon(action != "answer_card")


def serve(path: str, address: str) -> None:
    import signal

    try:
        os.setsid()  # closing the terminal of one window must not end the others
    except OSError:
        pass
    signal.signal(signal.SIGHUP, signal.SIG_IGN)
    signal.signal(signal.SIGINT, signal.SIG_IGN)
    Server(path, address).run()


# ------------------------------------------------------------------ browser


def one_line(text: str) -> str:
    return " ".join(text.replace("\u2068", "").replace("\u2069", "").split())


def browser_keys(notes: bool) -> tuple[str, str]:
    return ("noteSortType", "browserNoteSortBackwards") if notes else ("sortType", "sortBackwards")


def load_columns(col, notes: bool) -> list[str]:
    return list(col.load_browser_note_columns() if notes else col.load_browser_card_columns())


def browser_state(col, args: dict) -> dict:
    """Columns, order and cards/notes mode: the same settings as the desktop browser."""
    if "notes" in args:
        col.set_config("browserTableShowNotesMode", bool(args["notes"]))
    notes = bool(col.get_config("browserTableShowNotesMode", False))
    sort_key, reverse_key = browser_keys(notes)
    if "columns" in args and args["columns"]:
        (col.set_browser_note_columns if notes else col.set_browser_card_columns)(args["columns"])
    if "sort" in args:
        col.set_config(sort_key, args["sort"])
        col.set_config(reverse_key, bool(args["reverse"]))
    return {
        "notes": notes,
        "columns": [
            {
                "key": c.key,
                "label": c.notes_mode_label if notes else c.cards_mode_label,
                "sortable": bool(c.sorting_notes if notes else c.sorting_cards),
            }
            for c in col.all_browser_columns()
        ],
        "active": load_columns(col, notes),
        "sort": col.get_config(sort_key, "noteFld"),
        "reverse": bool(col.get_config(reverse_key, False)),
    }


def browser_search(col, args: dict) -> list[int]:
    notes = bool(args["notes"])
    column = col.get_browser_column(args["sort"])
    order = column if column and (column.sorting_notes if notes else column.sorting_cards) else False
    find = col.find_notes if notes else col.find_cards
    return [int(i) for i in find(args["query"], order=order, reverse=bool(args["reverse"]))]


def browser_rows(col, args: dict) -> list[dict]:
    from anki.search_pb2 import BrowserRow

    load_columns(col, bool(args["notes"]))
    rows = []
    for item in args["ids"]:
        try:
            cells, color, _font, _size = col.browser_row_for_id(item)
            name = BrowserRow.Color.Name(color).replace("COLOR_", "").lower()
            rows.append({"cells": [one_line(cell[0])[:300] for cell in cells], "color": name})
        except Exception:
            rows.append({"cells": ["(eliminata)"], "color": "deleted"})
    return rows


def sidebar(col, _args: dict) -> list[dict]:
    def node(label, search="", kind="", ref="", children=()):
        return {"label": label, "search": search, "kind": kind, "ref": ref, "children": list(children)}

    def decks(parent):
        out = []
        for child in parent.children:
            name = col.decks.name(child.deck_id)
            search = col.build_search_string(SearchNode(deck=name))
            out.append(node(child.name, search, "deck", str(child.deck_id), decks(child)))
        return out

    def tags(parent, prefix):
        out = []
        for child in parent.children:
            name = prefix + child.name
            search = col.build_search_string(SearchNode(tag=name))
            out.append(node(child.name, search, "tag", name, tags(child, name + "::")))
        return out

    saved = col.get_config("savedFilters", {}) or {}
    types_ = []
    for notetype in sorted(col.models.all(), key=lambda n: n["name"].casefold()):
        search = col.build_search_string(SearchNode(note=notetype["name"]))
        children = [
            node(t["name"], f"{search} card:{i + 1}") for i, t in enumerate(notetype["tmpls"])
        ] + [
            node(f["name"], f'{search} "{f["name"]}:_*"', "field") for f in notetype["flds"]
        ]
        types_.append(node(notetype["name"], search, "notetype", str(notetype["id"]), children))
    return [
        node(("Ricerche salvate" if italian() else "Saved searches"), kind="saved_root", children=[
            node(name, search, "saved", name) for name, search in sorted(saved.items())
        ]),
        node(("Oggi" if italian() else "Today"), children=[
            node(("In scadenza" if italian() else "Due"), "is:due"),
            node(("Aggiunte" if italian() else "Added"), "added:1"),
            node(("Modificate" if italian() else "Edited"), "edited:1"),
            node(("Studiate" if italian() else "Studied"), "rated:1"),
            node(("Primo ripasso" if italian() else "First review"), "introduced:1"),
            node(("Riprogrammate" if italian() else "Rescheduled"), "resched:1"),
            node("Again", "rated:1:1"),
            node(("Arretrate" if italian() else "Overdue"), "is:due -is:learn prop:due<0"),
        ]),
        node(("Flag" if italian() else "Flags"), children=[
            node(name, f"flag:{i}", "flag", str(i)) for i, name in enumerate(flags())
        ]),
        node(("Stato carta" if italian() else "Card state"), children=[
            node(("Nuove" if italian() else "New"), "is:new"),
            node(("In apprendimento" if italian() else "Learning"), "is:learn"),
            node(("Da ripassare" if italian() else "To review"), "is:review"),
            node(("Sospese" if italian() else "Suspended"), "is:suspended"),
            node(("Sepolte" if italian() else "Buried"), "is:buried"),
        ]),
        node(("Mazzi" if italian() else "Decks"), kind="deck_root", children=[node(("Mazzo attuale" if italian() else "Current deck"), "deck:current"), *decks(col.decks.deck_tree())]),
        node(("Tipi di nota" if italian() else "Note types"), kind="types_root", children=types_),
        node(("Etichette" if italian() else "Tags"), kind="tag_root", children=[node(("Senza etichette" if italian() else "Untagged"), "tag:none"), *tags(col.tags.tree(), "")]),
    ]


def note_info(col, args: dict) -> dict:
    """What the editor needs. By note id, or by card id."""
    card = None
    if args.get("card_id"):
        card = col.get_card(int(args["card_id"]))
        note = card.note()
    else:
        note = col.get_note(int(args["note_id"]))
    cards = note.cards()
    card = card or cards[0]
    notetype = note.note_type()
    return {
        "note_id": int(note.id),
        "card_id": int(card.id),
        "notetype": notetype["name"],
        "notetype_id": int(notetype["id"]),
        "cloze": int(notetype["type"]) == 1,
        "deck": col.decks.name(card.odid or card.did),
        "deck_id": int(card.odid or card.did),
        "fields": note_fields(note),
        "sticky": [bool(f.get("sticky")) for f in notetype["flds"]],
        "tags": note.string_tags().strip(),
    }


def note_blank(col, args: dict) -> dict:
    """An empty note for the Add window."""
    deck_id = int(args.get("deck_id") or 0)
    if not args.get("notetype_id"):
        defaults = col.defaults_for_adding(current_review_card=None)
        notetype_id = int(defaults.notetype_id)
        deck_id = deck_id or int(defaults.deck_id)
    else:
        notetype_id = int(args["notetype_id"])
    deck = col.decks.get(deck_id)
    if not deck or deck.get("dyn"):
        deck_id = 1
    notetype = col.models.get(notetype_id)
    return {
        "note_id": 0,
        "card_id": 0,
        "notetype": notetype["name"],
        "notetype_id": notetype_id,
        "cloze": int(notetype["type"]) == 1,
        "deck": col.decks.name(deck_id),
        "deck_id": deck_id,
        "fields": [{"name": f["name"], "value": ""} for f in notetype["flds"]],
        "sticky": [bool(f.get("sticky")) for f in notetype["flds"]],
        "tags": "",
    }


def note_duplicate(col, args: dict) -> bool:
    """First field already used by another note of the same type."""
    if args.get("note_id"):
        note = col.get_note(int(args["note_id"]))
    else:
        note = col.new_note(col.models.get(int(args["notetype_id"])))
    note.fields[0] = args["first"]
    return int(note.fields_check()) == 2


def names(col, _args: dict) -> dict:
    return {
        "decks": [{"id": int(d.id), "name": d.name} for d in col.decks.all_names_and_ids(include_filtered=False)],
        "notetypes": [{"id": int(n.id), "name": n.name} for n in col.models.all_names_and_ids()],
        "tags": list(col.tags.all()),
    }


def card_info(col, args: dict) -> list[str]:
    data = col.card_stats_data(int(args["card_id"]))
    day = lambda seconds: datetime.fromtimestamp(seconds).strftime("%d/%m/%Y")  # noqa: E731
    out = [
        (f"Aggiunta          {day(data.added)}" if italian() else f"Added             {day(data.added)}"),
        (f"Mazzo             {data.deck}" if italian() else f"Deck              {data.deck}"),
        (f"Tipo di nota      {data.notetype} · {data.card_type}" if italian() else f"Note type         {data.notetype} · {data.card_type}"),
    ]
    if data.HasField("first_review"):
        out.append(f"Primo ripasso     {day(data.first_review)}" if italian() else f"First review      {day(data.first_review)}")
        out.append(f"Ultimo ripasso    {day(data.latest_review)}" if italian() else f"Latest review     {day(data.latest_review)}")
    if data.HasField("due_date"):
        out.append(f"Scadenza          {day(data.due_date)}" if italian() else f"Due               {day(data.due_date)}")
    if data.HasField("due_position"):
        out.append(f"Posizione         {data.due_position}" if italian() else f"Position          {data.due_position}")
    if data.interval:
        out.append(f"Intervallo        {data.interval} giorni" if italian() else f"Interval          {data.interval} days")
    if data.HasField("memory_state"):
        out.append(f"Stabilità         {data.memory_state.stability:.1f} giorni" if italian() else f"Stability         {data.memory_state.stability:.1f} days")
        out.append(f"Difficoltà        {(data.memory_state.difficulty - 1) / 9 * 100:.0f}%" if italian() else f"Difficulty        {(data.memory_state.difficulty - 1) / 9 * 100:.0f}%")
        if data.HasField("fsrs_retrievability"):
            out.append(f"Richiamabilità    {data.fsrs_retrievability * 100:.0f}%" if italian() else f"Retrievability    {data.fsrs_retrievability * 100:.0f}%")
    elif data.ease:
        out.append(f"Facilità          {data.ease / 10:.0f}%" if italian() else f"Ease              {data.ease / 10:.0f}%")
    out += [
        (f"Ripassi / errori  {data.reviews} / {data.lapses}" if italian() else f"Reviews / lapses  {data.reviews} / {data.lapses}"),
        (f"Tempo             {data.average_secs:.1f} s in media · {data.total_secs / 60:.1f} min in tutto" if italian() else f"Time              {data.average_secs:.1f} s on average · {data.total_secs / 60:.1f} min in total"),
        (f"Carta / nota      {data.card_id} / {data.note_id}" if italian() else f"Card / note       {data.card_id} / {data.note_id}"),
        "",
        ("Data               Voto   Intervallo   Tempo" if italian() else "Date               Grade  Interval     Time"),
    ]
    for entry in data.revlog:
        when = datetime.fromtimestamp(entry.time).strftime("%d/%m/%Y %H:%M")
        vote = ["-", "Again", "Hard", "Good", "Easy"][min(entry.button_chosen, 4)]
        span = entry.interval
        text = (f"{span // 86400} g" if italian() else f"{span // 86400} d") if span >= 86400 else f"{span // 60} min"
        out.append(f"{when}   {vote:<6} {text:<12} {entry.taken_secs:.1f} s")
    return out


def preview(col, args: dict) -> dict:
    card = col.get_card(int(args["card_id"]))
    if args.get("fields") is None:
        output = card.render_output(reload=True)
    else:  # not saved yet
        note = card.note()
        note.fields = list(args["fields"])
        notetype = note.note_type()
        output = TemplateRenderContext.from_card_layout(
            note, card, notetype, notetype["tmpls"][0 if notetype["type"] == 1 else card.ord], False
        ).render()
    return card_face(output.question_text, output.answer_text, [])


def heatmap(col, _args: dict) -> dict:
    """Same data as the Review Heatmap add-on: reviews per day, streaks, cards due."""
    cutoff = int(col.sched.day_cutoff)
    # 0 = today, -1 = yesterday...
    days: Counter = Counter({
        -int(ago): count
        for ago, count in col.db.execute(
            "select (? - id/1000) / 86400, count() from revlog where ease > 0 group by 1", cutoff - 1
        )
    })
    due = {
        max(0, int(day)): count
        for day, count in col.db.execute(
            "select due - ?, count() from cards where queue in (2, 3) and due - ? between 0 and 60 group by 1",
            col.sched.today, col.sched.today,
        )
    }
    longest = run = 0
    last = None
    for day in sorted(days):
        run = run + 1 if last is not None and day == last + 1 else 1
        longest, last = max(longest, run), day
    current = run if last is not None and last >= -1 else 0
    first = min(days) if days else 0
    return {
        "days": [[day, count] for day, count in days.items() if day > -400],
        "due": [[day, count] for day, count in due.items() if day > 0],
        "average": round(sum(days.values()) / len(days)) if days else 0,
        "learned": round(100 * len(days) / (1 - first)) if days else 0,
        "longest": longest,
        "current": current,
        "weekday": (datetime.fromtimestamp(cutoff) - timedelta(days=1)).weekday(),
    }


# ------------------------------------------------------------------ commands on the selection


def operation(col, args: dict) -> str:
    """One menu command on the selected cards or notes. Everything goes through undo."""
    op, ids, value = args["op"], args.get("ids", []), args.get("values", [])
    if args.get("notes"):
        nids = ids
        cids = col.db.list(f"select id from cards where nid in {ids2str(ids)}")
        current = col.db.scalar("select id from cards where nid = ? order by ord limit 1", args.get("current") or 0)
    else:
        cids = ids
        nids = col.db.list(f"select distinct nid from cards where id in {ids2str(ids)}")
        current = args.get("current")
    card = lambda: col.get_card(current or cids[0])  # noqa: E731
    count = lambda n, one, many: f"{n} {one if n == 1 else many}"  # noqa: E731
    cards = count(len(cids), ("carta" if italian() else "card"), ("carte" if italian() else "cards"))
    notes = count(len(nids), ("nota" if italian() else "note"), ("note" if italian() else "notes"))
    if ids == [] and op not in GLOBAL_OPERATIONS:
        return ("Nessuna carta selezionata" if italian() else "No card selected")

    if op == "suspend":
        if card().queue == -1:
            col.sched.unsuspend_cards(cids)
            return (f"{cards}: riattivate" if italian() else f"{cards}: unsuspended")
        col.sched.suspend_cards(cids)
        return (f"{cards}: sospese" if italian() else f"{cards}: suspended")
    if op == "bury":
        if card().queue in (-2, -3):
            col.sched.unbury_cards(cids)
            return (f"{cards}: dissepolte" if italian() else f"{cards}: unburied")
        col.sched.bury_cards(cids)
        return (f"{cards}: sepolte fino a domani" if italian() else f"{cards}: buried until tomorrow")
    if op == "flag":
        flag = int(value[0])
        flag = 0 if card().user_flag() == flag else flag
        col.set_user_flag_for_cards(flag, cids)
        return f"{cards}: flag {flags()[flag].lower()}"
    if op == "mark":
        if card().note().has_tag("marked"):
            col.tags.bulk_remove(nids, "marked")
            return (f"{notes}: segno tolto" if italian() else f"{notes}: unmarked")
        col.tags.bulk_add(nids, "marked")
        return (f"{notes}: segnate" if italian() else f"{notes}: marked")
    if op == "delete":
        return (f"Eliminate {col.remove_notes(nids).count} note" if italian() else f"Deleted {col.remove_notes(nids).count} notes")
    if op == "add_tags":
        return (f"Etichette aggiunte a {col.tags.bulk_add(nids, value[0]).count} note" if italian() else f"Tags added to {col.tags.bulk_add(nids, value[0]).count} notes")
    if op == "remove_tags":
        return (f"Etichette tolte da {col.tags.bulk_remove(nids, value[0]).count} note" if italian() else f"Tags removed from {col.tags.bulk_remove(nids, value[0]).count} notes")
    if op == "clear_tags":
        return (f"Tolte {col.tags.clear_unused_tags().count} etichette inutilizzate" if italian() else f"Cleared {col.tags.clear_unused_tags().count} unused tags")
    if op == "deck":
        deck_id = col.decks.id(value[0].strip())
        return (f"Spostate {col.set_deck(cids, deck_id).count} carte in {value[0]}" if italian() else f"Moved {col.set_deck(cids, deck_id).count} cards to {value[0]}")
    if op == "due":
        col.sched.set_due_date(cids, value[0].strip())
        return (f"{cards}: scadenza impostata" if italian() else f"{cards}: due date set")
    if op == "forget":
        col.sched.schedule_cards_as_new(cids, restore_position=value[0] == "1", reset_counts=value[1] == "1")
        return (f"{cards}: riportate a nuove" if italian() else f"{cards}: reset to new")
    if op == "reposition":
        changed = col.sched.reposition_new_cards(
            cids, starting_from=int(value[0]), step_size=int(value[1]),
            randomize=value[2] == "1", shift_existing=value[3] == "1",
        )
        return (f"Riposizionate {changed.count} carte nuove" if italian() else f"Repositioned {changed.count} new cards")
    if op == "grade":
        rating = [CardAnswer.AGAIN, CardAnswer.HARD, CardAnswer.GOOD, CardAnswer.EASY][int(value[0]) - 1]
        col._backend.grade_now(card_ids=cids, rating=rating)
        return (f"{cards}: voto dato" if italian() else f"{cards}: graded")
    if op == "copy":
        undo = col.add_custom_undo_entry("Duplica note" if italian() else "Duplicate notes")
        for nid in nids:
            source = col.get_note(nid)
            first = source.cards()[0]
            note = col.new_note(source.note_type())
            note.fields, note.tags = list(source.fields), list(source.tags)
            col.add_note(note, first.odid or first.did)
        col.merge_undo_entries(undo)
        return (f"{notes}: duplicate" if italian() else f"{notes}: duplicated")
    if op == "notetype":
        old = {col.get_note(nid).mid for nid in nids}
        if len(old) > 1:
            raise ValueError("seleziona note dello stesso tipo" if italian() else "select notes of the same type")
        info = col.models.change_notetype_info(
            old_notetype_id=old.pop(), new_notetype_id=col.models.id_for_name(value[0])
        )
        request = info.input
        request.note_ids.extend(nids)
        col.models.change_notetype_of_notes(request)
        return (f"{notes}: ora di tipo {value[0]}" if italian() else f"{notes}: type is now {value[0]}")
    if op == "replace":
        search, replacement, field, regex, case, only = value
        targets = nids if only == "1" else col.find_notes("")
        changed = col.find_and_replace(
            note_ids=targets, search=search, replacement=replacement, regex=regex == "1",
            field_name=None if field.startswith("(") else field, match_case=case == "1",
        )
        return (f"Modificate {changed.count} note" if italian() else f"Changed {changed.count} notes")
    if op == "filtered":
        deck = col.sched.get_or_create_filtered_deck(0)
        deck.name = value[0]
        term = deck.config.search_terms[0]
        term.search, term.limit = value[1], int(value[2])
        deck.config.reschedule = value[3] == "1"
        col.sched.add_or_update_filtered_deck(deck)
        return (f"Creato il mazzo filtrato {value[0]}" if italian() else f"Created the filtered deck {value[0]}")
    if op == "export":
        from anki.collection import ExportAnkiPackageOptions, NoteIdsLimit

        path = os.path.expanduser(value[0])
        if os.path.exists(path):
            raise ValueError(f"esiste già: {path}" if italian() else f"already exists: {path}")
        if path.endswith(".apkg"):
            options = ExportAnkiPackageOptions(
                with_scheduling=value[1] == "1", with_deck_configs=False, with_media=True, legacy=True
            )
            col.export_anki_package(out_path=path, options=options, limit=NoteIdsLimit(nids))
        else:
            col.export_note_csv(
                out_path=path, limit=NoteIdsLimit(nids), with_html=True, with_tags=True,
                with_deck=True, with_notetype=True, with_guid=True,
            )
        return (f"{notes}: esportate in {path}" if italian() else f"{notes}: exported to {path}")
    if op == "save_search":
        saved = dict(col.get_config("savedFilters", {}) or {})
        saved[value[0]] = value[1]
        col.set_config("savedFilters", saved)
        return (f"Ricerca salvata: {value[0]}" if italian() else f"Search saved: {value[0]}")
    if op == "delete_search":
        saved = dict(col.get_config("savedFilters", {}) or {})
        saved.pop(value[0], None)
        col.set_config("savedFilters", saved)
        return (f"Ricerca tolta: {value[0]}" if italian() else f"Search deleted: {value[0]}")
    if op == "rename_deck":
        col.decks.rename(int(value[0]), value[1].strip())
        return (f"Mazzo rinominato: {value[1]}" if italian() else f"Deck renamed: {value[1]}")
    if op == "rename_tag":
        return (f"Etichetta rinominata in {col.tags.rename(value[0], value[1].strip()).count} note" if italian() else f"Tag renamed in {col.tags.rename(value[0], value[1].strip()).count} notes")
    if op == "delete_tag":
        return (f"Etichetta tolta da {col.tags.remove(value[0]).count} note" if italian() else f"Tag removed from {col.tags.remove(value[0]).count} notes")
    if op == "undo":
        return run_action(col, "undo", {})["message"]
    if op == "redo":
        return (f"Ripristinato: {col.redo().operation}" if italian() else f"Redone: {col.redo().operation}")
    if op == "sticky":
        notetype = col.models.get(int(value[0]))
        field = notetype["flds"][int(value[1])]
        field["sticky"] = not field.get("sticky")
        col.models.update_dict(notetype)
        return ("Il campo resta dopo l'aggiunta" if italian() else "The field stays after adding") if field["sticky"] else ("Il campo si svuota dopo l'aggiunta" if italian() else "The field empties after adding")
    if op == "field":
        return change_field(col, value)
    raise ValueError(f"comando sconosciuto: {op}" if italian() else f"unknown command: {op}")


GLOBAL_OPERATIONS = {
    "clear_tags", "filtered", "save_search", "delete_search", "rename_deck", "rename_tag",
    "delete_tag", "undo", "redo", "sticky", "field", "replace",
}


def change_field(col, value: list) -> str:
    """Fields of a note type: `what`, note type, field index, name."""
    what, notetype, index, name = value[0], col.models.get(int(value[1])), int(value[2]), value[3].strip()
    field = notetype["flds"][index]
    if what == "rename":
        col.models.rename_field(notetype, field, name)
    elif what == "add":
        col.models.add_field(notetype, col.models.new_field(name))
    elif what == "delete":
        if len(notetype["flds"]) < 2:
            raise ValueError("deve restare almeno un campo" if italian() else "at least one field must remain")
        col.models.remove_field(notetype, field)
    elif what in ("up", "down"):
        position = index + (1 if what == "down" else -1)
        if not 0 <= position < len(notetype["flds"]):
            return ("È già all'estremità" if italian() else "Already at the end")
        col.models.reposition_field(notetype, field, position)
    col.models.update_dict(notetype)
    return ("Campi aggiornati" if italian() else "Fields updated")


def duplicates(col, args: dict) -> list[dict]:
    return [
        {"text": one_line(plain_text(text))[:120], "nids": [int(n) for n in nids]}
        for text, nids in col.find_dupes(args["field"], args.get("search", ""))
    ]


def templates(col, args: dict) -> dict:
    """Front, back and style of a card type; with `save`, writes them."""
    notetype = col.models.get(int(args["notetype_id"]))
    index = min(int(args.get("index", 0)), len(notetype["tmpls"]) - 1)
    template = notetype["tmpls"][index]
    if args.get("save"):
        template["qfmt"], template["afmt"], notetype["css"] = args["save"]
        col.models.update_dict(notetype)
    return {
        "name": notetype["name"],
        "cards": [t["name"] for t in notetype["tmpls"]],
        "index": index,
        "texts": [template["qfmt"], template["afmt"], notetype["css"]],
    }


# ------------------------------------------------------------------ FSRS Helper


class Helper:
    """Runs the tools of the user's own FSRS Helper add-on (folder in ANKI_TUI_FSRS) without its
    windows: what they would ask comes from our forms, what they would say goes in `said`."""

    @staticmethod
    def texts() -> dict:
        return {
            "reschedule-result": ("%{count} carte ripianificate" if italian() else "%{count} cards rescheduled"),
            "reschedule-done-in-seconds": "%{result}",
            "reschedule": ("Ripianifica" if italian() else "Reschedule"),
            "easy-days": ("Giorni leggeri" if italian() else "Easy days"),
            "easy-days-no-dates": ("Nessuna data" if italian() else "No dates"),
            "postpone": ("Rimanda" if italian() else "Postpone"),
            "postpone-result-text": ("%{count} carte rimandate" if italian() else "%{count} cards postponed"),
            "postpone-reach-max-ivl": (" · %{reach_max_ivl_cnt} già all'intervallo massimo" if italian() else " · %{reach_max_ivl_cnt} already at the maximum interval"),
            "postpone-retention-change": (" · ritenzione prevista %{prev_retention} → %{new_retention}" if italian() else " · expected retention %{prev_retention} → %{new_retention}"),
            "advance": ("Anticipa" if italian() else "Advance"),
            "advance-result-text": ("%{count} carte anticipate" if italian() else "%{count} cards advanced"),
            "advance-retention-change": (" · ritenzione prevista %{prev_retention} → %{new_retention}" if italian() else " · expected retention %{prev_retention} → %{new_retention}"),
            "flatten": ("Limita i ripassi al giorno" if italian() else "Limit reviews per day"),
            "flatten-result-text": ("%{count} carte spostate" if italian() else "%{count} cards moved"),
            "flatten-retention-change": (" · ritenzione prevista %{prev_retention} → %{new_retention}" if italian() else " · expected retention %{prev_retention} → %{new_retention}"),
            "disperse-siblings": ("Distanzia le carte sorelle" if italian() else "Spread sibling cards"),
            "disperse-result": "%{result}",
            "disperse-cards-in": ("carte distanziate in" if italian() else "cards spread in"),
            "disperse-notes": ("note" if italian() else "notes"),
            "schedule-break-label": ("Pausa" if italian() else "Break"),
            "schedule-break-done": ("%{count} carte spostate dopo la pausa" if italian() else "%{count} cards moved after the break"),
            "schedule-break-done-skipped": ("%{count} carte spostate dopo la pausa (%{skipped} saltate)" if italian() else "%{count} cards moved after the break (%{skipped} skipped)"),
            "schedule-break-no-cards": ("Nessuna carta in scadenza durante la pausa" if italian() else "No cards due during the break"),
            "schedule-break-no-eligible": ("Nessuna carta spostabile (%{skipped} saltate)" if italian() else "No cards can be moved (%{skipped} skipped)"),
            "enable-fsrs-warning": ("FSRS è spento" if italian() else "FSRS is off"),
        }
    loaded = None

    @classmethod
    def get(cls, col):
        if cls.loaded is None:
            cls.loaded = cls(col)
        cls.loaded.mw.col = col
        cls.loaded.translate()
        cls.loaded.said, cls.loaded.answers = [], []
        return cls.loaded

    def translate(self) -> None:
        for key, text in self.texts().items():
            self.i18n.add_translation(key, text, locale="it_IT")

    def __init__(self, col):
        folder = os.environ.get("ANKI_TUI_FSRS", "")
        if not folder or not Path(folder, "schedule", "reschedule.py").is_file():
            raise ValueError("l'estensione FSRS Helper non è installata" if italian() else "the FSRS Helper add-on is not installed")
        self.folder, self.said, self.answers = Path(folder), [], []

        class Anything:
            """Stands for windows, menus and hooks: accepts every call."""

            def __init__(self, *_args, **_kwargs):
                pass

            def __getattr__(self, _name):
                return Anything()

            def __call__(self, *_args, **_kwargs):
                return Anything()

        class Done:
            def __init__(self, value):
                self.value = value

            def result(self):
                return self.value

        def run(task, on_done=None):
            done = Done(task())
            if on_done:
                on_done(done)
            return done

        def ask(*_args, **_kwargs):
            return (self.answers.pop(0), True) if self.answers else (None, False)

        def say(text, *_args, **_kwargs):
            self.said.append(re.sub("<[^>]*>", "", str(text)))

        def module(name, **values):
            made = types.ModuleType(name)
            made.__dict__.update(values)
            made.__getattr__ = lambda key: (_ for _ in ()).throw(AttributeError(key)) if key[:2] == "__" else Anything
            return made

        self.mw = types.SimpleNamespace(
            col=col,
            reset=lambda: None,
            deckBrowser=Anything(),
            taskman=types.SimpleNamespace(run_in_background=run, run_on_main=lambda task: task()),
            progress=types.SimpleNamespace(
                start=lambda **_: None, update=lambda **_: None, finish=lambda: None, want_cancel=lambda: False
            ),
            pm=types.SimpleNamespace(meta={"defaultLang": "it_IT"}, profileFolder=lambda: str(Path(self.mw.col.path).parent)),
            addonManager=types.SimpleNamespace(
                addonFromModule=lambda _name: self.folder.name,
                getConfig=lambda _name: self.config(),
                writeConfig=lambda _name, data: self.write_config(data),
                setConfigUpdatedAction=lambda *_: None,
            ),
        )

        class Translated:
            def __getattr__(self, name):
                return lambda *_a, **_k: name.replace("_", " ")

        tr = Translated()
        asked = types.SimpleNamespace(
            question=lambda *_a, **_k: 1, StandardButton=types.SimpleNamespace(Yes=1, No=2)
        )
        fakes = {
            "aqt": module("aqt", mw=self.mw, browser=Anything(), gui_hooks=Anything()),
            "aqt.gui_hooks": module("aqt.gui_hooks", browser_menus_did_init=Anything()),
            "aqt.qt": module("aqt.qt", QInputDialog=types.SimpleNamespace(getInt=ask), QMessageBox=asked),
            "aqt.utils": module(
                "aqt.utils", tr=tr, tooltip=say, showWarning=say, getText=ask, askUser=lambda *_a, **_k: True
            ),
        }
        before = {name: sys.modules.get(name) for name in fakes}
        sys.modules.update(fakes)
        try:
            # The package without its __init__.py, which only builds the desktop menus.
            package = types.ModuleType("fsrs_helper")
            package.__path__ = [str(self.folder)]
            sys.modules["fsrs_helper"] = package
            load = lambda name: importlib.import_module(f"fsrs_helper.{name}")  # noqa: E731
            self.i18n = load("i18n").i18n
            self.translate()
            for name in ("reschedule", "postpone", "advance", "flatten", "disperse_siblings", "schedule_break", "easy_days"):
                setattr(self, name, load(f"schedule.{name}"))
            self.utils = load("utils")
        except BaseException:
            for name in [n for n in sys.modules if n.split(".")[0] == "fsrs_helper"]:
                del sys.modules[name]
            raise
        finally:
            for name, old in before.items():
                if old is None:
                    del sys.modules[name]
                else:
                    sys.modules[name] = old

    # The settings are where Anki keeps them: the add-on's defaults, then meta.json.
    def meta(self) -> dict:
        path = self.folder / "meta.json"
        return json.loads(path.read_text()) if path.is_file() else {}

    def config(self) -> dict:
        return {**json.loads((self.folder / "config.json").read_text()), **(self.meta().get("config") or {})}

    def write_config(self, data: dict) -> None:
        path = self.folder / "meta.json"
        fresh = path.with_suffix(".nuovo")
        fresh.write_text(json.dumps({**self.meta(), "config": data}))
        os.replace(fresh, path)



def loads() -> dict:
    names = ("Normale", "Ridotto", "Minimo") if italian() else ("Normal", "Reduced", "Minimum")
    return dict(zip(names, (1.0, 0.5, 0.0)))



def fsrs_info(col, _args: dict) -> dict:
    """What the FSRS forms show: easy days of every preset in use, saved dates, safe amounts."""
    used = {col.decks.config_dict_for_deck_id(d.id)["id"] for d in col.decks.all_names_and_ids()}
    word = lambda load: min(loads(), key=lambda name: abs(loads()[name] - load))  # noqa: E731
    helper = Helper.get(col)
    today = str(helper.utils.sched_current_date())
    config = helper.config()
    safe = {}
    for name in ("postpone", "advance"):
        asked = []
        module = getattr(helper, name)
        original = getattr(module, f"get_desired_{name}_cnt_with_response")
        setattr(module, f"get_desired_{name}_cnt_with_response", lambda count, _did: (asked.append(count), (None, False))[1])
        try:
            getattr(module, name)(None)
        finally:
            setattr(module, f"get_desired_{name}_cnt_with_response", original)
        safe[name] = asked[0] if asked else 0
    return {
        "presets": [
            {
                "id": preset["id"],
                "name": preset["name"],
                "days": [word(load) for load in (preset.get("easyDaysPercentages") or [1.0] * 7)],
            }
            for preset in col.decks.all_config()
            if preset["id"] in used
        ],
        "dates": [date for date in config["easy_dates"] if date >= today],
        "recent": config["days_to_reschedule"],
        "balancer": bool(col._get_load_balancer_enabled()),
        **safe,
    }


def fsrs_tool(col, args: dict) -> str:
    """One command of the FSRS menu; `deck` empty means the whole collection."""
    tool, value = args["tool"], args.get("values", [])
    if tool == "week":
        preset = col.decks.get_config(int(value[0]))
        wrong = [name for name in value[1:8] if name not in loads()]
        if wrong:
            raise ValueError(f"«{wrong[0]}»: scegli tra {', '.join(loads())}" if italian() else f"“{wrong[0]}”: choose among {', '.join(loads())}")
        preset["easyDaysPercentages"] = [loads()[name] for name in value[1:8]]
        col.decks.update_config(preset)
        return (f"Giorni leggeri salvati in {preset['name']}: valgono dai prossimi ripassi" if italian() else f"Easy days saved in {preset['name']}: they count from the next reviews")
    helper = Helper.get(col)

    def deck(name: str):
        if not name or name.startswith("("):
            return None
        found = col.decks.id_for_name(name)
        if found is None:
            raise ValueError(f"il mazzo non esiste: {name}" if italian() else f"no such deck: {name}")
        return found

    def number(text: str) -> int:
        if not text.strip().isdigit() or int(text) < 1:
            raise ValueError("serve un numero maggiore di zero" if italian() else "a number above zero is needed")
        return int(text)

    if tool == "easy":
        helper.easy_days.easy_days(None)
    elif tool == "dates":
        from datetime import date

        days = sorted({date.fromisoformat(text) for text in value[0].replace(",", " ").split()})
        if days and days[0] < helper.utils.sched_current_date():
            raise ValueError("le date devono essere da oggi in poi" if italian() else "dates must be today or later")
        config = helper.config()
        helper.write_config({**config, "easy_dates": [str(day) for day in days]})
        if not days:
            return ("Nessuna data leggera" if italian() else "No easy dates")
        window = types.SimpleNamespace(specific_dates=days)
        helper.easy_days.EasySpecificDateManagerWidget.apply_easy_day_for_specific_date(window)
    elif tool == "reschedule":
        helper.reschedule.reschedule(deck(value[0]))
    elif tool == "recent":
        helper.reschedule.reschedule(deck(value[0]), recent=True)
    elif tool == "selected":
        ids = args["ids"]
        if args.get("notes"):
            ids = col.db.list(f"select id from cards where nid in {ids2str(ids)}")
        helper.reschedule.reschedule(None, filter_flag=True, filtered_cids=ids)
    elif tool in ("postpone", "advance", "flatten"):
        helper.answers = [str(number(value[0]))]
        getattr(getattr(helper, tool), tool)(deck(value[1]))
    elif tool == "disperse":
        helper.disperse_siblings.disperse_siblings(deck(value[0]))
    elif tool == "break":
        helper.answers = [number(value[0]), number(value[1])]
        helper.schedule_break.schedule_break(deck(value[2]))
    else:
        raise ValueError(f"comando sconosciuto: {tool}" if italian() else f"unknown command: {tool}")
    return " · ".join(helper.said) or ("Fatto" if italian() else "Done")


WINDOW_ACTIONS = {
    "browser_state": browser_state,
    "browser_search": browser_search,
    "browser_rows": browser_rows,
    "sidebar": sidebar,
    "note_info": note_info,
    "note_blank": note_blank,
    "note_duplicate": note_duplicate,
    "names": names,
    "card_info": card_info,
    "preview": preview,
    "heatmap": heatmap,
    "operation": operation,
    "fsrs_info": fsrs_info,
    "fsrs_tool": fsrs_tool,
    "duplicates": duplicates,
    "templates": templates,
    "card_queue": lambda col, args: int(col.get_card(int(args["card_id"])).queue),
    "add_media_path": lambda col, args: col.media.add_file(args["path"]),
}
