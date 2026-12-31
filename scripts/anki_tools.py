

# ------------------------------------------------------------------ collection tools

# Import, backups and checks. Each step answers with what the terminal has to show:
# {"menu"}, {"form"}, {"page"} or {"status"}. The id of a form or of an entry is the next
# step: a name and, after ":", what that step needs to remember.


def tool_menu(title: str, entries: list, note: str = "") -> dict:
    return {"menu": {"title": title, "entries": entries}, "status": note}


def tool_form(title: str, step: str, items: list = (), note: str = "") -> dict:
    return {"form": {"title": title, "id": step, "note": note, "items": list(items)}}


def form_item(label: str, value="", options=(), kind: str = "text") -> dict:
    return {"label": one_line(label), "kind": kind, "value": value, "options": list(options)}


def form_check(label: str, on: bool) -> dict:
    return form_item(label, "1" if on else "0", kind="check")


def choose(options: dict, name: str, label: str):
    """The value behind a name chosen in a form."""
    if name.strip() not in options:
        raise ValueError(f"{one_line(label)}: " + both(f"«{name}» non è nell'elenco", f"“{name}” is not in the list"))
    return options[name.strip()]


def folders() -> list[Path]:
    home, out = Path.home(), []
    config = home / ".config" / "user-dirs.dirs"
    if config.is_file():
        for name in ("DOWNLOAD", "DESKTOP", "DOCUMENTS"):
            found = re.search(rf'^XDG_{name}_DIR="(.*)"', config.read_text(), re.M)
            if found:
                out.append(Path(found[1].replace("$HOME", str(home))))
    out += [home / name for name in ("Downloads", "Scaricati", "Desktop", "Documents", "Documenti")]
    return [f for f in dict.fromkeys(out) if f.is_dir() and f != home]


def import_file(_col, _state, _values) -> dict:
    """Which file: the newest ones that can be imported are suggested."""
    found = {}
    for folder in folders():
        for pattern in ("*.apkg", "*.colpkg", "*.csv", "*.tsv", "*/*.apkg", "*/*.colpkg"):
            for path in folder.glob(pattern):
                try:
                    found[str(path)] = path.stat().st_mtime
                except OSError:
                    pass
    home = str(Path.home()) + "/"
    newest = [f"~/{path.removeprefix(home)}" if path.startswith(home) else path
              for path in sorted(found, key=found.get, reverse=True)[:300]]
    return tool_form(
        both("Importa un file", "Import a file"), "import_open",
        [form_item("File", "", newest)],
        both("Mazzi .apkg, collezioni .colpkg, testo .csv .tsv .txt.\n↓ sceglie tra i file trovati; oppure scrivi il percorso.",
             ".apkg decks, .colpkg collections, .csv .tsv .txt text.\n↓ chooses among the files found; or type the path."),
    )


def import_open(col, _state, values) -> dict:
    path = Path(values[0].strip().removeprefix("file://")).expanduser()
    if not path.is_file():
        raise ValueError(both(f"il file non esiste: {path}", f"no such file: {path}"))
    kind = path.suffix.lower()
    if kind == ".colpkg":
        return replace_form(path)
    if kind in (".apkg", ".zip"):
        return apkg_form(col, path)
    if kind in (".csv", ".tsv", ".txt"):
        return csv_form(col, path)
    raise ValueError(both(f"non so importare i file {kind or 'senza estensione'}", f"cannot import {kind or 'extensionless'} files"))


def update_choices(col) -> dict:
    from anki.import_export_pb2 import ImportAnkiPackageUpdateCondition as When

    return {
        col.tr.importing_update_if_newer(): When.IMPORT_ANKI_PACKAGE_UPDATE_CONDITION_IF_NEWER,
        col.tr.importing_update_always(): When.IMPORT_ANKI_PACKAGE_UPDATE_CONDITION_ALWAYS,
        col.tr.importing_update_never(): When.IMPORT_ANKI_PACKAGE_UPDATE_CONDITION_NEVER,
    }


