

# ------------------------------------------------------------------ deck options

# Every row of the options page: section, or (key, kind, label, help, when, extra).
# Keys: a field of the preset; "deck.*" belongs to this deck; "all.*" to the whole collection.
# `when`: "fsrs" or "sm2" rows show only with that scheduler, as in Anki.


def both(it: str, en: str) -> str:
    return it if italian() else en


def option_rows(col) -> list[dict]:
    from anki.deck_config_pb2 import DeckConfig

    tr, rows = col.tr, []
    config = DeckConfig.Config

    def text(name):
        value = getattr(tr, name, None)
        return one_line(re.sub(r"[`*]", "", value())) if value else ""

    def section(title):
        rows.append({"section": title})

    def row(key, kind, label, help="", when="", choices=()):  # noqa: A002
        rows.append({
            "key": key, "kind": kind, "label": label, "when": when,
            "help": text(help) if help else "",
            "choices": [[str(value), name] for value, name in choices],
        })

    def limit(field, label, help):  # noqa: A002
        for key, whose in (
            (f"{field}_per_day", tr.deck_config_shared_preset()),
            (f"deck.{'new' if field == 'new' else 'review'}", tr.deck_config_deck_only()),
            (f"deck.{'new' if field == 'new' else 'review'}_today", tr.deck_config_today_only()),
        ):
            row(key, "limit" if key.startswith("deck.") else "int", f"{label} · {whose.lower()}", help)

    mix = lambda: [  # noqa: E731
        (config.REVIEW_MIX_MIX_WITH_REVIEWS, tr.deck_config_review_mix_mix_with_reviews()),
        (config.REVIEW_MIX_AFTER_REVIEWS, tr.deck_config_review_mix_show_after_reviews()),
        (config.REVIEW_MIX_BEFORE_REVIEWS, tr.deck_config_review_mix_show_before_reviews()),
    ]

    section(tr.deck_config_daily_limits())
    limit("new", tr.scheduling_new_cardsday(), "deck_config_new_limit_tooltip")
    limit("reviews", tr.scheduling_maximum_reviewsday(), "deck_config_review_limit_tooltip")
    row("all.new_cards_ignore_review_limit", "bool", tr.deck_config_new_cards_ignore_review_limit(), "deck_config_new_cards_ignore_review_limit_tooltip")
    row("all.apply_all_parent_limits", "bool", tr.deck_config_apply_all_parent_limits(), "deck_config_apply_all_parent_limits_tooltip")

    section(tr.scheduling_new_cards())
    row("learn_steps", "steps", tr.deck_config_learning_steps(), "deck_config_learning_steps_tooltip")
    row("graduating_interval_good", "int", tr.scheduling_graduating_interval(), "deck_config_graduating_interval_tooltip", "sm2")
    row("graduating_interval_easy", "int", tr.scheduling_easy_interval(), "deck_config_easy_interval_tooltip", "sm2")
    row("new_card_insert_order", "choice", tr.deck_config_new_insertion_order(), "deck_config_new_insertion_order_tooltip", "", [
        (config.NEW_CARD_INSERT_ORDER_DUE, tr.deck_config_new_insertion_order_sequential()),
        (config.NEW_CARD_INSERT_ORDER_RANDOM, tr.deck_config_new_insertion_order_random()),
    ])

    section(tr.scheduling_lapses())
    row("relearn_steps", "steps", tr.deck_config_relearning_steps(), "deck_config_relearning_steps_tooltip")
    row("minimum_lapse_interval", "int", tr.scheduling_minimum_interval(), "deck_config_minimum_interval_tooltip", "sm2")
    row("leech_threshold", "int", tr.scheduling_leech_threshold(), "deck_config_leech_threshold_tooltip")
    row("leech_action", "choice", tr.scheduling_leech_action(), "deck_config_leech_action_tooltip", "", [
        (config.LEECH_ACTION_SUSPEND, tr.actions_suspend_card()),
        (config.LEECH_ACTION_TAG_ONLY, tr.scheduling_tag_only()),
    ])

    section(tr.deck_config_ordering_title())
    row("new_card_gather_priority", "choice", tr.deck_config_new_gather_priority(), "deck_config_new_gather_priority_tooltip_3", "", [
        (config.NEW_CARD_GATHER_PRIORITY_DECK, tr.deck_config_new_gather_priority_deck()),
        (config.NEW_CARD_GATHER_PRIORITY_DECK_THEN_RANDOM_NOTES, tr.deck_config_new_gather_priority_deck_then_random_notes()),
        (config.NEW_CARD_GATHER_PRIORITY_LOWEST_POSITION, tr.deck_config_new_gather_priority_position_lowest_first()),
        (config.NEW_CARD_GATHER_PRIORITY_HIGHEST_POSITION, tr.deck_config_new_gather_priority_position_highest_first()),
        (config.NEW_CARD_GATHER_PRIORITY_RANDOM_NOTES, tr.deck_config_new_gather_priority_random_notes()),
        (config.NEW_CARD_GATHER_PRIORITY_RANDOM_CARDS, tr.deck_config_new_gather_priority_random_cards()),
    ])
    row("new_card_sort_order", "choice", tr.deck_config_new_card_sort_order(), "deck_config_new_card_sort_order_tooltip_2", "", [
        (config.NEW_CARD_SORT_ORDER_TEMPLATE, tr.deck_config_sort_order_template_then_gather()),
        (config.NEW_CARD_SORT_ORDER_NO_SORT, tr.deck_config_sort_order_gather()),
        (config.NEW_CARD_SORT_ORDER_TEMPLATE_THEN_RANDOM, tr.deck_config_sort_order_card_template_then_random()),
        (config.NEW_CARD_SORT_ORDER_RANDOM_NOTE_THEN_TEMPLATE, tr.deck_config_sort_order_random_note_then_template()),
        (config.NEW_CARD_SORT_ORDER_RANDOM_CARD, tr.deck_config_sort_order_random()),
    ])
    row("new_mix", "choice", tr.deck_config_new_review_priority(), "deck_config_new_review_priority_tooltip", "", mix())
    row("interday_learning_mix", "choice", tr.deck_config_interday_step_priority(), "deck_config_interday_step_priority_tooltip", "", mix())
    # A low ease is a high difficulty: with FSRS the same two orders have the other name.
    for when, low, high in (
        ("fsrs", tr.deck_config_sort_order_descending_difficulty(), tr.deck_config_sort_order_ascending_difficulty()),
        ("sm2", tr.deck_config_sort_order_ascending_ease(), tr.deck_config_sort_order_descending_ease()),
    ):
        row("review_order", "choice", tr.deck_config_review_sort_order(), "deck_config_review_sort_order_tooltip", when, [
            (config.REVIEW_CARD_ORDER_DAY, tr.deck_config_sort_order_due_date_then_random()),
            (config.REVIEW_CARD_ORDER_DAY_THEN_DECK, tr.deck_config_sort_order_due_date_then_deck()),
            (config.REVIEW_CARD_ORDER_DECK_THEN_DAY, tr.deck_config_sort_order_deck_then_due_date()),
            (config.REVIEW_CARD_ORDER_INTERVALS_ASCENDING, tr.deck_config_sort_order_ascending_intervals()),
            (config.REVIEW_CARD_ORDER_INTERVALS_DESCENDING, tr.deck_config_sort_order_descending_intervals()),
            (config.REVIEW_CARD_ORDER_EASE_ASCENDING, low),
            (config.REVIEW_CARD_ORDER_EASE_DESCENDING, high),
            (config.REVIEW_CARD_ORDER_RETRIEVABILITY_ASCENDING, tr.deck_config_sort_order_retrievability_ascending()),
            (config.REVIEW_CARD_ORDER_RETRIEVABILITY_DESCENDING, tr.deck_config_sort_order_retrievability_descending()),
            (config.REVIEW_CARD_ORDER_RELATIVE_OVERDUENESS, both("Ritardo relativo", "Relative overdueness")),
            (config.REVIEW_CARD_ORDER_RANDOM, tr.deck_config_sort_order_random()),
            (config.REVIEW_CARD_ORDER_ADDED, both("Prima le aggiunte da più tempo", "Oldest added first")),
            (config.REVIEW_CARD_ORDER_REVERSE_ADDED, both("Prima le ultime aggiunte", "Latest added first")),
        ])

    section("FSRS")
    row("all.fsrs", "bool", "FSRS", "deck_config_fsrs_tooltip")
    row("desired_retention", "percent", f"{tr.deck_config_desired_retention()} · {tr.deck_config_shared_preset().lower()}", "deck_config_desired_retention_tooltip", "fsrs")
    row("deck.desired_retention", "percent_or_empty", f"{tr.deck_config_desired_retention()} · {tr.deck_config_deck_only().lower()}", "deck_config_desired_retention_tooltip", "fsrs")
    row("params", "params", tr.deck_config_weights(), "deck_config_weights_tooltip2", "fsrs")
    row("param_search", "text", both("Ottimizza sulle carte trovate da", "Optimize on the cards found by"), "", "fsrs")
    rows[-1]["help"] = both(
        "Ricerca, come nel browser. Vuota: tutte le carte del preset non sospese.",
        "A search, as in the browser. Empty: all the cards of the preset that are not suspended.",
    )
    row("all.reschedule", "bool", tr.deck_config_reschedule_cards_on_change(), "deck_config_reschedule_cards_on_change_tooltip", "fsrs")
    row("all.fsrs_health_check", "bool", tr.deck_config_health_check(), "deck_config_health_check_tooltip1", "fsrs")
    row("historical_retention", "percent", tr.deck_config_historical_retention(), "deck_config_historical_retention_tooltip", "fsrs")
    row("ignore_revlogs_before_date", "date", tr.deck_config_ignore_before(), "deck_config_ignore_before_tooltip_2", "fsrs")

    section(tr.deck_config_bury_title())
    row("bury_new", "bool", tr.deck_config_bury_new_siblings(), "deck_config_bury_new_tooltip")
    row("bury_reviews", "bool", tr.deck_config_bury_review_siblings(), "deck_config_bury_review_tooltip")
    row("bury_interday_learning", "bool", tr.deck_config_bury_interday_learning_siblings(), "deck_config_bury_interday_learning_tooltip")

    section(tr.deck_config_easy_days_title())
    for number, day in enumerate(("monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday")):
        row(f"easy_days.{number}", "choice", getattr(tr, f"deck_config_easy_days_{day}")(), "deck_config_easy_days_change", "", [
            ("1", tr.deck_config_easy_days_normal()),
            ("0.5", tr.deck_config_easy_days_reduced()),
            ("0", tr.deck_config_easy_days_minimum()),
        ])

    section(tr.deck_config_advanced_title())
    row("maximum_review_interval", "int", tr.scheduling_maximum_interval(), "deck_config_maximum_interval_tooltip")
    row("cap_answer_time_to_secs", "int", tr.deck_config_maximum_answer_secs(), "deck_config_maximum_answer_secs_tooltip")
    row("initial_ease", "float", tr.scheduling_starting_ease(), "deck_config_starting_ease_tooltip", "sm2")
    row("easy_multiplier", "float", tr.scheduling_easy_bonus(), "deck_config_easy_bonus_tooltip", "sm2")
    row("interval_multiplier", "float", tr.scheduling_interval_modifier(), "deck_config_interval_modifier_tooltip", "sm2")
    row("hard_multiplier", "float", tr.scheduling_hard_interval(), "deck_config_hard_interval_tooltip", "sm2")
    row("lapse_multiplier", "float", tr.scheduling_new_interval(), "deck_config_new_interval_tooltip", "sm2")

    section(both("Solo in Anki, non nel terminale", "Only in Anki, not in the terminal"))
    row("disable_autoplay", "bool", tr.deck_config_disable_autoplay(), "deck_config_disable_autoplay_tooltip")
    row("skip_question_when_replaying_answer", "bool", tr.deck_config_skip_question_when_replaying(), "deck_config_always_include_question_audio_tooltip")
    row("show_timer", "bool", tr.scheduling_show_answer_timer(), "deck_config_show_answer_timer_tooltip")
    row("stop_timer_on_answer", "bool", tr.deck_config_stop_timer_on_answer(), "deck_config_stop_timer_on_answer_tooltip")
    row("seconds_to_show_question", "float", tr.deck_config_seconds_to_show_question(), "deck_config_seconds_to_show_question_tooltip_3")
    row("seconds_to_show_answer", "float", tr.deck_config_seconds_to_show_answer(), "deck_config_seconds_to_show_answer_tooltip_2")
    row("wait_for_audio", "bool", tr.deck_config_wait_for_audio(), "deck_config_wait_for_audio_tooltip_2")
    row("question_action", "choice", tr.deck_config_question_action(), "deck_config_question_action_tool_tip", "", [
        (config.QUESTION_ACTION_SHOW_ANSWER, tr.deck_config_question_action_show_answer()),
        (config.QUESTION_ACTION_SHOW_REMINDER, tr.deck_config_question_action_show_reminder()),
    ])
    row("answer_action", "choice", tr.deck_config_answer_action(), "deck_config_answer_action_tooltip_2", "", [
        (config.ANSWER_ACTION_BURY_CARD, tr.studying_bury_card()),
        (config.ANSWER_ACTION_ANSWER_AGAIN, tr.deck_config_answer_again()),
        (config.ANSWER_ACTION_ANSWER_GOOD, tr.deck_config_answer_good()),
        (config.ANSWER_ACTION_ANSWER_HARD, tr.deck_config_answer_hard()),
        (config.ANSWER_ACTION_SHOW_REMINDER, tr.deck_config_show_reminder()),
    ])
    return rows


