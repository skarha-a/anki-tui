#!/usr/bin/env python3
"""python3 -m unittest scripts.test_anki_options — on collections made here, never the user's."""

import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).parent
space: dict = {"__name__": "helper"}
exec("".join((HERE / f"anki_{part}.py").read_text() for part in ("backend", "windows", "options")), space)
space["set_language"]("it")


class Options(unittest.TestCase):
    def setUp(self):
        self.folder = tempfile.TemporaryDirectory()
        self.col = space["Collection"](str(Path(self.folder.name) / "c.anki2"))
        self.deck = int(self.col.decks.add_normal_deck_with_name("A").id)
        self.child = int(self.col.decks.add_normal_deck_with_name("A::B").id)

    def tearDown(self):
        self.col.close()
        self.folder.cleanup()

    def state(self, deck=None):
        return space["options_state"](self.col, {"deck_id": deck or self.deck})

    def save(self, presets, preset="1", values=None, **more):
        now = self.state()["values"]
        return space["options_save"](
            self.col,
            {"deck_id": self.deck, "preset": preset, "presets": presets, "values": {**now, **(values or {})}, **more},
        )

    def config(self, preset="1"):
        data = self.col.decks.get_deck_configs_for_update(self.deck)
        return next(e.config for e in data.all_config if str(e.config.id) == preset)

    def test_saving_without_changes_changes_nothing(self):
        before = self.config().config.SerializeToString()
        self.save([])
        self.assertEqual(self.config().config.SerializeToString(), before)

    def test_every_value_survives_being_written_as_shown(self):
        state = self.state()
        before = self.config().config
        self.save([{"id": "1", "values": state["presets"][0]["values"]}])
        after = self.state()
        self.assertEqual(after["presets"][0]["values"], state["presets"][0]["values"])
        self.assertAlmostEqual(self.config().config.desired_retention, before.desired_retention)

    def test_only_the_changed_fields_change(self):
        before = self.config().config
        self.save([{"id": "1", "values": {"new_per_day": "7", "learn_steps": "30s 10 2h 1g", "desired_retention": "85%", "easy_days.1": "0"}}])
        after = self.config().config
        self.assertEqual(after.new_per_day, 7)
        self.assertEqual([round(s, 3) for s in after.learn_steps], [0.5, 10, 120, 1440])
        self.assertAlmostEqual(after.desired_retention, 0.85, 5)
        self.assertEqual(list(after.easy_days_percentages), [1, 0, 1, 1, 1, 1, 1])
        for name in ("new_per_day", "learn_steps", "desired_retention", "easy_days_percentages"):
            after.ClearField(name)
            before.ClearField(name)
        self.assertEqual(after, before)
        self.assertEqual(self.state()["presets"][0]["values"]["learn_steps"], "30s 10m 2h 1d")

    def test_limits_of_the_deck(self):
        self.save([], values={"deck.new": "5", "deck.new_today": "9", "deck.review": "", "deck.desired_retention": "80"})
        now = self.state()["values"]
        self.assertEqual((now["deck.new"], now["deck.new_today"], now["deck.review"], now["deck.desired_retention"]), ("5", "9", "", "80%"))
        self.assertEqual(self.state(self.child)["values"]["deck.new"], "")
        self.save([], values={"deck.new": "", "deck.new_today": "", "deck.desired_retention": ""})
        now = self.state()["values"]
        self.assertEqual((now["deck.new"], now["deck.new_today"], now["deck.desired_retention"]), ("", "", ""))

    def test_new_copied_renamed_and_removed_presets(self):
        self.save([{"id": "-1", "from": "1", "name": "Mio", "values": {"new_per_day": "3"}}], preset="-1")
        state = self.state()
        mine = next(p for p in state["presets"] if p["name"] == "Mio")
        self.assertEqual((state["preset"], mine["uses"], mine["values"]["new_per_day"]), (mine["id"], 1, "3"))
        self.assertEqual(self.state(self.child)["preset"], "1")
        self.save([{"id": mine["id"], "name": "Altro"}], preset=mine["id"], mode="children")
        self.assertEqual(self.state(self.child)["preset"], mine["id"])
        self.assertEqual(self.config(mine["id"]).name, "Altro")
        self.save([], preset="1", removed=[mine["id"]])
        self.assertEqual([p["id"] for p in self.state()["presets"]], ["1"])

    def test_collection_wide_switches(self):
        self.save([], values={"all.fsrs": "1", "all.apply_all_parent_limits": "1"})
        now = self.state()["values"]
        self.assertEqual((now["all.fsrs"], now["all.apply_all_parent_limits"], now["all.new_cards_ignore_review_limit"]), ("1", "1", "0"))

    def test_mistakes_are_refused_and_nothing_is_saved(self):
        before = self.config().config
        for key, text in (
            ("new_per_day", "x"), ("new_per_day", "-1"), ("learn_steps", "10x"), ("desired_retention", "20%"),
            ("params", "1 2 3"), ("ignore_revlogs_before_date", "ieri"), ("leech_threshold", "0"), ("easy_multiplier", "abc"),
        ):
            with self.assertRaises(ValueError, msg=f"{key}={text}"):
                self.save([{"id": "1", "values": {"reviews_per_day": "1", key: text}}])
        with self.assertRaises(ValueError):
            self.save([{"id": "1", "values": {f"easy_days.{i}": "0" for i in range(7)}}])
        self.assertEqual(self.config().config, before)

    def test_choices_cover_every_value_of_anki(self):
        from anki.deck_config_pb2 import DeckConfig

        fields = DeckConfig.Config.DESCRIPTOR.fields_by_name
        for row in space["option_rows"](self.col):
            field = fields.get(row.get("key"))
            if field is not None and field.enum_type:
                self.assertEqual(sorted(int(v) for v, _ in row["choices"]), sorted(v.number for v in field.enum_type.values), row["key"])

    def test_undo(self):
        self.save([{"id": "1", "values": {"new_per_day": "7"}}])
        self.col.undo()
        self.assertEqual(self.config().config.new_per_day, 20)


if __name__ == "__main__":
    unittest.main()