def apkg_form(col, path: Path) -> dict:
    now, tr, when = col._backend.get_import_anki_package_presets(), col.tr, update_choices(col)
    name = {value: label for label, value in when.items()}
    return tool_form(
        both(f"Importa {path.name}", f"Import {path.name}"), f"import_apkg:{path}",
        [
            form_check(tr.importing_also_import_progress(), now.with_scheduling),
            form_check(tr.importing_with_deck_configs(), now.with_deck_configs),
            form_check(tr.importing_merge_notetypes(), now.merge_notetypes),
            form_item(tr.importing_update_notes(), name[now.update_notes], when),
            form_item(tr.importing_update_notetypes(), name[now.update_notetypes], when),
        ],
        both("Le carte già presenti non si duplicano. Ctrl+z annulla l'importazione.",
             "Cards you already have are not duplicated. Ctrl+z undoes the import."),
    )


def import_apkg(col, state, values) -> dict:
    from anki.import_export_pb2 import ImportAnkiPackageOptions, ImportAnkiPackageRequest

    when = update_choices(col)
    options = ImportAnkiPackageOptions(
        with_scheduling=values[0] == "1", with_deck_configs=values[1] == "1", merge_notetypes=values[2] == "1",
        update_notes=choose(when, values[3], col.tr.importing_update_notes()),
        update_notetypes=choose(when, values[4], col.tr.importing_update_notetypes()),
    )
    return import_report(col, col.import_anki_package(ImportAnkiPackageRequest(package_path=state, options=options)))


def import_report(col, response) -> dict:
    log, tr = response.log, col.tr
    lines = [one_line(tr.importing_notes_found_in_file2(notes=log.found_notes)), ""]
    for name, text in (
        ("new", tr.importing_note_added),
        ("updated", tr.importing_note_updated),
        ("duplicate", tr.importing_existing_notes_skipped),
        ("first_field_match", None),
        ("conflicting", tr.importing_conflicting_notes_skipped),
        ("missing_notetype", tr.importing_note_skipped_due_to_missing_notetype),
        ("missing_deck", tr.importing_note_skipped_due_to_missing_deck),
        ("empty_first_field", tr.importing_note_skipped_due_to_empty_first_field),
    ):
        notes = getattr(log, name)
        if not notes:
            continue
        if text is None:
            said = both(f"{len(notes)} note con lo stesso primo campo di una già presente", f"{len(notes)} notes with the same first field as an existing one")
        else:
            try:
                said = text(count=len(notes))
            except TypeError:
                said = f"{len(notes)} · {text()}"
        lines.append(one_line(said))
        if name not in ("new", "updated", "duplicate"):
            lines += [f"    {one_line(plain_text(' · '.join(note.fields)))[:90]}" for note in notes[:5]]
    return {"page": {"title": tr.importing_importing_complete(), "lines": lines}, "changed": True}


# Text files, in two steps: how to read them, then where each column goes.


def delimiters(col) -> dict:
    from anki.import_export_pb2 import CsvMetadata

    tr = col.tr
    return {
        tr.importing_tab(): CsvMetadata.TAB, tr.importing_comma(): CsvMetadata.COMMA,
        tr.importing_semicolon(): CsvMetadata.SEMICOLON, tr.importing_colon(): CsvMetadata.COLON,
        tr.importing_pipe(): CsvMetadata.PIPE, both("Spazio", "Space"): CsvMetadata.SPACE,
    }


def csv_preview(metadata) -> str:
    rows = [" │ ".join(one_line(plain_text(cell))[:24] for cell in row.vals)[:80] for row in metadata.preview[:4]]
    return "\n".join(rows)


def csv_form(col, path: Path) -> dict:
    metadata, tr = col.get_csv_metadata(str(path), None), col.tr
    names = {value: label for label, value in delimiters(col).items()}
    in_file = both("(scritto nel file)", "(written in the file)")
    if metadata.WhichOneof("notetype") == "notetype_column":
        notetype = in_file
    else:
        notetype = col.models.get(metadata.global_notetype.id)["name"]
    deck = in_file if metadata.WhichOneof("deck") != "deck_id" else col.decks.name(metadata.deck_id)
    return tool_form(
        both(f"Importa {path.name} · 1 di 2", f"Import {path.name} · 1 of 2"), f"import_csv:{path}",
        [
            form_item(tr.notetypes_notetype(), notetype, [n.name for n in col.models.all_names_and_ids()]),
            form_item(tr.decks_deck(), deck, [d.name for d in col.decks.all_names_and_ids(include_filtered=False)]),
            form_item(tr.importing_field_separator(), names[metadata.delimiter], names.values()),
            form_check(tr.importing_allow_html_in_fields(), metadata.is_html),
        ],
        csv_preview(metadata),
    )