# "g" is what Anki's Italian help calls a day.
STEP_UNITS = {"s": 1 / 60, "m": 1.0, "h": 60.0, "d": 1440.0, "g": 1440.0}


def short(number: float) -> str:
    """As few digits as a 32-bit value needs."""
    return f"{number:.6g}"


def steps_text(minutes) -> str:
    out = []
    for step in minutes:
        unit = next((u for u in "dhm" if step >= STEP_UNITS[u] and abs(step / STEP_UNITS[u] % 1) < 1e-6), None)
        unit = unit or ("s" if abs(step * 60 - round(step * 60)) < 1e-3 else "m")
        out.append(f"{short(round(step / STEP_UNITS[unit], 4))}{unit}")
    return " ".join(out)


def option_text(config, key: str, kind: str) -> str:
    """A field of a preset as the page shows it."""
    if key == "params":
        found = config.fsrs_params_6 or config.fsrs_params_5 or config.fsrs_params_4
        return ", ".join(f"{p:.4f}" for p in found)
    if key.startswith("easy_days."):
        days = list(config.easy_days_percentages) or [1.0] * 7
        return min(("1", "0.5", "0"), key=lambda load: abs(float(load) - days[int(key[-1])]))
    value = getattr(config, key)
    if kind == "steps":
        return steps_text(value)
    if kind == "percent":
        return f"{short(round(value * 100, 2))}%"
    if kind == "bool":
        return "1" if value else "0"
    if kind == "float":
        return short(value)
    return str(value)


