#!/usr/bin/env python3
"""python3 -m unittest scripts.test_anki_tools — on collections made here, never the user's."""

import tempfile
import types
import unittest
from pathlib import Path

HERE = Path(__file__).parent
space: dict = {"__name__": "helper"}
exec("".join((HERE / f"anki_{part}.py").read_text() for part in ("backend", "windows", "options", "tools")), space)
space["set_language"]("en")


class Tools(unittest.TestCase):
    def setUp(self):
        self.holder = tempfile.TemporaryDirectory()
        self.folder = Path(self.holder.name)
        self.server = space["Server"](str(self.folder / "me" / "collection.anki2"), "")
        (self.folder / "me").mkdir()
        self.col = self.server.open()
        self.deck = int(self.col.decks.add_normal_deck_with_name("A").id)
        self.add("one")

    def tearDown(self):
        self.server.close()
        self.holder.cleanup()

    def add(self, front, back="back"):
        note = self.col.new_note(self.col.models.by_name("Basic"))
        note.fields = [front, back]
        self.col.add_note(note, self.deck)
        return note

    def step(self, step, *values):
        return space["tool"](self.server.open(), {"step": step, "values": list(values)})

    def fronts(self):
        return sorted(f.split("\x1f")[0] for f in self.server.open().db.list("select flds from notes"))

    def values(self, form):
        return [item["value"] for item in form["form"]["items"]]

    def test_apkg(self):
        from anki.collection import DeckIdLimit, ExportAnkiPackageOptions

        path = self.folder / "deck.apkg"
        options = ExportAnkiPackageOptions(with_scheduling=False, with_deck_configs=False, with_media=True, legacy=False)
        self.add("two")
        self.col.export_anki_package(out_path=str(path), options=options, limit=DeckIdLimit(self.deck))
        self.col.remove_notes(self.col.find_notes("two"))
        form = self.step("import_open", str(path))
        done = self.step(form["form"]["id"], *self.values(form))
        self.assertEqual(self.fronts(), ["one", "two"])
        self.assertTrue(any(line.startswith("1") for line in done["page"]["lines"]), done)
        self.col.undo()
        self.assertEqual(self.fronts(), ["one"])

    def test_csv_with_columns_in_another_order(self):
        path = self.folder / "list.csv"
        path.write_text('back a;front a;t1\n"back; b";front b;t1 t2\nnew;one;\n')
        form = self.step("import_open", str(path))
        first = self.values(form)
        self.assertEqual(first[2], "Semicolon")
        first[0], first[1] = "Basic", "A"
        form = self.step(form["form"]["id"], *first)
        columns = form["form"]["items"][0]["options"]
        second = self.values(form)
        second[0], second[1], second[2] = columns[2], columns[1], columns[3]
        second[-1] = "csv"
        self.step(form["form"]["id"], *second)
        self.assertEqual(self.fronts(), ["front a", "front b", "one"])
        note = self.col.get_note(self.col.find_notes('"front b"')[0])
        self.assertEqual((note.fields[1], sorted(note.tags)), ("back; b", ["csv", "t1", "t2"]))
        self.assertEqual(self.col.get_note(self.col.find_notes("front:one")[0]).fields[1], "new")

    def test_wrong_choices_are_refused(self):
        path = self.folder / "list.csv"
        path.write_text("a,b\n")
        with self.assertRaises(ValueError):
            self.step(f"import_csv:{path}", "No such type", "A", "Comma", "0")
        for file in (str(self.folder / "none.apkg"), str(self.folder)):
            with self.assertRaises(ValueError):
                self.step("import_open", file)

    def test_backup_and_restore(self):
        self.step("backup_now")
        backup = max((self.folder / "me" / "backups").glob("*.colpkg"))
        backup = backup.rename(backup.with_name("backup-2026-01-02-03.04.05.colpkg"))
        self.add("later")
        (entry,) = [e for e in self.step("backups")["menu"]["entries"] if e[2] == f"restore:{backup}"]
        form = self.step(entry[2])
        client = types.SimpleNamespace(changed=False)
        self.server.clients = {1: client}
        answer = self.server.answer(client, {"action": "tool", "args": {"step": form["form"]["id"], "values": []}})
        self.assertTrue(answer["no_sync"] and client.changed)
        self.assertEqual(self.fronts(), ["one"])
        self.assertTrue(self.server.col.schema_changed(), "AnkiWeb must ask which copy to keep")
        newer = [p for p in backup.parent.glob("*.colpkg") if p != backup]
        self.assertTrue(newer, "the replaced collection has its own backup")

    def test_a_broken_package_leaves_everything_as_it_was(self):
        path = self.folder / "broken.colpkg"
        path.write_bytes(b"nothing")
        client = types.SimpleNamespace(changed=False)
        with self.assertRaises(Exception):
            self.server.answer(client, {"action": "tool", "args": {"step": f"replace:{path}", "values": []}})
        self.assertEqual(self.fronts(), ["one"])

    def test_media(self):
        media = Path(self.col.media.dir())
        self.assertIn("status", self.step("check_media"))
        (media / "extra.jpg").write_bytes(b"x")
        self.add('<img src="none.jpg">')
        self.assertEqual(self.step("media_list:unused")["page"]["lines"], ["extra.jpg"])
        self.assertEqual(self.step("media_list:missing")["page"]["lines"], ["none.jpg"])
        self.step("media_do:trash")
        self.assertFalse((media / "extra.jpg").exists())
        self.step("media_do:restore")
        self.assertTrue((media / "extra.jpg").exists())
        self.step("media_do:tag")
        self.assertEqual(len(self.col.find_notes("tag:missing-media")), 1)

    def test_empty_cards(self):
        self.assertIn("status", self.step("empty_cards"))
        note = self.col.new_note(self.col.models.by_name("Cloze"))
        note.fields[0] = "{{c1::a}} {{c2::b}}"
        self.col.add_note(note, self.deck)
        note.fields[0] = "{{c1::a}}"
        self.col.update_note(note)
        form = self.step("empty_cards")
        self.step(form["form"]["id"], "1")
        self.assertEqual(len(self.col.find_cards(f"nid:{note.id}")), 1)

    def test_database(self):
        self.assertTrue(self.step("check_database")["page"]["lines"])

    def test_every_step_named_in_a_menu_exists(self):
        for _label, _hint, step in self.step("tools_menu")["menu"]["entries"]:
            self.assertTrue(not step or step in space["TOOLS"], step)


if __name__ == "__main__":
    unittest.main()