def csv_metadata(col, path: str, values: list[str]):
    """What the file says, corrected by the first form."""
    from anki.import_export_pb2 import CsvMetadataRequest

    in_file = both("(scritto nel file)", "(written in the file)")
    request = CsvMetadataRequest(
        path=path, is_html=values[3] == "1",
        delimiter=choose(delimiters(col), values[2], col.tr.importing_field_separator()),
    )
    if values[0] != in_file:
        request.notetype_id = choose({n.name: n.id for n in col.models.all_names_and_ids()}, values[0], col.tr.notetypes_notetype())
    if values[1] != in_file:
        request.deck_id = choose({d.name: d.id for d in col.decks.all_names_and_ids(include_filtered=False)}, values[1], col.tr.decks_deck())
    return col._backend.get_csv_metadata(request)


def csv_columns(metadata) -> dict:
    columns = {both("(niente)", "(nothing)"): 0}
    for number, label in enumerate(metadata.column_labels, 1):
        columns[f"{number} · {one_line(plain_text(label))[:40]}" if label else str(number)] = number
    return columns


def csv_choices(col) -> tuple[dict, dict]:
    from anki.import_export_pb2 import CsvMetadata

    tr = col.tr
    return (
        {tr.importing_update(): CsvMetadata.UPDATE, tr.importing_preserve(): CsvMetadata.PRESERVE, tr.importing_duplicate(): CsvMetadata.DUPLICATE},
        {tr.notetypes_notetype(): CsvMetadata.NOTETYPE, tr.importing_notetype_and_deck(): CsvMetadata.NOTETYPE_AND_DECK},
    )


def import_csv(col, state, values) -> dict:
    metadata, tr = csv_metadata(col, state, values), col.tr
    names = {number: name for name, number in csv_columns(metadata).items()}
    items = []
    if metadata.WhichOneof("notetype") == "global_notetype":
        fields = col.models.field_names(col.models.get(metadata.global_notetype.id))
        mapped = list(metadata.global_notetype.field_columns)
        for index, field in enumerate(fields):
            column = mapped[index] if index < len(mapped) else 0
            items.append(form_item(field, names.get(column, names[0]), names.values()))
    items.append(form_item(tr.editing_tags(), names.get(metadata.tags_column, names[0]), names.values()))
    existing, scope = csv_choices(col)
    label = lambda options, value: next(n for n, v in options.items() if v == value)  # noqa: E731
    items += [
        form_item(tr.importing_existing_notes(), label(existing, metadata.dupe_resolution), existing),
        form_item(tr.importing_match_scope(), label(scope, metadata.match_scope), scope),
        form_item(tr.importing_tag_all_notes(), " ".join(metadata.global_tags)),
    ]
    return tool_form(
        both(f"Importa {Path(state).name} · 2 di 2", f"Import {Path(state).name} · 2 of 2"),
        "import_csv_run:" + json.dumps([state, values]), items, csv_preview(metadata),
    )


def import_csv_run(col, state, values) -> dict:
    from anki.import_export_pb2 import ImportCsvRequest

    path, first = json.loads(state)
    metadata = csv_metadata(col, path, first)
    columns, values = csv_columns(metadata), list(values)
    if metadata.WhichOneof("notetype") == "global_notetype":
        fields = col.models.field_names(col.models.get(metadata.global_notetype.id))
        mapped = [choose(columns, values.pop(0), field) for field in fields]
        if not mapped[0]:
            raise ValueError(one_line(col.tr.importing_the_first_field_of_the_note()))
        metadata.global_notetype.field_columns[:] = mapped
    metadata.tags_column = choose(columns, values[0], col.tr.editing_tags())
    existing, scope = csv_choices(col)
    metadata.dupe_resolution = choose(existing, values[1], col.tr.importing_existing_notes())
    metadata.match_scope = choose(scope, values[2], col.tr.importing_match_scope())
    metadata.global_tags[:] = values[3].split()
    del metadata.preview[:]
    return import_report(col, col.import_csv(ImportCsvRequest(path=path, metadata=metadata)))


# Backups. "replace:" is done by the server, which has to close the collection.