def option_value(text: str, kind: str, label: str):
    """What was typed, checked."""
    text = text.strip()

    def wrong(it, en):
        return ValueError(f"{label}: {it if italian() else en}")

    if kind in ("limit", "percent_or_empty") and not text:
        return None
    if kind in ("int", "limit"):
        if not re.fullmatch(r"\d{1,9}", text):
            raise wrong("serve un numero intero", "a whole number is needed")
        return int(text)
    if kind in ("float", "percent", "percent_or_empty"):
        try:
            value = float(text.rstrip("% ").replace(",", "."))
        except ValueError:
            raise wrong("serve un numero", "a number is needed") from None
        if not 0 <= value < 1e6:
            raise wrong("valore non valido", "invalid value")
        if kind == "float":
            return value
        value = value if value <= 1 and "%" not in text else value / 100
        if not 0.7 <= value <= 0.99:
            raise wrong("tra 70% e 99%", "between 70% and 99%")
        return value
    if kind == "steps":
        out = []
        for word in text.replace(",", " ").split():
            found = re.fullmatch(r"(\d+(?:\.\d+)?)([smhdg]?)", word)
            if not found or float(found[1]) <= 0:
                raise wrong(f"«{word}» non è un passo (esempi: 30s 10m 2h 1d)", f"“{word}” is not a step (examples: 30s 10m 2h 1d)")
            out.append(float(found[1]) * STEP_UNITS[found[2] or "m"])
        return out
    if kind == "params":
        try:
            values = [float(word) for word in re.split(r"[,\s]+", text) if word]
        except ValueError:
            values = [0.0]
        if len(values) not in (0, 17, 19, 21):
            raise wrong("servono 17, 19 o 21 numeri, oppure niente", "17, 19 or 21 numbers are needed, or none")
        return values
    if kind == "date":
        from datetime import date

        try:
            return str(date.fromisoformat(text)) if text else ""
        except ValueError:
            raise wrong("serve una data come 2026-01-31", "a date like 2026-01-31 is needed") from None
    if kind == "bool":
        return text == "1"
    return text


# Smallest and largest whole numbers, as in Anki's page.
OPTION_RANGES = {
    "leech_threshold": (1, 9999), "maximum_review_interval": (1, 36500), "cap_answer_time_to_secs": (1, 7200),
    "graduating_interval_good": (1, 36500), "graduating_interval_easy": (1, 36500), "minimum_lapse_interval": (1, 36500),
    "initial_ease": (1.31, 5), "easy_multiplier": (1, 5), "interval_multiplier": (0.5, 2),
    "hard_multiplier": (0.5, 1.3), "lapse_multiplier": (0, 1),
}


def change_option(config, key: str, text: str, row: dict) -> None:
    value = option_value(text, row["kind"], row["label"])
    low, high = OPTION_RANGES.get(key, (0, 9999 if row["kind"] == "int" else 1e6))
    if row["kind"] in ("int", "float") and not low <= value <= high:
        raise ValueError(f"{row['label']}: tra {low} e {high}" if italian() else f"{row['label']}: between {low} and {high}")
    if key == "params":
        config.fsrs_params_6[:] = value
        if not value:  # the older ones would come back
            del config.fsrs_params_5[:]
            del config.fsrs_params_4[:]
    elif key.startswith("easy_days."):
        days = list(config.easy_days_percentages) or [1.0] * 7
        days[int(key[-1])] = float(value)
        config.easy_days_percentages[:] = days
    elif row["kind"] == "steps":
        getattr(config, key)[:] = value
    elif row["kind"] == "choice":
        setattr(config, key, int(value))
    else:
        setattr(config, key, value)