def replace_form(path: Path, backup: str = "") -> dict:
    title = both("Ripristina un backup", "Restore a backup") if backup else both(f"Importa {path.name}", f"Import {path.name}")
    return tool_form(
        title, f"replace:{path}",
        note=both(
            f"TUTTA la collezione, ripassi compresi, viene sostituita\n{f'con quella del {backup}' if backup else 'con quella del file'}.\n"
            "Prima salvo un backup di quella di adesso.\n"
            "Fino al riavvio non sincronizzo. Poi fai la prima sincronizzazione da Anki:\nchiederà quale copia tenere, e «Carica» tiene questa.",
            f"The WHOLE collection, reviews too, is replaced\n{f'by the one of {backup}' if backup else 'by the one in the file'}.\n"
            "A backup of the present one is saved first.\n"
            "No sync until you restart. Then do the first sync from Anki:\nit will ask which copy to keep, and “Upload” keeps this one.",
        ),
    )


def backup_folder(col) -> Path:
    return Path(col.path).parent / "backups"


def backups(col, _state, _values) -> dict:
    files = sorted(backup_folder(col).glob("*.colpkg"), key=lambda path: path.stat().st_mtime, reverse=True)
    if not files:
        return {"status": both("Non c'è nessun backup", "There are no backups")}
    entries = []
    for path in files:
        when = datetime.fromtimestamp(path.stat().st_mtime).strftime("%d/%m/%Y %H:%M")
        entries.append([when, f"{path.stat().st_size / 1e6:.1f} MB", f"restore:{path}"])
    return tool_menu(both("Ripristina un backup", "Restore a backup"), entries)


def restore(_col, state, _values) -> dict:
    path = Path(state)
    return replace_form(path, datetime.fromtimestamp(path.stat().st_mtime).strftime("%d/%m/%Y %H:%M"))


def backup_now(col, _state, _values) -> dict:
    folder = backup_folder(col)
    folder.mkdir(exist_ok=True)
    made = col.create_backup(backup_folder=str(folder), force=True, wait_for_completion=True)
    return {"status": both("Backup creato", "Backup made") if made else both("Il backup più recente è già aggiornato", "The latest backup is already up to date")}


def replace_collection(server, path: str) -> dict:
    """Put the collection of a .colpkg file in place of this one."""
    import shutil
    import tempfile

    from anki._backend import RustBackend

    if not Path(path).is_file():
        raise ValueError(both(f"il file non esiste: {path}", f"no such file: {path}"))
    profile = Path(server.path).parent
    with tempfile.TemporaryDirectory(dir=profile) as folder:
        # Making a backup may overwrite an old one, or throw it away: maybe this very one.
        chosen = shutil.copy(path, folder)
        backup_now(server.open(), "", [])
        server.close()
        try:
            RustBackend().import_collection_package(
                col_path=server.path, backup_path=chosen,
                media_folder=str(profile / "collection.media"), media_db=str(profile / "collection.media.db2"),
            )
        except Exception as error:
            raise ValueError(both(f"il file non è una collezione valida, non ho cambiato niente ({error})", f"the file is not a valid collection, nothing was changed ({error})")) from error
        finally:
            server.open()  # when it fails the old one is still there
            for client in server.clients.values():
                client.changed = True
    return {
        "status": both(
            f"Collezione sostituita: {server.col.card_count()} carte · non sincronizzo fino al riavvio",
            f"Collection replaced: {server.col.card_count()} cards · no sync until you restart",
        ),
        "changed": True, "no_sync": True,
    }


# Checks.


def check_database(col, _state, _values) -> dict:
    text, _ok = col.fix_integrity()
    return {"page": {"title": col.tr.database_check_title(), "lines": text.splitlines()}, "changed": True}


def check_media(col, _state, _values) -> dict:
    found = col.media.check()
    entries = []
    if found.unused:
        count = len(found.unused)
        entries += [
            [both(f"Mostra i {count} file non usati", f"Show the {count} unused files"), "", "media_list:unused"],
            [both(f"Sposta nel cestino i {count} file non usati…", f"Move the {count} unused files to the trash…"), "", "media_ask:trash"],
        ]
    if found.missing:
        count = len(found.missing)
        entries += [
            [both(f"Mostra i {count} file mancanti", f"Show the {count} missing files"), "", "media_list:missing"],
            [both("Etichetta le note con file mancanti", "Tag the notes with missing files"), "", "media_do:tag"],
        ]
    if found.have_trash:
        entries += [
            [both("Rimetti a posto i file del cestino", "Put the files of the trash back"), "", "media_do:restore"],
            [both("Svuota il cestino…", "Empty the trash…"), "", "media_ask:empty"],
        ]
    if not entries:
        return {"status": both("Immagini e audio a posto: niente di mancante, niente di troppo", "Images and audio are fine: nothing missing, nothing unused")}
    return tool_menu(both("Immagini e audio", "Images and audio"), entries)