def options_state(col, args: dict) -> dict:
    """Everything the page shows. Values are texts; the page sends back only what changed."""
    data = col.decks.get_deck_configs_for_update(int(args["deck_id"]))
    rows = option_rows(col)
    fields = {r["key"]: r["kind"] for r in rows if "key" in r and not r["key"].startswith(("deck.", "all."))}
    limits = data.current_deck.limits

    def optional(name, active=True):
        return str(getattr(limits, name)) if active and limits.HasField(name) else ""

    values = {
        "deck.new": optional("new"),
        "deck.review": optional("review"),
        "deck.new_today": optional("new_today", limits.new_today_active),
        "deck.review_today": optional("review_today", limits.review_today_active),
        "deck.desired_retention": f"{short(round(limits.desired_retention * 100, 2))}%" if limits.HasField("desired_retention") else "",
        "all.reschedule": "0",
    }
    for name in ("fsrs", "fsrs_health_check", "new_cards_ignore_review_limit", "apply_all_parent_limits"):
        values[f"all.{name}"] = "1" if getattr(data, name) else "0"
    return {
        "deck": data.current_deck.name,
        "preset": str(data.current_deck.config_id),
        "presets": [
            {
                "id": str(extra.config.id),
                "name": extra.config.name,
                "uses": extra.use_count,
                "values": {key: option_text(extra.config.config, key, kind) for key, kind in fields.items()},
            }
            for extra in sorted(data.all_config, key=lambda extra: extra.config.name.lower())
        ],
        "defaults": {key: option_text(data.defaults.config, key, kind) for key, kind in fields.items()},
        "values": values,
        "rows": rows,
        "optimized_days_ago": data.days_since_last_fsrs_optimize,
    }


def edited_presets(col, data, presets: list[dict]) -> dict:
    """The presets sent by the page (only names and values that changed) over the saved ones."""
    from anki.deck_config_pb2 import DeckConfig

    rows = {r["key"]: r for r in option_rows(col) if "key" in r}
    saved = {str(extra.config.id): extra.config for extra in data.all_config}
    out = {}
    for preset in presets:
        fresh = DeckConfig()
        if preset["id"] in saved:
            fresh.CopyFrom(saved[preset["id"]])
        else:  # new, or a copy of another one
            fresh.CopyFrom(saved.get(preset.get("from") or "", data.defaults))
            fresh.id = 0
        name = preset.get("name", fresh.name).strip()
        if not name:
            raise ValueError("il preset deve avere un nome" if italian() else "the preset needs a name")
        fresh.name = name
        for key, text in preset.get("values", {}).items():
            change_option(fresh.config, key, text, rows[key])
        days = list(fresh.config.easy_days_percentages)
        if days and 1.0 not in days and any(key.startswith("easy_days.") for key in preset.get("values", {})):
            raise ValueError(one_line(col.tr.deck_config_easy_days_no_normal_days()))
        out[preset["id"]] = fresh
    return out