def media_list(col, state, _values) -> dict:
    found = col.media.check()
    if state == "unused":
        return {"page": {"title": both("File non usati", "Unused files"), "lines": sorted(found.unused)}}
    return {"page": {"title": both("File mancanti", "Missing files"), "lines": sorted(found.missing)}}


def media_ask(col, state, _values) -> dict:
    if state == "empty":
        return tool_form(both("Svuota il cestino", "Empty the trash"), "media_do:empty", note=both(
            "I file nel cestino si eliminano per sempre, anche da AnkiWeb.", "The files in the trash are deleted for ever, from AnkiWeb too."))
    return tool_form(both("File non usati", "Unused files"), "media_do:trash", note=both(
        "Vanno nel cestino di Anki: da lì si possono rimettere a posto.\nUn file usato solo da un modello può risultare non usato, se non comincia con «_».",
        "They go to Anki's trash: they can be put back from there.\nA file used only by a template can look unused, unless it starts with “_”."))


def media_do(col, state, _values) -> dict:
    tr = col.tr
    if state == "trash":
        unused = list(col.media.check().unused)
        col.media.trash_files(unused)
        return {"status": one_line(tr.media_check_delete_unused_complete(count=len(unused)))}
    if state == "empty":
        col.media.empty_trash()
        return {"status": one_line(tr.media_check_trash_emptied())}
    if state == "restore":
        col.media.restore_trash()
        return {"status": both("File rimessi a posto", "Files put back")}
    notes = list(col.media.check().missing_media_notes)
    tag = tr.media_check_missing_media_tag()
    col.tags.bulk_add(notes, tag)
    return {"status": both(f"{len(notes)} note con l'etichetta {tag}", f"{len(notes)} notes tagged {tag}"), "changed": True}


def empty_cards(col, _state, _values) -> dict:
    report = col.get_empty_cards()
    if not report.notes:
        return {"status": one_line(col.tr.empty_cards_not_found())}
    cards = sum(len(note.card_ids) for note in report.notes)
    whole = sum(note.will_delete_note for note in report.notes)
    note = both(
        f"Carte senza domanda: {cards}, in {len(report.notes)} note.\nNote senza nessuna carta valida: {whole}.\nCtrl+z annulla.",
        f"Cards without a question: {cards}, in {len(report.notes)} notes.\nNotes with no valid card at all: {whole}.\nCtrl+z undoes.",
    )
    return tool_form(col.tr.empty_cards_delete_empty_cards(), "empty_cards_delete", [form_check(col.tr.empty_cards_preserve_notes_checkbox(), True)], note)


def empty_cards_delete(col, _state, values) -> dict:
    cards = []
    for note in col.get_empty_cards().notes:
        cards += note.card_ids[1:] if values[0] == "1" and note.will_delete_note else note.card_ids
    col.remove_cards_and_orphaned_notes(cards)
    return {"status": one_line(col.tr.empty_cards_deleted_count(cards=len(cards))), "changed": True}


def tools_menu(_col, _state, _values) -> dict:
    return tool_menu(both("Collezione", "Collection"), [
        [both("Importa un file…", "Import a file…"), "apkg, colpkg, csv", "import_file"],
        ["", "", ""],
        [both("Crea un backup adesso", "Make a backup now"), "", "backup_now"],
        [both("Ripristina un backup…", "Restore a backup…"), "", "backups"],
        ["", "", ""],
        [both("Controlla il database", "Check the database"), "", "check_database"],
        [both("Controlla immagini e audio", "Check images and audio"), "", "check_media"],
        [both("Cerca le carte vuote", "Look for empty cards"), "", "empty_cards"],
    ])


TOOLS = {step.__name__: step for step in (
    tools_menu, import_file, import_open, import_apkg, import_csv, import_csv_run, backups, restore,
    backup_now, check_database, check_media, media_list, media_ask, media_do, empty_cards, empty_cards_delete,
)}


def tool(col, args: dict) -> dict:
    name, _, state = args["step"].partition(":")
    return TOOLS[name](col, state, args.get("values", []))


WINDOW_ACTIONS["tool"] = tool