def options_save(col, args: dict) -> str:
    from anki.deck_config_pb2 import UpdateDeckConfigsMode, UpdateDeckConfigsRequest

    data = col.decks.get_deck_configs_for_update(int(args["deck_id"]))
    rows = {r["key"]: r for r in option_rows(col) if "key" in r}
    presets = edited_presets(col, data, args["presets"])
    chosen = args["preset"]
    if chosen not in presets:
        presets.update(edited_presets(col, data, [{"id": chosen}]))
    limits = type(data.current_deck.limits)()
    for name in ("new", "review", "new_today", "review_today", "desired_retention"):
        key = f"deck.{name}"
        value = option_value(args["values"][key], rows[key]["kind"], rows[key]["label"])
        if value is not None:
            setattr(limits, name, value)
            if name.endswith("_today"):
                setattr(limits, f"{name}_active", True)
    modes = {
        "": UpdateDeckConfigsMode.UPDATE_DECK_CONFIGS_MODE_NORMAL,
        "children": UpdateDeckConfigsMode.UPDATE_DECK_CONFIGS_MODE_APPLY_TO_CHILDREN,
        "optimize": UpdateDeckConfigsMode.UPDATE_DECK_CONFIGS_MODE_COMPUTE_ALL_PARAMS,
    }
    on = lambda name: args["values"][f"all.{name}"] == "1"  # noqa: E731
    col.decks.update_deck_configs(UpdateDeckConfigsRequest(
        target_deck_id=int(args["deck_id"]),
        # The preset of this deck goes last: Anki tells it from the others by that.
        configs=[config for key, config in presets.items() if key != chosen] + [presets[chosen]],
        removed_config_ids=[int(key) for key in args.get("removed", [])],
        mode=modes[args.get("mode", "")],
        card_state_customizer=data.card_state_customizer,
        limits=limits,
        new_cards_ignore_review_limit=on("new_cards_ignore_review_limit"),
        fsrs=on("fsrs"),
        apply_all_parent_limits=on("apply_all_parent_limits"),
        fsrs_reschedule=on("reschedule"),
        fsrs_health_check=on("fsrs_health_check"),
    ))
    name = presets[chosen].name
    return f"Opzioni salvate · preset {name}" if italian() else f"Options saved · preset {name}"


def options_optimize(col, args: dict) -> dict:
    """New FSRS parameters for a preset as it is on the page. Nothing is saved."""
    from datetime import datetime

    data = col.decks.get_deck_configs_for_update(int(args["deck_id"]))
    preset = edited_presets(col, data, [args["preset"]])[args["preset"]["id"]]
    config = preset.config
    current = [float(p) for p in option_text(config, "params", "params").split(", ") if p]
    saved = next((e.config.name for e in data.all_config if str(e.config.id) == args["preset"]["id"]), None)
    if saved is None:
        raise ValueError("salva prima il preset nuovo" if italian() else "save the new preset first")
    name = saved.replace("\\", "\\\\").replace('"', '\\"')
    # Relearning steps that end within the day, as Anki counts them.
    total = same_day = 0
    for step in config.relearn_steps:
        total += step
        if total >= 1440:
            break
        same_day += 1
    since = config.ignore_revlogs_before_date
    found = col._backend.compute_fsrs_params(
        search=config.param_search or f'preset:"{name}" -is:suspended',
        current_params=current,
        ignore_revlogs_before_ms=max(0, int(datetime.fromisoformat(since).timestamp() * 1000)) if since else 0,
        num_of_relearning_steps=same_day,
        health_check=args.get("health_check") == "1",
    )
    said = []
    if found.HasField("health_check_passed"):
        said.append(col.tr.deck_config_fsrs_good_fit() if found.health_check_passed else col.tr.deck_config_fsrs_bad_fit_warning())
    params = ", ".join(f"{p:.4f}" for p in found.params)
    if not found.fsrs_items:
        said.insert(0, col.tr.deck_config_fsrs_params_no_reviews())
        params = ""
    elif not params or params == ", ".join(f"{p:.4f}" for p in current):
        said.insert(0, col.tr.deck_config_fsrs_params_optimal())
        params = ""
    else:
        said.insert(0, f"Nuovi parametri, da {found.fsrs_items} ripassi: salva per usarli" if italian() else f"New parameters, from {found.fsrs_items} reviews: save to use them")
    return {"params": params, "lines": [line for text in said for line in text.splitlines()]}


WINDOW_ACTIONS.update({
    "options_state": options_state,
    "options_save": options_save,
    "options_optimize": options_optimize,
})
