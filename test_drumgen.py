"""Comprehensive test suite for drumgen."""

import os
import tempfile

import mido
import pytest

from assembler import (
    assemble, assemble_arrangement, assemble_layered,
    parse_arrangement, realize_probability_grid, extract_layer,
    realize_euclidean, _euclid_pattern, _trig_allows,
    _normalize_grid, _validate_physical_constraints, _resolve_layer_conflicts,
    _consolidate_time_signatures, _adapt_to_bar, LAYER_GROUPS,
)
from cell_library import (
    CELLS, STYLE_POOLS, SECTION_LOANS, SECTION_PREFERENCES,
    get_cell, get_pool, get_cell_for_section, get_section_loan, get_fill_cells,
)
from humanizer import Humanizer, get_cluster_amount, infer_section_type
from midi_engine import position_to_ticks, calculate_bar_start_ticks, write_midi, DEFAULT_PPQ, unique_filepath


# ── Helpers ───────────────────────────────────────────────────────────────────

BUILTIN_CELLS = {name: cell for name, cell in CELLS.items()
                 if cell.get("source") != "imported"}

VALID_INSTRUMENTS = {
    "kick", "snare", "snare_ghost", "snare_rim",
    "hihat_closed", "hihat_open", "hihat_wide_open", "hihat_pedal",
    "ride", "ride_bell", "ride_crash",
    "crash_1", "crash_2", "crash_1_choke", "crash_2_choke",
    "china", "china_2", "splash",
    "fx_cymbal_1", "fx_cymbal_2",
    "tom_high", "tom_mid_high", "tom_mid", "tom_low", "tom_floor",
}

VALID_VELOCITY_LEVELS = {"ghost", "soft", "normal", "accent"}

VALID_DENOMINATORS = {2, 4, 8, 16}

REQUIRED_STYLES = [
    "blast", "dbeat", "fugazi", "faraquet", "raein",
    "posthardcore", "noise_rock", "screamo", "emoviolence", "math",
    "euro_screamo", "daitro", "liturgy", "black_metal", "deafheaven",
    # Phase 3: Style palette expansion
    "sonic_youth", "slint", "post_punk", "wipers", "preoccupations",
    "dry_cleaning", "shame", "drive_like_jehu", "q_and_not_u", "atdi",
    "blood_brothers", "unwound", "city_of_caterpillar", "oxbow",
]


def _generate_and_write(style, tempo, bars, time_sig_str, **kwargs):
    """Generate a pattern and write to a temp MIDI file. Returns (MidiFile, note_on_count, path)."""
    with tempfile.NamedTemporaryFile(suffix=".mid", delete=False) as f:
        tmp_path = f.name
    try:
        result = assemble(
            style=style, tempo=tempo, bars=bars, time_sig=time_sig_str,
            seed=kwargs.get("seed", 42),
            humanize=kwargs.get("humanize", 0.5),
            swing=kwargs.get("swing", 0.0),
            vary=kwargs.get("vary", 0.0),
        )
        write_midi(
            events=result["events"], tempo=result["tempo"],
            time_signatures=result["time_signatures"],
            kit_mapping_path="ugritone", output_path=tmp_path,
        )
        mid = mido.MidiFile(tmp_path)
        note_ons = sum(
            1 for t in mid.tracks for m in t
            if m.type == "note_on" and m.velocity > 0
        )
        return mid, note_ons, tmp_path
    except Exception:
        os.unlink(tmp_path)
        raise


def _generate_arrangement_and_write(style, arrangement_str, tempo, time_sig_str, **kwargs):
    """Generate an arrangement and write to a temp MIDI file."""
    with tempfile.NamedTemporaryFile(suffix=".mid", delete=False) as f:
        tmp_path = f.name
    try:
        result = assemble_arrangement(
            style=style, arrangement_str=arrangement_str,
            tempo=tempo, time_sig=time_sig_str,
            seed=kwargs.get("seed", 42),
            humanize=kwargs.get("humanize", 0.5),
            swing=kwargs.get("swing", 0.0),
            vary=kwargs.get("vary", 0.0),
        )
        write_midi(
            events=result["events"], tempo=result["tempo"],
            time_signatures=result["time_signatures"],
            kit_mapping_path="ugritone", output_path=tmp_path,
        )
        mid = mido.MidiFile(tmp_path)
        note_ons = sum(
            1 for t in mid.tracks for m in t
            if m.type == "note_on" and m.velocity > 0
        )
        return mid, note_ons, tmp_path, result
    except Exception:
        os.unlink(tmp_path)
        raise


# ── TestCellLibrary ───────────────────────────────────────────────────────────

class TestCellLibrary:
    """Cell integrity tests (built-in cells only, skips imported)."""

    def test_all_builtin_cells_registered(self):
        assert len(BUILTIN_CELLS) >= 55  # 44 original + 11 new (phase 3)

    # ── Tag vocabulary validator ─────────────────────────────────────────
    # Tags are written as prose on cells and read as an enum by the scorer and
    # the humanizer, and nothing checked the intersection. That is how `accent`
    # came to sit in the chorus preferences matching zero cells, and how
    # `half_time` sat in the humanizer while every cell was tagged `halftime`
    # — a lookup that silently never fired. These tests close that gap: a tag
    # that reads nothing is a bug, not a harmless leftover.

    def _live_tags(self):
        return {t for c in BUILTIN_CELLS.values() for t in c["tags"]}

    def test_every_section_preference_tag_matches_a_cell(self):
        from cell_library import SECTION_PREFERENCES
        live = self._live_tags()
        dead = sorted(
            {(sec, t) for sec, prefs in SECTION_PREFERENCES.items()
             for t in prefs if t not in live}
        )
        assert not dead, (
            "SECTION_PREFERENCES tags matching no cell (the section silently "
            f"loses that preference): {dead}"
        )

    def test_every_humanizer_tag_matches_a_cell(self):
        from humanizer import _CLUSTER_TAG_AMOUNTS, _SECTION_TYPE_TAGS
        live = self._live_tags()
        dead_cluster = sorted(t for t in _CLUSTER_TAG_AMOUNTS if t not in live)
        assert not dead_cluster, (
            f"_CLUSTER_TAG_AMOUNTS keys matching no cell: {dead_cluster}"
        )
        dead_infer = sorted(
            {t for _, tags in _SECTION_TYPE_TAGS for t in tags if t not in live}
        )
        assert not dead_infer, (
            f"infer_section_type tags matching no cell: {dead_infer}"
        )

    def test_functionally_mute_cells_do_not_multiply(self):
        """A groove carrying no preference tag can never win a section.

        Scoring gives every built-in a +1 bonus, so a cell with no functional
        tag scores 1 against a tagged sibling's 4+ and is unreachable in Song
        Mode — material that never plays. 17 such cells exist today (faraquet
        and math are ALL of their pool, which is why those styles pick at
        random). This is a ratchet, not a pass: drive it down, never up.
        """
        from cell_library import SECTION_PREFERENCES
        functional = {t for prefs in SECTION_PREFERENCES.values() for t in prefs}
        mute = sorted(
            name for name, cell in BUILTIN_CELLS.items()
            if cell["role"] == "groove" and not (set(cell["tags"]) & functional)
        )
        assert len(mute) <= 17, (
            f"{len(mute)} functionally-mute grooves (was 17). New ones are "
            f"unreachable in Song Mode: {mute}"
        )

    def test_no_two_cells_hold_the_same_material(self):
        """Duplicate cells make the plugin's dice press change nothing.

        The plugin rotates through a style's pool by seed, so two cells with
        identical hits are a dead press. motorik_pulse (== postpunk_machine)
        and prob_shellac_4_4 (== shellac_floor_tom_drive with every probability
        pinned at 0.98-1.0) were both deleted for exactly this reason.
        """
        import json
        seen = {}
        dupes = []
        for name, cell in BUILTIN_CELLS.items():
            key = json.dumps(
                [tuple(cell["time_sig"]), cell.get("hits"), cell.get("grid"), cell.get("limbs")],
                sort_keys=True, default=list,
            )
            if key in seen:
                dupes.append(f"{seen[key]} == {name}")
            else:
                seen[key] = name
        assert not dupes, "duplicate cell material:\n" + "\n".join(dupes)

    def test_required_fields(self):
        required_base = {"name", "tags", "time_sig", "num_bars", "humanize"}
        for name, cell in BUILTIN_CELLS.items():
            missing = required_base - set(cell.keys())
            assert not missing, f"Cell '{name}' missing fields: {missing}"
            if cell.get("type") == "probability":
                assert "grid" in cell, f"Probability cell '{name}' missing 'grid'"
            elif cell.get("type") == "euclidean":
                assert "limbs" in cell, f"Euclidean cell '{name}' missing 'limbs'"
            else:
                assert "hits" in cell, f"Cell '{name}' missing 'hits'"

    def test_valid_time_sig(self):
        for name, cell in BUILTIN_CELLS.items():
            ts = cell["time_sig"]
            assert isinstance(ts, tuple) and len(ts) == 2, \
                f"Cell '{name}' time_sig must be (num, den) tuple, got {ts}"
            assert ts[0] > 0, f"Cell '{name}' numerator must be positive"
            assert ts[1] in VALID_DENOMINATORS, \
                f"Cell '{name}' denominator {ts[1]} not in {VALID_DENOMINATORS}"

    def test_valid_tags(self):
        for name, cell in BUILTIN_CELLS.items():
            tags = cell["tags"]
            assert isinstance(tags, list) and len(tags) > 0, \
                f"Cell '{name}' must have non-empty tags list"
            for tag in tags:
                assert isinstance(tag, str), f"Cell '{name}' has non-string tag: {tag}"

    def test_humanize_in_range(self):
        for name, cell in BUILTIN_CELLS.items():
            h = cell["humanize"]
            assert 0.0 <= h <= 1.0, f"Cell '{name}' humanize={h} out of [0,1]"

    def test_no_empty_hits(self):
        for name, cell in BUILTIN_CELLS.items():
            if cell.get("type") == "probability":
                assert len(cell["grid"]) >= 1, f"Cell '{name}' has no grid entries"
            elif cell.get("type") == "euclidean":
                assert len(cell["limbs"]) >= 1, f"Cell '{name}' has no limbs"
            else:
                assert len(cell["hits"]) >= 1, f"Cell '{name}' has no hits"

    def test_hit_tuple_format(self):
        for name, cell in BUILTIN_CELLS.items():
            if cell.get("type") in ("probability", "euclidean"):
                continue  # grid entries tested in TestProbabilityGrids; limbs in TestEuclidean
            for i, hit in enumerate(cell["hits"]):
                assert len(hit) in (4, 5), \
                    f"Cell '{name}' hit[{i}] must be 4- or 5-tuple, got {len(hit)}"
                if len(hit) == 4:
                    beat, sub, inst, vel = hit
                else:
                    bar, beat, sub, inst, vel = hit
                    assert isinstance(bar, int) and bar >= 1, \
                        f"Cell '{name}' hit[{i}] bar must be int >= 1, got {bar}"
                assert isinstance(beat, int) and beat >= 1, \
                    f"Cell '{name}' hit[{i}] beat must be int >= 1, got {beat}"
                assert isinstance(sub, float), \
                    f"Cell '{name}' hit[{i}] sub must be float, got {type(sub)}"
                assert inst in VALID_INSTRUMENTS, \
                    f"Cell '{name}' hit[{i}] unknown instrument '{inst}'"
                assert vel in VALID_VELOCITY_LEVELS, \
                    f"Cell '{name}' hit[{i}] unknown velocity level '{vel}'"

    def test_beat_within_time_sig(self):
        for name, cell in BUILTIN_CELLS.items():
            if cell.get("type") in ("probability", "euclidean"):
                continue
            num = cell["time_sig"][0]
            for i, hit in enumerate(cell["hits"]):
                beat = hit[0] if len(hit) == 4 else hit[1]
                assert 1 <= beat <= num, \
                    f"Cell '{name}' hit[{i}] beat={beat} exceeds time_sig numerator={num}"

    def test_bar_within_num_bars(self):
        for name, cell in BUILTIN_CELLS.items():
            if cell.get("type") in ("probability", "euclidean"):
                continue
            for i, hit in enumerate(cell["hits"]):
                if len(hit) == 5:
                    bar = hit[0]
                    assert 1 <= bar <= cell["num_bars"], \
                        f"Cell '{name}' hit[{i}] bar={bar} outside 1..{cell['num_bars']}"

    def test_shellac_no_ghost_notes(self):
        """Shellac cells should use precise/hard hits, no ghost notes."""
        shellac_cells = [c for c in BUILTIN_CELLS.values()
                         if ("shellac" in c["tags"] or c["name"].startswith("shellac"))
                         and c.get("type") not in ("probability", "euclidean")
                         and c.get("role") == "groove"]
        assert len(shellac_cells) > 0, "No shellac cells found"
        for cell in shellac_cells:
            for i, hit in enumerate(cell["hits"]):
                vel = hit[-1]
                assert vel != "ghost", \
                    f"Shellac cell '{cell['name']}' hit[{i}] has ghost velocity"

    def test_blast_density(self):
        """Blast cells should have kick+snare on every sixteenth subdivision."""
        blast_cells = [c for c in BUILTIN_CELLS.values()
                       if c["name"].startswith("blast_")]
        assert len(blast_cells) > 0, "No blast cells found"
        for cell in blast_cells:
            num = cell["time_sig"][0]
            subdivisions = set()
            for hit in cell["hits"]:
                if len(hit) == 4:
                    beat, sub, inst, vel = hit
                else:
                    bar, beat, sub, inst, vel = hit
                if inst in ("kick", "snare"):
                    subdivisions.add((beat, sub))
            # Every beat should have at least 2 kick/snare subdivisions
            for beat in range(1, num + 1):
                beat_subs = [(b, s) for b, s in subdivisions if b == beat]
                assert len(beat_subs) >= 2, \
                    f"Blast cell '{cell['name']}' beat {beat} has only {len(beat_subs)} K/S hits"


# ── TestTimeSignatures ────────────────────────────────────────────────────────

class TestTimeSignatures:
    """position_to_ticks math for various time signatures."""

    def _ts_list(self, num, den):
        return [{"bar_start": 1, "bar_end": 100, "numerator": num, "denominator": den}]

    def test_4_4_bar_length(self):
        ts = self._ts_list(4, 4)
        bar1_start = position_to_ticks(1, 1, 0.0, ts)
        bar2_start = position_to_ticks(2, 1, 0.0, ts)
        assert bar2_start - bar1_start == 1920

    def test_7_8_bar_length(self):
        ts = self._ts_list(7, 8)
        bar1_start = position_to_ticks(1, 1, 0.0, ts)
        bar2_start = position_to_ticks(2, 1, 0.0, ts)
        assert bar2_start - bar1_start == 1680

    def test_5_4_bar_length(self):
        ts = self._ts_list(5, 4)
        bar1_start = position_to_ticks(1, 1, 0.0, ts)
        bar2_start = position_to_ticks(2, 1, 0.0, ts)
        assert bar2_start - bar1_start == 2400

    def test_3_4_bar_length(self):
        ts = self._ts_list(3, 4)
        bar1_start = position_to_ticks(1, 1, 0.0, ts)
        bar2_start = position_to_ticks(2, 1, 0.0, ts)
        assert bar2_start - bar1_start == 1440

    def test_6_8_bar_length(self):
        ts = self._ts_list(6, 8)
        bar1_start = position_to_ticks(1, 1, 0.0, ts)
        bar2_start = position_to_ticks(2, 1, 0.0, ts)
        assert bar2_start - bar1_start == 1440

    def test_beat_position_within_bar(self):
        ts = self._ts_list(4, 4)
        ppq = DEFAULT_PPQ
        beat_ticks = ppq  # 4/4 → beat_ticks = 480
        for beat in range(1, 5):
            tick = position_to_ticks(1, beat, 0.0, ts)
            assert tick == (beat - 1) * beat_ticks

    def test_bar_2_starts_after_bar_1(self):
        ts = self._ts_list(4, 4)
        bar1 = position_to_ticks(1, 1, 0.0, ts)
        bar2 = position_to_ticks(2, 1, 0.0, ts)
        assert bar2 > bar1

    def test_sub_position_offset(self):
        """Sub=0.5 (eighth note) should offset by half a beat."""
        ts = self._ts_list(4, 4)
        on_beat = position_to_ticks(1, 1, 0.0, ts)
        eighth = position_to_ticks(1, 1, 0.5, ts)
        assert eighth - on_beat == DEFAULT_PPQ // 2

    def test_sub_sixteenth(self):
        """Sub=0.25 (sixteenth) should offset by quarter of a beat."""
        ts = self._ts_list(4, 4)
        on_beat = position_to_ticks(1, 1, 0.0, ts)
        sixteenth = position_to_ticks(1, 1, 0.25, ts)
        assert sixteenth - on_beat == DEFAULT_PPQ // 4


# ── TestStylePools ────────────────────────────────────────────────────────────

class TestStylePools:
    """Style pool integrity and selection logic."""

    def test_all_required_styles_have_pools(self):
        for style in REQUIRED_STYLES:
            assert style in STYLE_POOLS, f"Missing style pool: '{style}'"

    def test_all_pool_cells_exist(self):
        for style, cell_names in STYLE_POOLS.items():
            for name in cell_names:
                assert name in CELLS, \
                    f"Style pool '{style}' references non-existent cell '{name}'"

    def test_time_sig_aware_selection(self):
        """When a style has a matching time sig cell, it should be selected."""
        pool = get_pool("fugazi")
        cell = get_cell_for_section(pool, "verse", requested_time_sig=(7, 8))
        assert tuple(cell["time_sig"]) == (7, 8)

    def test_shellac_5_4_selection(self):
        pool = get_pool("fugazi")
        cell = get_cell_for_section(pool, "verse", requested_time_sig=(5, 4))
        assert tuple(cell["time_sig"]) == (5, 4)

    def test_fallback_when_no_match(self):
        """Raein has no 7/8 cell — should fall back to a 4/4 cell."""
        pool = get_pool("raein")
        cell = get_cell_for_section(pool, "verse", requested_time_sig=(7, 8))
        assert cell is not None  # falls back to 4/4

    def test_posthardcore_6_8_selects_driving_6_8(self):
        """The bug fix: posthardcore pool should select driving_6_8 for 6/8."""
        pool = get_pool("posthardcore")
        ts_match = [c for c in pool if tuple(c["time_sig"]) == (6, 8)]
        assert len(ts_match) >= 1, "No 6/8 cell in posthardcore pool"
        assert any(c["name"] == "driving_6_8" for c in ts_match)

    def test_fugazi_6_8_available(self):
        """Fugazi pool should also have driving_6_8."""
        pool = get_pool("fugazi")
        ts_match = [c for c in pool if tuple(c["time_sig"]) == (6, 8)]
        assert len(ts_match) >= 1, "No 6/8 cell in fugazi pool"

    def test_silence_section_returns_none(self):
        pool = get_pool("fugazi")
        cell = get_cell_for_section(pool, "silence")
        assert cell is None

    def test_no_empty_pools(self):
        for style, cell_names in STYLE_POOLS.items():
            assert len(cell_names) > 0, f"Style pool '{style}' is empty"


# ── TestAssembler ─────────────────────────────────────────────────────────────

class TestAssembler:
    """Assembly and arrangement mode tests."""

    def test_assemble_returns_required_keys(self):
        result = assemble(style="fugazi", tempo=120, bars=4, time_sig="4/4", seed=42)
        assert "events" in result
        assert "tempo" in result
        assert "time_signatures" in result
        assert "seed" in result

    def test_assemble_arrangement_returns_extra_keys(self):
        result = assemble_arrangement(
            style="fugazi", arrangement_str="4:verse 4:chorus",
            tempo=120, time_sig="4/4", seed=42,
        )
        assert "total_bars" in result
        assert "section_summary" in result
        assert result["total_bars"] == 8

    def test_silence_section_no_events(self):
        """A pure silence arrangement should produce no note events."""
        result = assemble_arrangement(
            style="fugazi", arrangement_str="4:silence",
            tempo=120, time_sig="4/4", seed=42,
        )
        assert len(result["events"]) == 0

    def test_seed_reproducibility(self):
        r1 = assemble(style="blast", tempo=180, bars=4, time_sig="4/4", seed=123)
        r2 = assemble(style="blast", tempo=180, bars=4, time_sig="4/4", seed=123)
        assert r1["events"] == r2["events"]

    def test_different_seeds_differ(self):
        r1 = assemble(style="blast", tempo=180, bars=4, time_sig="4/4", seed=100)
        r2 = assemble(style="blast", tempo=180, bars=4, time_sig="4/4", seed=200)
        # Events differ because humanizer is seeded differently
        assert r1["events"] != r2["events"]

    def test_vary_changes_output(self):
        """With vary > 0, repeated bars should differ from non-varied."""
        r_no_vary = assemble(style="fugazi", tempo=120, bars=8, time_sig="4/4",
                             seed=42, vary=0.0)
        r_vary = assemble(style="fugazi", tempo=120, bars=8, time_sig="4/4",
                          seed=42, vary=0.8)
        # vary introduces mutations on repeated bars, so event count or content should differ
        assert r_no_vary["events"] != r_vary["events"]

    def test_assemble_with_cell_name(self):
        result = assemble(cell_name="blast_traditional", tempo=200, bars=2,
                          time_sig="4/4", seed=42)
        assert len(result["events"]) > 0

    def test_unknown_style_raises(self):
        with pytest.raises(ValueError, match="Unknown style"):
            assemble(style="nonexistent_style", tempo=120, bars=4, time_sig="4/4")

    def test_6_8_assemble(self):
        """The fixed bug: posthardcore 6/8 should work without warnings."""
        result = assemble(style="posthardcore", tempo=130, bars=4,
                          time_sig="6/8", seed=42)
        assert len(result["events"]) > 0
        # Verify time sig is 6/8
        ts = result["time_signatures"][0]
        assert ts["numerator"] == 6 and ts["denominator"] == 8


# ── TestHumanizer ─────────────────────────────────────────────────────────────

class TestHumanizer:
    """Humanizer velocity and timing tests."""

    def test_velocity_in_midi_range(self):
        h = Humanizer(1.0, seed=42)
        for _ in range(500):
            for level in ("ghost", "soft", "normal", "accent"):
                vel = h.humanize_velocity(level, "snare")
                assert 1 <= vel <= 127

    def test_ghost_is_quiet(self):
        h = Humanizer(0.5, seed=42)
        vels = [h.humanize_velocity("ghost", "snare") for _ in range(200)]
        avg = sum(vels) / len(vels)
        assert avg < 60, f"Ghost average velocity {avg} too high"

    def test_accent_is_loud(self):
        h = Humanizer(0.5, seed=42)
        vels = [h.humanize_velocity("accent", "snare") for _ in range(200)]
        avg = sum(vels) / len(vels)
        assert avg > 95, f"Accent average velocity {avg} too low"

    def test_seed_reproducibility(self):
        h1 = Humanizer(0.5, seed=99)
        h2 = Humanizer(0.5, seed=99)
        v1 = [h1.humanize_velocity("normal", "kick") for _ in range(50)]
        v2 = [h2.humanize_velocity("normal", "kick") for _ in range(50)]
        assert v1 == v2

    def test_different_seeds_differ(self):
        h1 = Humanizer(0.5, seed=1)
        h2 = Humanizer(0.5, seed=2)
        v1 = [h1.humanize_velocity("normal", "kick") for _ in range(50)]
        v2 = [h2.humanize_velocity("normal", "kick") for _ in range(50)]
        assert v1 != v2

    def test_timing_non_negative(self):
        h = Humanizer(0.5, seed=42)
        for _ in range(200):
            tick = h.humanize_timing(1000, "snare", 120)
            assert tick >= 0

    def test_zero_humanize_minimal_variance(self):
        """With humanize_amount=0, velocity should be very close to center."""
        h = Humanizer(0.0, seed=42)
        vels = [h.humanize_velocity("normal", "kick") for _ in range(100)]
        # With 0 humanize, variance is scaled to max(3, 0) = 3
        center = (75 + 105) // 2  # 90
        for v in vels:
            assert abs(v - center) <= 5, f"Zero-humanize velocity {v} too far from center {center}"


# ── TestMidiEngine ────────────────────────────────────────────────────────────

class TestMidiEngine:
    """MIDI file output integrity tests."""

    def _make_midi(self, style="fugazi", time_sig="4/4", bars=4, tempo=120):
        mid, note_ons, path = _generate_and_write(
            style, tempo, bars, time_sig, seed=42,
        )
        return mid, note_ons, path

    def test_valid_midi_file(self):
        mid, _, path = self._make_midi()
        try:
            assert len(mid.tracks) > 0
        finally:
            os.unlink(path)

    def test_all_notes_channel_9(self):
        mid, _, path = self._make_midi()
        try:
            for track in mid.tracks:
                for msg in track:
                    if msg.type in ("note_on", "note_off"):
                        assert msg.channel == 9, \
                            f"Expected channel 9, got {msg.channel}"
        finally:
            os.unlink(path)

    def test_no_negative_delta_times(self):
        mid, _, path = self._make_midi()
        try:
            for track in mid.tracks:
                for msg in track:
                    assert msg.time >= 0, f"Negative delta time: {msg.time}"
        finally:
            os.unlink(path)

    def test_velocity_range_in_midi(self):
        mid, _, path = self._make_midi()
        try:
            for track in mid.tracks:
                for msg in track:
                    if msg.type == "note_on":
                        assert 0 <= msg.velocity <= 127
        finally:
            os.unlink(path)

    def test_time_sig_metadata_4_4(self):
        mid, _, path = self._make_midi()
        try:
            ts_msgs = [m for t in mid.tracks for m in t
                       if m.type == "time_signature"]
            assert len(ts_msgs) >= 1
            assert ts_msgs[0].numerator == 4
            assert ts_msgs[0].denominator == 4
        finally:
            os.unlink(path)

    def test_time_sig_metadata_7_8(self):
        mid, _, path = self._make_midi(style="fugazi", time_sig="7/8")
        try:
            ts_msgs = [m for t in mid.tracks for m in t
                       if m.type == "time_signature"]
            assert len(ts_msgs) >= 1
            assert ts_msgs[0].numerator == 7
            assert ts_msgs[0].denominator == 8
        finally:
            os.unlink(path)

    def test_time_sig_metadata_6_8(self):
        mid, _, path = self._make_midi(style="posthardcore", time_sig="6/8")
        try:
            ts_msgs = [m for t in mid.tracks for m in t
                       if m.type == "time_signature"]
            assert len(ts_msgs) >= 1
            assert ts_msgs[0].numerator == 6
            assert ts_msgs[0].denominator == 8
        finally:
            os.unlink(path)

    def test_has_note_events(self):
        _, note_ons, path = self._make_midi()
        try:
            assert note_ons > 0, "MIDI file has no note_on events"
        finally:
            os.unlink(path)


# ── TestEndToEnd ──────────────────────────────────────────────────────────────

class TestEndToEnd:
    """Full pipeline tests: style × time sig → valid MIDI."""

    # ── All 16 styles in 4/4 ──

    @pytest.mark.parametrize("style", REQUIRED_STYLES)
    def test_all_styles_4_4(self, style):
        mid, note_ons, path = _generate_and_write(style, 120, 4, "4/4")
        try:
            assert note_ons > 0, f"{style} 4/4 produced no notes"
        finally:
            os.unlink(path)

    # ── Odd meter combos ──

    @pytest.mark.parametrize("style", [
        "fugazi", "faraquet", "blast", "dbeat", "posthardcore", "black_metal",
    ])
    def test_styles_7_8(self, style):
        mid, note_ons, path = _generate_and_write(style, 140, 4, "7/8")
        try:
            assert note_ons > 0, f"{style} 7/8 produced no notes"
        finally:
            os.unlink(path)

    @pytest.mark.parametrize("style", ["fugazi", "faraquet", "blast", "posthardcore"])
    def test_styles_5_4(self, style):
        mid, note_ons, path = _generate_and_write(style, 130, 4, "5/4")
        try:
            assert note_ons > 0, f"{style} 5/4 produced no notes"
        finally:
            os.unlink(path)

    @pytest.mark.parametrize("style", ["fugazi", "blast", "posthardcore"])
    def test_styles_3_4(self, style):
        mid, note_ons, path = _generate_and_write(style, 150, 4, "3/4")
        try:
            assert note_ons > 0, f"{style} 3/4 produced no notes"
        finally:
            os.unlink(path)

    @pytest.mark.parametrize("style", ["fugazi", "posthardcore"])
    def test_styles_6_8(self, style):
        mid, note_ons, path = _generate_and_write(style, 130, 4, "6/8")
        try:
            assert note_ons > 0, f"{style} 6/8 produced no notes"
        finally:
            os.unlink(path)

    # ── Arrangement mode ──

    def test_arrangement_4_4(self):
        mid, note_ons, path, result = _generate_arrangement_and_write(
            "posthardcore", "4:verse 4:chorus 2:blast", 130, "4/4",
        )
        try:
            assert note_ons > 0
            assert result["total_bars"] == 10
        finally:
            os.unlink(path)

    def test_arrangement_7_8(self):
        mid, note_ons, path, result = _generate_arrangement_and_write(
            "fugazi", "4:verse 4:drive", 140, "7/8",
        )
        try:
            assert note_ons > 0
            assert result["total_bars"] == 8
        finally:
            os.unlink(path)

    def test_arrangement_with_silence(self):
        mid, note_ons, path, result = _generate_arrangement_and_write(
            "fugazi", "2:verse 2:silence 2:drive", 120, "4/4",
        )
        try:
            # Should have notes from verse and drive, but not silence
            assert note_ons > 0
            assert result["total_bars"] == 6
        finally:
            os.unlink(path)

    # ── Vary flag ──

    def test_vary_produces_different_output(self):
        _, n1, p1 = _generate_and_write("fugazi", 120, 8, "4/4", vary=0.0, seed=42)
        _, n2, p2 = _generate_and_write("fugazi", 120, 8, "4/4", vary=0.8, seed=42)
        try:
            mid1 = open(p1, "rb").read()
            mid2 = open(p2, "rb").read()
            assert mid1 != mid2, "Vary should produce different MIDI output"
        finally:
            os.unlink(p1)
            os.unlink(p2)

    # ── Seed reproducibility ──

    def test_same_seed_byte_identical(self):
        _, _, p1 = _generate_and_write("blast", 180, 4, "4/4", seed=777)
        _, _, p2 = _generate_and_write("blast", 180, 4, "4/4", seed=777)
        try:
            b1 = open(p1, "rb").read()
            b2 = open(p2, "rb").read()
            assert b1 == b2, "Same seed should produce byte-identical MIDI"
        finally:
            os.unlink(p1)
            os.unlink(p2)

    # ── 6/8 bug fix verification ──

    def test_posthardcore_6_8_uses_correct_cell(self):
        """Verify the 6/8 fix: should use driving_6_8 with only kick/snare/hihat."""
        mid, note_ons, path = _generate_and_write(
            "posthardcore", 130, 4, "6/8", seed=42,
        )
        try:
            assert note_ons > 0
            # Check that MIDI notes correspond to kick/snare/hihat, not exotic instruments
            from midi_engine import load_kit_mapping
            kit = load_kit_mapping("ugritone")
            mapping = kit["mapping"]
            expected_instruments = {"kick", "snare", "snare_ghost",
                                    "hihat_closed", "crash_1"}
            expected_notes = {mapping[inst] for inst in expected_instruments
                              if inst in mapping}
            for track in mid.tracks:
                for msg in track:
                    if msg.type == "note_on" and msg.velocity > 0:
                        assert msg.note in expected_notes, \
                            f"Unexpected MIDI note {msg.note} in posthardcore 6/8 output"
        finally:
            os.unlink(path)


# ── TestProbabilityGrids ─────────────────────────────────────────────────────

class TestProbabilityGrids:
    """Test probability grid cell definitions and realization."""

    def test_prob_cells_registered(self):
        prob_names = [
            "prob_faraquet_4_4", "prob_posthardcore_4_4",
            "prob_dbeat_4_4", "prob_blast_4_4", "prob_euro_screamo_4_4",
            "prob_faraquet_7_8",
        ]
        for name in prob_names:
            assert name in CELLS, f"{name} not in CELLS registry"
            cell = CELLS[name]
            assert cell["type"] == "probability"
            assert "grid" in cell

    def test_prob_cells_in_style_pools(self):
        assert "prob_faraquet_4_4" in STYLE_POOLS["faraquet"]
        assert "prob_faraquet_7_8" in STYLE_POOLS["faraquet"]
        assert "prob_posthardcore_4_4" in STYLE_POOLS["posthardcore"]
        assert "prob_dbeat_4_4" in STYLE_POOLS["dbeat"]
        assert "prob_blast_4_4" in STYLE_POOLS["blast"]
        assert "prob_euro_screamo_4_4" in STYLE_POOLS["euro_screamo"]
        assert "prob_faraquet_4_4" in STYLE_POOLS["math"]

    def test_normalize_grid_5tuple(self):
        cell = CELLS["prob_dbeat_4_4"]
        normalized = _normalize_grid(cell)
        for entry in normalized:
            assert len(entry) == 7, f"Expected 7-tuple (bar,...,cond), got {entry}"
            assert entry[0] == 1  # single-bar cell
            assert isinstance(entry[6], str)  # condition (empty = always)

    def test_realize_produces_hits(self):
        import random
        cell = CELLS["prob_dbeat_4_4"]
        rng = random.Random(42)
        hits = realize_probability_grid(cell, 4, rng)
        assert len(hits) > 0
        for h in hits:
            assert len(h) == 5

    def test_realize_different_seeds_different_output(self):
        import random
        cell = CELLS["prob_faraquet_4_4"]
        hits1 = realize_probability_grid(cell, 8, random.Random(1))
        hits2 = realize_probability_grid(cell, 8, random.Random(2))
        assert hits1 != hits2

    def test_realize_same_seed_same_output(self):
        import random
        cell = CELLS["prob_faraquet_4_4"]
        hits1 = realize_probability_grid(cell, 8, random.Random(42))
        hits2 = realize_probability_grid(cell, 8, random.Random(42))
        assert hits1 == hits2

    def test_realize_respects_bar_range(self):
        import random
        cell = CELLS["prob_blast_4_4"]
        hits = realize_probability_grid(cell, 4, random.Random(42))
        bars_present = {h[0] for h in hits}
        for bar in bars_present:
            assert 1 <= bar <= 4

    def test_validate_physical_constraints(self):
        bar_hits = [
            (1, 1, 0.0, "ride", "normal"),
            (1, 1, 0.0, "hihat_closed", "normal"),
            (1, 1, 0.0, "snare", "accent"),
            (1, 1, 0.0, "tom_high", "normal"),
            (1, 1, 0.0, "kick", "accent"),
        ]
        filtered = _validate_physical_constraints(bar_hits)
        instruments = {h[3] for h in filtered}
        assert "ride" in instruments
        assert "hihat_closed" not in instruments
        assert "snare" in instruments
        assert "tom_high" not in instruments
        assert "kick" in instruments

    def test_assemble_generative(self):
        result = assemble(style="faraquet", bars=4, tempo=140, generative=True, seed=42)
        assert len(result["events"]) > 0
        assert result["tempo"] == 140

    def test_assemble_arrangement_generative(self):
        result = assemble_arrangement(
            style="fugazi", arrangement_str="4:verse 2:blast",
            tempo=130, generative=True, seed=42,
        )
        assert len(result["events"]) > 0
        assert result["total_bars"] == 6

    def test_prob_grid_valid_entries(self):
        """All probability grid entries should have valid instruments and probabilities."""
        for name, cell in CELLS.items():
            if cell.get("type") != "probability":
                continue
            for entry in cell["grid"]:
                if len(entry) == 5:
                    beat, sub, inst, prob, vel = entry
                elif len(entry) == 6 and isinstance(entry[2], str):
                    beat, sub, inst, prob, vel, _cond = entry
                elif len(entry) == 6:
                    bar, beat, sub, inst, prob, vel = entry
                else:
                    bar, beat, sub, inst, prob, vel, _cond = entry
                assert 0.0 <= prob <= 1.0, \
                    f"Cell '{name}' has probability {prob} outside [0,1]"
                assert inst in VALID_INSTRUMENTS, \
                    f"Cell '{name}' has unknown instrument '{inst}'"
                assert vel in VALID_VELOCITY_LEVELS, \
                    f"Cell '{name}' has unknown velocity '{vel}'"


# ── TestLayerMode ────────────────────────────────────────────────────────────

class TestLayerMode:
    """Test layer extraction, conflict resolution, and layered assembly."""

    def test_layer_groups_complete(self):
        assert "kick" in LAYER_GROUPS
        assert "snare" in LAYER_GROUPS
        assert "cymbal" in LAYER_GROUPS
        assert "toms" in LAYER_GROUPS

    def test_extract_layer_kick(self):
        from assembler import _normalize_hits
        cell = get_cell("blast_traditional")
        hits = _normalize_hits(cell)
        kick_hits = extract_layer(hits, "kick")
        for h in kick_hits:
            assert h[3] == "kick"
        assert len(kick_hits) > 0

    def test_extract_layer_cymbal(self):
        from assembler import _normalize_hits
        cell = get_cell("shellac_floor_tom_drive")
        hits = _normalize_hits(cell)
        cymbal_hits = extract_layer(hits, "cymbal")
        for h in cymbal_hits:
            assert h[3] in LAYER_GROUPS["cymbal"]

    def test_resolve_layer_conflicts_cymbal_priority(self):
        hits = [
            (1, 1, 0.0, "ride", "normal"),
            (1, 1, 0.0, "crash_1", "accent"),
        ]
        resolved = _resolve_layer_conflicts(hits)
        instruments = {h[3] for h in resolved}
        assert "crash_1" in instruments
        assert "ride" not in instruments

    def test_resolve_layer_conflicts_same_instrument(self):
        hits = [
            (1, 1, 0.0, "kick", "normal"),
            (1, 1, 0.0, "kick", "accent"),
        ]
        resolved = _resolve_layer_conflicts(hits)
        kick_hits = [h for h in resolved if h[3] == "kick"]
        assert len(kick_hits) == 1
        assert kick_hits[0][4] == "accent"

    def test_assemble_layered_basic(self):
        result = assemble_layered(
            layers={"kick": "blast_traditional", "cymbal": "shellac_floor_tom_drive"},
            bars=2, tempo=160, seed=42,
        )
        assert len(result["events"]) > 0
        instruments = {inst for _, inst, _ in result["events"]}
        assert "kick" in instruments

    def test_assemble_layered_single_layer(self):
        result = assemble_layered(
            layers={"snare": "blast_traditional"},
            bars=2, tempo=160, seed=42,
        )
        instruments = {inst for _, inst, _ in result["events"]}
        for inst in instruments:
            assert inst in LAYER_GROUPS["snare"]

    def test_assemble_layered_all_layers(self):
        result = assemble_layered(
            layers={
                "kick": "blast_traditional",
                "snare": "dbeat_standard",
                "cymbal": "shellac_floor_tom_drive",
                "toms": "emoviolence_angular_breakdown",
            },
            bars=2, tempo=140, seed=42,
        )
        assert len(result["events"]) > 0


# ── TestMixedMeters ──────────────────────────────────────────────────────────

class TestMixedMeters:
    """Test mixed meters in arrangement mode."""

    def test_forced_wide_meter_fills_the_whole_bar(self):
        """A forced home meter wider than any cell the style owns must not
        leave the tail of every bar silent.

        unwound has no 6/4 cell, so before the meter adapter every 6/4 bar
        died after beat 4 — the fallback 4/4 cell simply had no beats 5-6,
        heard as the arc "entering silence" for the extra beats. The adapter
        vamps the figure's head to fill the bar.
        """
        from midi_engine import DEFAULT_PPQ
        r = assemble_arrangement("unwound", "2:intro 4:verse 3:chorus 2:outro",
                                 tempo=140, time_sig="6/4", seed=5,
                                 humanize=0.0, generative=True)
        bar_ticks = 6 * DEFAULT_PPQ
        starved = []
        for bar in range(11):
            lo, hi = bar * bar_ticks, (bar + 1) * bar_ticks
            beats = [(t - lo) // DEFAULT_PPQ for t, _, _ in r["events"] if lo <= t < hi]
            if not beats or max(beats) <= 3:
                starved.append(bar + 1)
        assert not starved, f"6/4 bars with nothing past beat 4: {starved}"

    def test_meter_promise_every_style_every_meter(self):
        """A requested meter is a promise, not a filter (loop mode).

        The plugin's Auto meter resolves to the host's time signature and
        calls assemble with it — a style with no cell in that meter must be
        ADAPTED to it, never fall back to the cell's native meter. Pre-fix
        the plugin played honest 4/4 against a 3/4 host grid (kidcrash was
        the screenshot). Every style × every shipped meter: the stamped
        meter equals the request, the pattern is non-empty, and no event
        escapes the bar grid. Mirrors meter_promise_across_styles_and_meters
        in plugin/src/generation.rs.
        """
        from midi_engine import DEFAULT_PPQ
        from cell_library import STYLE_POOLS
        meters = ["3/4", "4/4", "5/4", "6/4", "6/8", "7/8"]
        for style in sorted(STYLE_POOLS):
            for meter in meters:
                r = assemble(style=style, bars=4, tempo=120, time_sig=meter,
                             humanize=0.0, seed=1, generative=True)
                num, den = (int(x) for x in meter.split("/"))
                ts = r["time_signatures"]
                assert len(ts) == 1, f"{style} {meter}: loop mode is one meter"
                assert (ts[0]["numerator"], ts[0]["denominator"]) == (num, den), \
                    f"{style} {meter}: requested meter must be stamped"
                total = 4 * num * (DEFAULT_PPQ * 4 // den)
                assert r["events"], f"{style} {meter}: adapted pattern went silent"
                bad = [t for t, _, _ in r["events"] if t >= total]
                assert not bad, f"{style} {meter}: events past the grid: {bad[:4]}"

    def test_parse_arrangement_default_time_sig(self):
        sections = parse_arrangement("4:verse 2:blast")
        assert len(sections) == 2
        assert sections[0] == (4, "verse", (4, 4))
        assert sections[1] == (2, "blast", (4, 4))

    def test_parse_arrangement_with_time_sig(self):
        sections = parse_arrangement("4:verse@7/8 2:blast@4/4")
        assert sections[0] == (4, "verse", (7, 8))
        assert sections[1] == (2, "blast", (4, 4))

    def test_parse_arrangement_mixed(self):
        sections = parse_arrangement("4:build 8:drive@7/8 2:blast", default_time_sig="4/4")
        assert sections[0] == (4, "build", (4, 4))
        assert sections[1] == (8, "drive", (7, 8))
        assert sections[2] == (2, "blast", (4, 4))

    def test_parse_arrangement_custom_default(self):
        sections = parse_arrangement("4:verse 2:blast", default_time_sig="7/8")
        assert sections[0] == (4, "verse", (7, 8))
        assert sections[1] == (2, "blast", (7, 8))

    def test_parse_arrangement_invalid_time_sig(self):
        with pytest.raises(ValueError):
            parse_arrangement("4:verse@invalid")

    def test_consolidate_time_signatures(self):
        ts = [
            {"bar_start": 1, "bar_end": 4, "numerator": 4, "denominator": 4},
            {"bar_start": 5, "bar_end": 8, "numerator": 4, "denominator": 4},
            {"bar_start": 9, "bar_end": 12, "numerator": 7, "denominator": 8},
        ]
        consolidated = _consolidate_time_signatures(ts)
        assert len(consolidated) == 2
        assert consolidated[0]["bar_end"] == 8
        assert consolidated[1]["numerator"] == 7

    def test_consolidate_all_same(self):
        ts = [
            {"bar_start": 1, "bar_end": 4, "numerator": 4, "denominator": 4},
            {"bar_start": 5, "bar_end": 8, "numerator": 4, "denominator": 4},
        ]
        consolidated = _consolidate_time_signatures(ts)
        assert len(consolidated) == 1
        assert consolidated[0]["bar_end"] == 8

    def test_assemble_arrangement_mixed_meters(self):
        result = assemble_arrangement(
            style="fugazi", arrangement_str="4:verse@7/8 2:verse@4/4 4:verse@7/8",
            tempo=130, seed=42,
        )
        assert result["total_bars"] == 10
        ts = result["time_signatures"]
        assert len(ts) > 1
        assert len(result["events"]) > 0

    def test_assemble_arrangement_single_meter(self):
        result = assemble_arrangement(
            style="fugazi", arrangement_str="4:verse@4/4 4:drive@4/4",
            tempo=120, seed=42,
        )
        assert len(result["time_signatures"]) == 1

    def test_mixed_meter_midi_output(self):
        """Write mixed meter arrangement to MIDI and verify time sig meta messages and note spread."""
        result = assemble_arrangement(
            style="fugazi", arrangement_str="2:verse@7/8 2:drive@4/4",
            tempo=130, seed=42,
        )
        with tempfile.NamedTemporaryFile(suffix=".mid", delete=False) as f:
            tmp_path = f.name
        try:
            write_midi(
                events=result["events"], tempo=result["tempo"],
                time_signatures=result["time_signatures"],
                kit_mapping_path="ugritone", output_path=tmp_path,
            )
            mid = mido.MidiFile(tmp_path)
            ts_msgs = [m for t in mid.tracks for m in t if m.type == "time_signature"]
            assert len(ts_msgs) >= 2, f"Expected 2+ time sig messages, got {len(ts_msgs)}"
            assert ts_msgs[0].numerator == 7
            assert ts_msgs[0].denominator == 8
            assert ts_msgs[1].numerator == 4
            assert ts_msgs[1].denominator == 4

            # Verify notes are NOT all clustered in second half (the bug)
            running_tick = 0
            note_on_ticks = []
            for track in mid.tracks:
                running_tick = 0
                for msg in track:
                    running_tick += msg.time
                    if msg.type == "note_on" and msg.velocity > 0:
                        note_on_ticks.append(running_tick)
            assert len(note_on_ticks) > 0, "No note_on events in MIDI"
            mid_point = max(note_on_ticks) // 2
            first_half = [t for t in note_on_ticks if t < mid_point]
            assert len(first_half) > 0, "All notes clustered in second half — time sig interleaving bug"
        finally:
            os.unlink(tmp_path)

    def test_mixed_meter_note_positions(self):
        """Regression: notes in each section land within that section's tick range."""
        result = assemble_arrangement(
            style="fugazi", arrangement_str="2:verse@7/8 2:drive@4/4",
            tempo=130, seed=42,
        )
        ts = result["time_signatures"]
        ppq = DEFAULT_PPQ

        # Calculate expected tick boundaries for each section
        # Section 1: bars 1-2 in 7/8, Section 2: bars 3-4 in 4/4
        section1_start = calculate_bar_start_ticks(1, ts, ppq)
        section2_start = calculate_bar_start_ticks(3, ts, ppq)
        section2_end = calculate_bar_start_ticks(5, ts, ppq)

        with tempfile.NamedTemporaryFile(suffix=".mid", delete=False) as f:
            tmp_path = f.name
        try:
            write_midi(
                events=result["events"], tempo=result["tempo"],
                time_signatures=ts,
                kit_mapping_path="ugritone", output_path=tmp_path,
            )
            mid = mido.MidiFile(tmp_path)

            # Collect absolute ticks for all note_on events
            note_on_ticks = []
            for track in mid.tracks:
                running_tick = 0
                for msg in track:
                    running_tick += msg.time
                    if msg.type == "note_on" and msg.velocity > 0:
                        note_on_ticks.append(running_tick)

            assert len(note_on_ticks) > 0

            # Notes should span from section 1 start through section 2
            first_note = min(note_on_ticks)
            last_note = max(note_on_ticks)

            # First note should be near the beginning (within section 1)
            assert first_note < section2_start, \
                f"First note at tick {first_note} >= section 2 start {section2_start}"

            # There should be notes in section 1 range
            section1_notes = [t for t in note_on_ticks if section1_start <= t < section2_start]
            assert len(section1_notes) > 0, \
                f"No notes in section 1 (ticks {section1_start}-{section2_start})"

            # There should be notes in section 2 range
            section2_notes = [t for t in note_on_ticks if section2_start <= t < section2_end]
            assert len(section2_notes) > 0, \
                f"No notes in section 2 (ticks {section2_start}-{section2_end})"

            # No notes should exceed the total arrangement length (with small tolerance for humanizer)
            humanizer_tolerance = ppq  # one beat of tolerance for timing humanization
            assert last_note < section2_end + humanizer_tolerance, \
                f"Note at tick {last_note} exceeds arrangement end {section2_end}"
        finally:
            os.unlink(tmp_path)


# ── TestVariations ───────────────────────────────────────────────────────────

class TestVariations:
    """Test that different seeds produce different outputs in generative mode."""

    def test_different_seeds_different_events(self):
        r1 = assemble(style="faraquet", bars=4, tempo=140, generative=True, seed=1)
        r2 = assemble(style="faraquet", bars=4, tempo=140, generative=True, seed=2)
        assert r1["events"] != r2["events"]

    def test_same_seed_reproducible(self):
        r1 = assemble(style="faraquet", bars=4, tempo=140, generative=True, seed=42)
        r2 = assemble(style="faraquet", bars=4, tempo=140, generative=True, seed=42)
        assert r1["events"] == r2["events"]

    def test_generative_7_8(self):
        result = assemble(style="faraquet", bars=4, tempo=140,
                          time_sig="7/8", generative=True, seed=42)
        assert len(result["events"]) > 0

    def test_generative_midi_output(self):
        """Full pipeline: generative -> MIDI file."""
        result = assemble(style="fugazi", bars=4, tempo=120, generative=True, seed=42)
        with tempfile.NamedTemporaryFile(suffix=".mid", delete=False) as f:
            tmp_path = f.name
        try:
            write_midi(
                events=result["events"], tempo=result["tempo"],
                time_signatures=result["time_signatures"],
                kit_mapping_path="ugritone", output_path=tmp_path,
            )
            mid = mido.MidiFile(tmp_path)
            note_ons = sum(
                1 for t in mid.tracks for m in t
                if m.type == "note_on" and m.velocity > 0
            )
            assert note_ons > 0
        finally:
            os.unlink(tmp_path)


# ── TestNewStyleCells ────────────────────────────────────────────────────────

class TestNewStyleCells:
    """Cell-specific assertions for Phase 3 style palette expansion."""

    def test_motorik_build_structure(self):
        cell = CELLS["motorik_build"]
        assert cell["num_bars"] == 4
        assert "humanize_per_bar" in cell
        bar1_vels = {h[4] for h in cell["hits"] if h[0] == 1}
        bar4_vels = {h[4] for h in cell["hits"] if h[0] == 4}
        assert bar1_vels == {"ghost"}
        assert bar4_vels == {"accent"}

    def test_slint_explosion_has_floor_tom_and_ride(self):
        cell = CELLS["slint_explosion"]
        instruments = {h[2] for h in cell["hits"]}
        assert "tom_floor" in instruments
        assert "ride" in instruments

    def test_athletic_angular_structure(self):
        cell = CELLS["athletic_angular"]
        assert cell["num_bars"] == 2
        instruments = {h[3] for h in cell["hits"]}
        assert "snare_ghost" in instruments
        assert "tom_floor" in instruments

    def test_postpunk_machine_no_ghost_has_hihat(self):
        cell = CELLS["postpunk_machine"]
        instruments = {h[2] for h in cell["hits"]}
        velocities = {h[3] for h in cell["hits"]}
        assert "hihat_closed" in instruments
        assert "ride" not in instruments
        assert "ghost" not in velocities

    def test_postpunk_busy_has_hihat_open(self):
        cell = CELLS["postpunk_busy"]
        assert cell["num_bars"] == 2
        instruments = {h[3] for h in cell["hits"]}
        assert "hihat_open" in instruments

    def test_unwound_dynamics_structure(self):
        cell = CELLS["unwound_dynamics"]
        assert cell["num_bars"] == 4
        assert "humanize_per_bar" in cell
        # Quiet bars have ride_bell
        quiet_instruments = {h[3] for h in cell["hits"] if h[0] in (1, 2)}
        assert "ride_bell" in quiet_instruments
        # Loud bars have kick + ride + snare
        loud_instruments = {h[3] for h in cell["hits"] if h[0] in (3, 4)}
        assert "kick" in loud_instruments
        assert "ride" in loud_instruments
        assert "snare" in loud_instruments

    def test_city_of_caterpillar_build_structure(self):
        cell = CELLS["city_of_caterpillar_build"]
        assert cell["num_bars"] == 8
        assert "humanize_per_bar" in cell
        # Progressive instrumentation: bars 1-2 ride_bell only
        bar1_instruments = {h[3] for h in cell["hits"] if h[0] == 1}
        assert bar1_instruments == {"ride_bell"}
        # Bars 7-8 should have kick, snare, ride
        bar7_instruments = {h[3] for h in cell["hits"] if h[0] == 7}
        assert "kick" in bar7_instruments
        assert "snare" in bar7_instruments
        assert "ride" in bar7_instruments
        assert "crash_1" in bar7_instruments

    def test_prob_slint_multi_bar_grid(self):
        cell = CELLS["prob_slint_4_4"]
        assert cell["num_bars"] == 4
        assert cell.get("type") == "probability"
        # All grid entries should be 6-tuples (multi-bar)
        for entry in cell["grid"]:
            assert len(entry) == 6, f"Expected 6-tuple, got {len(entry)}-tuple: {entry}"


# ── TestNewStylePools ────────────────────────────────────────────────────────

class TestNewStylePools:
    """Verify Phase 3 style pools exist and reference valid cells."""

    NEW_STYLES = [
        "sonic_youth", "slint", "post_punk", "wipers", "preoccupations",
        "dry_cleaning", "shame", "drive_like_jehu", "q_and_not_u", "atdi",
        "blood_brothers", "unwound", "city_of_caterpillar", "oxbow",
    ]

    @pytest.mark.parametrize("style", NEW_STYLES)
    def test_pool_exists(self, style):
        assert style in STYLE_POOLS, f"Style '{style}' missing from STYLE_POOLS"

    @pytest.mark.parametrize("style", NEW_STYLES)
    def test_pool_cells_exist(self, style):
        for cell_name in STYLE_POOLS[style]:
            assert cell_name in CELLS, f"Cell '{cell_name}' in pool '{style}' not found in CELLS"

    def test_posthardcore_has_athletic_angular(self):
        assert "athletic_angular" in STYLE_POOLS["posthardcore"]

    def test_noise_rock_has_unwound_dynamics(self):
        assert "unwound_dynamics" in STYLE_POOLS["noise_rock"]

    def test_screamo_has_city_of_caterpillar_build(self):
        assert "city_of_caterpillar_build" in STYLE_POOLS["screamo"]

    def test_euro_screamo_has_city_of_caterpillar_build(self):
        assert "city_of_caterpillar_build" in STYLE_POOLS["euro_screamo"]


# ── TestNewStylesEndToEnd ────────────────────────────────────────────────────

class TestNewStylesEndToEnd:
    """End-to-end generation tests for Phase 3 styles."""

    NEW_STYLES = [
        "sonic_youth", "slint", "post_punk", "wipers", "preoccupations",
        "dry_cleaning", "shame", "drive_like_jehu", "q_and_not_u", "atdi",
        "blood_brothers", "unwound", "city_of_caterpillar", "oxbow",
    ]

    @pytest.mark.parametrize("style", NEW_STYLES)
    def test_generate_4_bars(self, style):
        result = assemble(style=style, bars=4, tempo=130, seed=42)
        assert len(result["events"]) > 0

    @pytest.mark.parametrize("style", ["sonic_youth", "slint", "drive_like_jehu"])
    def test_generative_mode(self, style):
        result = assemble(style=style, bars=4, tempo=130, generative=True, seed=42)
        assert len(result["events"]) > 0

    def test_prob_slint_multi_bar_realization(self):
        """prob_slint_4_4 is 4-bar grid — 8 bars should cycle 2x."""
        result = assemble(style="slint", bars=8, tempo=100, generative=True, seed=42)
        assert len(result["events"]) > 0

    def test_slint_arrangement_mode(self):
        result = assemble_arrangement(
            style="slint", arrangement_str="4:atmospheric 4:drive",
            tempo=100, seed=42,
        )
        assert len(result["events"]) > 0

    def test_city_of_caterpillar_arrangement(self):
        result = assemble_arrangement(
            style="city_of_caterpillar",
            arrangement_str="8:build 4:blast 4:breakdown",
            tempo=130, seed=42,
        )
        assert len(result["events"]) > 0


# ── Advanced Humanization ────────────────────────────────────────────────────

class TestAdvancedHumanization:
    """Tests for velocity contour, flam, section drift, and ghost clustering."""

    # ── Velocity contour ─────────────────────────────────────────────────

    def test_velocity_contour_affects_ride(self):
        h = Humanizer(0.7, seed=1)
        base_vel = 90
        boosted = h.velocity_contour(base_vel, "ride", 2, 0.0)   # downbeat sub
        weakened = h.velocity_contour(base_vel, "ride", 2, 0.75)  # weakest sub
        assert boosted > weakened

    def test_contour_no_effect_on_kick(self):
        h = Humanizer(0.7, seed=1)
        vel = 90
        assert h.velocity_contour(vel, "kick", 1, 0.0) == vel

    def test_contour_disabled_at_zero(self):
        h = Humanizer(0.0, seed=1)
        vel = 90
        assert h.velocity_contour(vel, "ride", 1, 0.0) == vel
        assert h.velocity_contour(vel, "hihat_closed", 2, 0.5) == vel

    def test_beat1_emphasis(self):
        h = Humanizer(0.7, seed=1)
        base_vel = 90
        beat1 = h.velocity_contour(base_vel, "ride", 1, 0.0)
        beat2 = h.velocity_contour(base_vel, "ride", 2, 0.0)
        assert beat1 > beat2  # beat 1 gets extra boost

    def test_contour_clamps_velocity(self):
        h = Humanizer(1.0, seed=1)
        assert h.velocity_contour(125, "ride", 1, 0.0) <= 127
        assert h.velocity_contour(2, "ride", 3, 0.75) >= 1

    # ── Kick-snare flam ──────────────────────────────────────────────────

    def test_flam_separates_kick_snare(self):
        h = Humanizer(0.7, seed=42)
        events = [
            (960, "kick", 100),
            (960, "snare", 110),
            (1920, "hihat_closed", 80),
        ]
        result = h.apply_flam(events, tempo=120, ppq=480)
        kick_tick = next(t for t, i, v in result if i == "kick")
        snare_tick = next(t for t, i, v in result if i == "snare")
        assert kick_tick < snare_tick

    def test_flam_skips_ghost_velocity(self):
        h = Humanizer(0.7, seed=42)
        events = [
            (960, "kick", 100),
            (960, "snare", 40),  # ghost-level velocity
        ]
        result = h.apply_flam(events, tempo=120, ppq=480)
        kick_tick = next(t for t, i, v in result if i == "kick")
        assert kick_tick == 960  # unchanged

    def test_flam_disabled_at_low_humanize(self):
        h = Humanizer(0.1, seed=42)
        events = [
            (960, "kick", 100),
            (960, "snare", 110),
        ]
        result = h.apply_flam(events, tempo=120, ppq=480)
        kick_tick = next(t for t, i, v in result if i == "kick")
        assert kick_tick == 960  # unchanged

    # ── Section drift ────────────────────────────────────────────────────

    def test_drift_verse_positive(self):
        h = Humanizer(0.7, seed=1)
        drift = h.compute_section_drift_ms("verse", 3, 8)
        assert drift > 0  # drag = positive

    def test_drift_chorus_negative(self):
        h = Humanizer(0.7, seed=1)
        drift = h.compute_section_drift_ms("chorus", 0, 4)
        assert drift < 0  # push = negative

    def test_drift_build_gradual(self):
        h = Humanizer(0.7, seed=1)
        drift_early = h.compute_section_drift_ms("build", 0, 8)
        drift_late = h.compute_section_drift_ms("build", 7, 8)
        assert abs(drift_late) > abs(drift_early)  # increases over bars

    def test_drift_disabled_at_zero(self):
        h = Humanizer(0.0, seed=1)
        assert h.compute_section_drift_ms("verse", 3, 8) == 0.0
        assert h.compute_section_drift_ms("chorus", 0, 4) == 0.0

    def test_drift_unknown_section(self):
        h = Humanizer(0.7, seed=1)
        assert h.compute_section_drift_ms("nonexistent", 3, 8) == 0.0

    # ── Ghost clustering ─────────────────────────────────────────────────

    def test_ghost_clustering_pulls_toward_accent(self):
        h = Humanizer(0.7, seed=42)
        accent_tick = 960
        ghost_tick = 720  # before accent
        events = [
            (accent_tick, "snare", 110),
            (ghost_tick, "snare_ghost", 35),
            (480, "kick", 100),
        ]
        result = h.apply_ghost_clustering(events, 0.7, tempo=120, ppq=480)
        new_ghost_tick = next(t for t, i, v in result if i == "snare_ghost")
        # Ghost should have moved closer to accent (or at least changed)
        original_distance = abs(accent_tick - ghost_tick)
        new_distance = abs(accent_tick - new_ghost_tick)
        assert new_distance < original_distance

    def test_clustering_adds_paired_ghost(self):
        """With high cluster amount and enough runs, paired ghosts appear."""
        found_extra = False
        for seed in range(100):
            h = Humanizer(1.0, seed=seed)
            events = [
                (960, "snare", 120),
                (720, "snare_ghost", 30),
            ]
            result = h.apply_ghost_clustering(events, 1.0, tempo=120, ppq=480)
            ghost_count = sum(1 for _, i, _ in result if i == "snare_ghost")
            if ghost_count > 1:
                found_extra = True
                break
        assert found_extra, "Expected paired ghost to appear in at least one seed"

    def test_clustering_shellac_zero(self):
        cell = {"tags": ["shellac", "precise"]}
        assert get_cluster_amount(cell) == 0.0

    def test_get_cluster_amount_faraquet(self):
        cell = {"tags": ["faraquet", "angular"]}
        assert get_cluster_amount(cell) == 0.7

    def test_get_cluster_amount_default(self):
        cell = {"tags": ["unknown_tag"]}
        assert get_cluster_amount(cell) == 0.3

    # ── infer_section_type ───────────────────────────────────────────────

    def test_infer_section_type_blast(self):
        cell = {"tags": ["blast", "extreme"]}
        assert infer_section_type(cell) == "blast"

    def test_infer_section_type_default(self):
        cell = {"tags": []}
        assert infer_section_type(cell) == "verse"

    def test_infer_section_type_driving(self):
        cell = {"tags": ["driving", "intense"]}
        assert infer_section_type(cell) == "drive"

    # ── Integration / reproducibility ────────────────────────────────────

    def test_seed_reproducibility_advanced(self):
        """Same seed produces identical events with all advanced features."""
        r1 = assemble(style="faraquet", bars=4, tempo=140, seed=42)
        r2 = assemble(style="faraquet", bars=4, tempo=140, seed=42)
        assert r1["events"] == r2["events"]

    def test_events_sorted_after_humanization(self):
        result = assemble(style="faraquet", bars=4, tempo=140, seed=42)
        ticks = [e[0] for e in result["events"]]
        assert ticks == sorted(ticks)

    def test_all_ticks_non_negative(self):
        for style in ["faraquet", "noise_rock", "blast", "raein"]:
            result = assemble(style=style, bars=4, tempo=160, seed=42)
            for tick, inst, vel in result["events"]:
                assert tick >= 0, f"Negative tick {tick} for {inst} in style {style}"

    def test_arrangement_advanced_humanization(self):
        """Arrangement mode applies drift, flam, clustering without errors."""
        result = assemble_arrangement(
            style="faraquet",
            arrangement_str="4:verse 4:chorus 2:blast",
            tempo=140, seed=42,
        )
        assert len(result["events"]) > 0
        ticks = [e[0] for e in result["events"]]
        assert ticks == sorted(ticks)
        assert all(t >= 0 for t, _, _ in result["events"])

    def test_layered_advanced_humanization(self):
        """Layer mode applies drift, flam, clustering without errors."""
        result = assemble_layered(
            layers={"kick": "blast_traditional", "cymbal": "shellac_floor_tom_drive"},
            bars=4, tempo=160, seed=42,
        )
        assert len(result["events"]) > 0
        assert all(t >= 0 for t, _, _ in result["events"])


class TestUniqueFilepath:
    """Tests for unique_filepath() auto-increment."""

    def test_returns_original_when_no_conflict(self, tmp_path):
        p = tmp_path / "test.mid"
        assert unique_filepath(str(p)) == str(p)

    def test_appends_1_when_original_exists(self, tmp_path):
        p = tmp_path / "test.mid"
        p.touch()
        result = unique_filepath(str(p))
        assert result == str(tmp_path / "test_1.mid")

    def test_appends_2_when_original_and_1_exist(self, tmp_path):
        (tmp_path / "test.mid").touch()
        (tmp_path / "test_1.mid").touch()
        result = unique_filepath(str(tmp_path / "test.mid"))
        assert result == str(tmp_path / "test_2.mid")

    def test_preserves_directory_and_extension(self, tmp_path):
        sub = tmp_path / "output"
        sub.mkdir()
        (sub / "pattern.mid").touch()
        result = unique_filepath(str(sub / "pattern.mid"))
        assert result == str(sub / "pattern_1.mid")
        assert result.endswith(".mid")


# ── End-of-track bar alignment ───────────────────────────────────────────────

class TestEndOfTrackBarAlignment:
    """Verify MIDI files end exactly at the bar boundary."""

    def _get_total_ticks(self, midi_path):
        """Sum all delta times in the track to get total tick length."""
        mid = mido.MidiFile(midi_path)
        return sum(msg.time for msg in mid.tracks[0])

    def test_end_of_track_3_4(self, tmp_path):
        """4 bars of 3/4 should produce total ticks = 4 * 3 * 480 = 5760."""
        result = assemble(cell_name="waltz_punk", bars=4, tempo=120,
                         time_sig="3/4", humanize=0.0, seed=42)
        out = str(tmp_path / "test_3_4.mid")
        write_midi(result["events"], result["tempo"],
                  result["time_signatures"], "ugritone", out)
        assert self._get_total_ticks(out) == 4 * 3 * 480

    def test_end_of_track_4_4(self, tmp_path):
        """4 bars of 4/4 should produce total ticks = 4 * 4 * 480 = 7680."""
        result = assemble(cell_name="blast_traditional", bars=4, tempo=120,
                         time_sig="4/4", humanize=0.0, seed=42)
        out = str(tmp_path / "test_4_4.mid")
        write_midi(result["events"], result["tempo"],
                  result["time_signatures"], "ugritone", out)
        assert self._get_total_ticks(out) == 4 * 4 * 480

    def test_end_of_track_mixed_meter(self, tmp_path):
        """2 bars 3/4 + 2 bars 4/4 = 2*3*480 + 2*4*480 = 6720."""
        result = assemble_arrangement(
            style="fugazi", arrangement_str="2:verse@3/4 2:drive@4/4",
            tempo=120, humanize=0.0, seed=42)
        out = str(tmp_path / "test_mixed.mid")
        write_midi(result["events"], result["tempo"],
                  result["time_signatures"], "ugritone", out)
        assert self._get_total_ticks(out) == 2 * 3 * 480 + 2 * 4 * 480


# ── Fill randomization ───────────────────────────────────────────────────────

class TestFillRandomization:
    """Verify fill selection uses tag scoring and RNG tie-breaking."""

    def test_fill_selection_uses_rng_for_ties(self):
        """When multiple fills tie on score, different seeds should pick different ones."""
        import random
        from cell_library import get_fill_cells

        fill_cells = get_fill_cells()
        if len(fill_cells) < 2:
            pytest.skip("Need at least 2 fill cells for this test")

        # Use a fake cell with no tags to force all fills to tie at score 0
        fake_cell_tags = set()
        scored = [(len(fake_cell_tags & set(f.get("tags", []))), f) for f in fill_cells]
        best_score = max(s for s, _ in scored)
        top_fills = [f for s, f in scored if s == best_score]

        if len(top_fills) < 2:
            pytest.skip("Need at least 2 tied fill cells for this test")

        picks = set()
        for seed in range(50):
            rng = random.Random(seed)
            pick = rng.choice(top_fills)
            picks.add(pick["name"])
        assert len(picks) > 1, "RNG should select different fills across different seeds"

    def test_fill_scoring_prefers_tag_overlap(self):
        """Fills with more tag overlap should be preferred."""
        import random

        fill_a = {"name": "fill_a", "tags": ["blast", "intense", "fill"], "role": "fill",
                  "time_sig": (4, 4), "num_bars": 1, "humanize": 0.5, "hits": []}
        fill_b = {"name": "fill_b", "tags": ["fill", "general"], "role": "fill",
                  "time_sig": (4, 4), "num_bars": 1, "humanize": 0.5, "hits": []}
        fills = [fill_a, fill_b]

        cell_tags = {"blast", "intense"}
        scored = [(len(cell_tags & set(f.get("tags", []))), f) for f in fills]
        best_score = max(s for s, _ in scored)
        top_fills = [f for s, f in scored if s == best_score]

        assert len(top_fills) == 1
        assert top_fills[0]["name"] == "fill_a"


# ── 6/4 cells ────────────────────────────────────────────────────────────────

class TestSixFourCells:
    """Verify 6/4 cells are correctly defined and usable."""

    def test_postrock_6_4_in_cells(self):
        assert "postrock_6_4" in CELLS

    def test_driving_6_4_in_cells(self):
        assert "driving_6_4" in CELLS

    def test_postrock_6_4_time_sig(self):
        cell = CELLS["postrock_6_4"]
        assert cell["time_sig"] == (6, 4)

    def test_driving_6_4_time_sig(self):
        cell = CELLS["driving_6_4"]
        assert cell["time_sig"] == (6, 4)

    def test_postrock_6_4_hits_within_time_sig(self):
        cell = CELLS["postrock_6_4"]
        for hit in cell["hits"]:
            beat = hit[0]
            assert 1 <= beat <= 6, f"Beat {beat} out of range for 6/4"

    def test_driving_6_4_hits_within_time_sig(self):
        cell = CELLS["driving_6_4"]
        for hit in cell["hits"]:
            beat = hit[0]
            assert 1 <= beat <= 6, f"Beat {beat} out of range for 6/4"

    def test_6_4_bar_length(self, tmp_path):
        """4 bars of 6/4 should produce total ticks = 4 * 6 * 480 = 11520."""
        result = assemble(cell_name="postrock_6_4", bars=4, tempo=100,
                         time_sig="6/4", humanize=0.0, seed=42)
        out = str(tmp_path / "test_6_4.mid")
        write_midi(result["events"], result["tempo"],
                  result["time_signatures"], "ugritone", out)
        total = sum(msg.time for msg in mido.MidiFile(out).tracks[0])
        assert total == 4 * 6 * 480

    def test_6_4_in_style_pools(self):
        assert "postrock_6_4" in STYLE_POOLS.get("postrock", [])
        assert "driving_6_4" in STYLE_POOLS.get("posthardcore", [])
        assert "driving_6_4" in STYLE_POOLS.get("fugazi", [])


# ── MIDI Duration / Overshoot Tests ────────────────────────────────────────

class TestMidiNoOvershoot:
    """Verify no MIDI event exceeds the expected bar boundary for odd meters."""

    @pytest.mark.parametrize("time_sig,tempo", [
        ("3/4", 60), ("3/4", 120), ("3/4", 140), ("3/4", 180),
        ("7/8", 60), ("7/8", 120), ("7/8", 140), ("7/8", 180),
        ("6/8", 60), ("6/8", 120), ("6/8", 140), ("6/8", 180),
    ])
    def test_no_event_exceeds_bar_boundary(self, time_sig, tempo):
        """All MIDI events (especially note_off) must land at or before the expected end tick."""
        with tempfile.NamedTemporaryFile(suffix=".mid", delete=False) as f:
            tmp_path = f.name
        try:
            result = assemble(
                style="fugazi", tempo=tempo, bars=4, time_sig=time_sig,
                seed=42, humanize=0.7, swing=0.0, vary=0.0,
            )
            write_midi(
                events=result["events"], tempo=result["tempo"],
                time_signatures=result["time_signatures"],
                kit_mapping_path="ugritone", output_path=tmp_path,
            )
            mid = mido.MidiFile(tmp_path)

            # Calculate expected end tick
            ts_list = result["time_signatures"]
            last_ts = ts_list[-1]
            expected_end = calculate_bar_start_ticks(last_ts["bar_end"] + 1, ts_list)

            # Walk track and check all absolute ticks
            abs_tick = 0
            for msg in mid.tracks[0]:
                abs_tick += msg.time
                if msg.type in ("note_on", "note_off"):
                    assert abs_tick <= expected_end, (
                        f"{time_sig}@{tempo}bpm: {msg.type} at tick {abs_tick} "
                        f"exceeds expected end {expected_end}"
                    )
        finally:
            os.unlink(tmp_path)


# ── MIDI Pipeline Validation ────────────────────────────────────────────────

from validate_midi import validate_pipeline, run_quick


class TestMidiValidation:
    @pytest.mark.parametrize("style", ["noise_rock", "blast", "faraquet", "post_punk",
                                        "screamo", "euro_screamo", "black_metal", "slint"])
    def test_pipeline_validation(self, style):
        result = validate_pipeline(style=style, bars=4, tempo=120, time_sig="4/4",
                                   humanize=0.0, mode="single", kit_name="ugritone", seed=42)
        assert result.passed, f"{result.label}: {result.errors}"

    def test_arrangement_validation(self):
        result = validate_pipeline(style="fugazi", bars=4, tempo=130, time_sig="4/4",
                                   humanize=0.0, mode="arrangement",
                                   arrangement_str="2:verse 2:drive", kit_name="ugritone", seed=42)
        assert result.passed, f"{result.label}: {result.errors}"

    def test_quick_suite(self):
        results = run_quick()
        failures = [r for r in results if not r.passed]
        assert not failures, f"{len(failures)} failures: {[r.label for r in failures]}"


class TestStage1ShapedRandomness:
    """Trig conditions, Euclidean cells, and syncopation/tension steering."""

    def test_euclid_pattern_known_values(self):
        # Modulo form: downbeat-anchored rotation of canonical Bjorklund.
        assert _euclid_pattern(3, 8) == [True, False, False, True, False, False, True, False]
        # E(5,8) gaps must be maximally even (all gaps in {1,2}).
        p = _euclid_pattern(5, 8)
        onsets = [i for i, v in enumerate(p) if v]
        gaps = [(b - a) for a, b in zip(onsets, onsets[1:] + [onsets[0] + 8])]
        assert sum(p) == 5 and set(gaps) <= {1, 2}, (p, gaps)
        assert sum(_euclid_pattern(7, 16)) == 7
        assert _euclid_pattern(4, 4) == [True] * 4

    def test_trig_condition_semantics(self):
        # A:B — fire on pass A of every B cycles
        assert _trig_allows("2:2", 2, 8, False)
        assert _trig_allows("2:2", 4, 8, False)
        assert not _trig_allows("2:2", 1, 8, False)
        assert _trig_allows("4:4", 4, 4, False)
        assert not _trig_allows("4:4", 3, 4, False)
        # 1st / last
        assert _trig_allows("1st", 1, 4, False) and not _trig_allows("1st", 2, 4, False)
        assert _trig_allows("last", 4, 4, False) and not _trig_allows("last", 1, 4, False)
        # pre chains
        assert _trig_allows("pre", 1, 4, True) and not _trig_allows("pre", 1, 4, False)
        assert _trig_allows("!pre", 1, 4, False) and not _trig_allows("!pre", 1, 4, True)
        # empty = always; unknown fails open
        assert _trig_allows("", 3, 4, False)
        assert _trig_allows("wat", 3, 4, False)

    def test_conditioned_entry_gates_by_pass(self):
        import random
        cell = {
            "name": "t", "type": "probability", "tags": ["generative"],
            "time_sig": (4, 4), "num_bars": 1, "humanize": 0.0, "role": "groove",
            "grid": [
                (1, 0.0, "kick", 1.0, "accent"),
                (3, 0.0, "china", 1.0, "accent", "2:2"),
            ],
        }
        hits = realize_probability_grid(cell, 4, random.Random(0))
        china_bars = sorted(h[0] for h in hits if h[3] == "china")
        assert china_bars == [2, 4], f"2:2 condition must fire on passes 2 and 4, got {china_bars}"

    def test_euclidean_realization_shape(self):
        cell = CELLS["euclid_math_7_8"]
        hits = realize_euclidean(cell, 4, 0)
        assert hits
        assert {h[0] for h in hits} == {1, 2, 3, 4}
        for bar, beat, sub, inst, vel in hits:
            assert 1 <= beat <= 7
            assert sub in (0.0, 0.5)

    def test_euclidean_polymeter_phases(self):
        # The 10-slot ghost limb must not repeat identically each 14-slot bar.
        cell = CELLS["euclid_math_7_8"]
        hits = realize_euclidean(cell, 4, 0)
        g1 = sorted((h[1], h[2]) for h in hits if h[0] == 1 and h[3] == "snare_ghost")
        g2 = sorted((h[1], h[2]) for h in hits if h[0] == 2 and h[3] == "snare_ghost")
        assert g1 != g2

    def test_euclidean_dice_rotates_but_anchors_hold(self):
        cell = CELLS["euclid_blackmetal_pulse_4_4"]
        a = realize_euclidean(cell, 2, 0)
        b = realize_euclidean(cell, 2, 5)
        assert a != b, "dice_rotate limb must move across seeds"
        kicks_a = sorted(h[:3] for h in a if h[3] == "kick")
        kicks_b = sorted(h[:3] for h in b if h[3] == "kick")
        assert kicks_a == kicks_b, "anchor limb (dice_rotate False) must not move"

    def test_euclidean_through_assemble(self):
        result = assemble(cell_name="euclid_skramz_surge_4_4", bars=4, tempo=160, seed=7)
        assert len(result["events"]) > 0

    def test_steering_deterministic(self):
        a = assemble(style="posthardcore", bars=4, tempo=155, seed=11, generative=True)
        b = assemble(style="posthardcore", bars=4, tempo=155, seed=11, generative=True)
        assert a["events"] == b["events"]

    def test_fill_cells_no_stick_collisions(self):
        # A fill must never ask one right hand to be in two places: no
        # snare-family + tom-family hit on the same (bar, beat, sub).
        snares = {"snare", "snare_rim", "snare_ghost"}
        toms = {"tom_high", "tom_mid_high", "tom_mid", "tom_low", "tom_floor"}
        from assembler import _normalize_hits
        for name, cell in CELLS.items():
            if cell.get("role") != "fill" or cell.get("type") in ("probability", "euclidean"):
                continue
            positions = {}
            for bar, beat, sub, inst, _vel in _normalize_hits(cell):
                positions.setdefault((bar, beat, sub), set()).add(inst)
            for pos, insts in positions.items():
                assert not (insts & snares and insts & toms), \
                    f"fill '{name}' has snare+tom at {pos}: {insts}"

    def test_fills_exist_for_every_shipped_meter(self):
        from cell_library import CELLS as all_cells
        fill_meters = {tuple(c["time_sig"]) for c in all_cells.values() if c["role"] == "fill"}
        for meter in [(3, 4), (4, 4), (5, 4), (6, 4), (6, 8), (7, 8)]:
            assert meter in fill_meters, f"no fill cell for {meter}"


class TestPhaseBSectionDynamics:
    """Section dynamics table, into-aware fill sections."""

    def test_section_vel_offset_ramps(self):
        from assembler import _section_vel_offset
        # Build rises from -12 toward +3 across 8 bars.
        assert _section_vel_offset("build", 0) == -12
        assert _section_vel_offset("build", 7) > 0
        # Atmospheric stays down; blast stays up; unknown sections are neutral.
        assert _section_vel_offset("atmospheric", 3) == -14
        assert _section_vel_offset("blast", 3) == 7
        assert _section_vel_offset("nonsense", 5) == 0

    def test_fill_section_picks_into_aware_fill(self):
        import random
        from cell_library import get_cell_for_section
        for seed in range(8):
            rng = random.Random(seed)
            cell = get_cell_for_section([], "fill", requested_time_sig=(4, 4),
                                        rng=rng, next_section="blast")
            assert cell is not None and cell["role"] == "fill"
            assert tuple(cell["time_sig"]) == (4, 4)
            assert "into_blast" in cell["tags"], cell["name"]
        # Odd meter fills resolve too.
        cell = get_cell_for_section([], "fill", requested_time_sig=(7, 8),
                                    rng=random.Random(1), next_section="blast")
        assert cell is not None and tuple(cell["time_sig"]) == (7, 8)

    def test_arrangement_with_fill_section(self):
        result = assemble_arrangement("screamo", "1:verse 1:fill 1:blast",
                                      tempo=160, humanize=0.0, seed=4, generative=True)
        assert len(result["events"]) > 0
        assert result["total_bars"] == 3

    def test_quiet_sections_quieter_than_loud(self):
        result = assemble_arrangement(
            "euro_screamo", "4:atmospheric 4:blast", tempo=140, humanize=0.0,
            seed=0, generative=True)
        bar_ticks = 4 * 480
        quiet = [v for t, _, v in result["events"] if t < 4 * bar_ticks]
        loud = [v for t, _, v in result["events"] if t >= 4 * bar_ticks]
        assert quiet and loud
        assert sum(loud) / len(loud) > sum(quiet) / len(quiet) + 8


class TestZonaPool:
    """The jazz-on-emoviolence pool: format discipline for the comping cells."""

    def _zona_cells(self):
        from cell_library import CELLS, STYLE_POOLS
        return [CELLS[n] for n in STYLE_POOLS["zona"]]

    def test_zona_pool_exists_with_comp_anchor_first(self):
        from cell_library import STYLE_POOLS
        assert STYLE_POOLS["zona"][0] == "prob_jazz_comp_4_4"
        # The anchor's POSITION is what this pins (it sets song-mode ghost
        # clustering via the "jazz" tag). The pool is allowed to grow as
        # section vocabulary gets filled in, so this is a floor, not an equality.
        assert len(STYLE_POOLS["zona"]) >= 8

    def test_zona_subs_stay_on_the_sixteenth_grid(self):
        # Swing purity: the SWING param supplies the triplet lean at runtime;
        # authored subs must stay on the straight grid, never pre-swung.
        legal = {0.0, 0.25, 0.5, 0.75}
        for cell in self._zona_cells():
            entries = cell.get("grid", [])
            for e in entries:
                sub = e[1] if isinstance(e[2], str) else (e[1] if len(e) == 5 else e[2])
                assert sub in legal, f"{cell['name']}: sub {sub} off-grid"

    def test_zona_prob_cells_keep_an_on_beat_anchor(self):
        # At least one kick/snare entry at sub 0.0 per prob cell keeps the
        # syncopation guard in its band (all-offbeat bars re-roll forever).
        from assembler import _normalize_grid
        for cell in self._zona_cells():
            if cell.get("type") != "probability":
                continue
            grid = _normalize_grid(cell)
            anchors = [g for g in grid if g[3] in ("kick", "snare") and g[2] == 0.0]
            assert anchors, f"{cell['name']} has no on-beat kick/snare anchor"

    def test_zona_cluster_amount_is_jazz(self):
        from humanizer import get_cluster_amount
        from cell_library import CELLS
        assert get_cluster_amount(CELLS["prob_jazz_comp_4_4"]) == 0.65


class TestNotation:
    """notation.py: .mid -> drummer-readable MusicXML."""

    def _make_mid(self, tmp_path, result, name):
        from midi_engine import write_midi
        p = str(tmp_path / name)
        write_midi(result["events"], result["tempo"], result["time_signatures"],
                   "kit_mappings/ugritone.json", p)
        return p

    def test_snap_is_idempotent_and_lossless_at_humanize_zero(self, tmp_path):
        import notation
        result = assemble(cell_name="fugazi_driving_chorus", bars=2, tempo=150,
                          humanize=0.0, seed=1)
        mid = self._make_mid(tmp_path, result, "clean.mid")
        events, _, ppq, _ = notation.read_events(mid)
        sixteenth = ppq // 4
        # At humanize 0 every tick is already on-grid: snapping changed nothing,
        # so slot * sixteenth reproduces the original tick set exactly.
        engine_ticks = sorted({t for t, _, _ in result["events"]})
        snapped_ticks = sorted({slot * sixteenth for slot, _, _ in events})
        assert snapped_ticks == engine_ticks

    def test_meter_changes_survive(self, tmp_path):
        import xml.etree.ElementTree as ET
        import notation
        result = assemble_arrangement("posthardcore", "2:verse@7/8 2:drive@6/8",
                                      tempo=160, humanize=0.4, seed=2, generative=True)
        mid = self._make_mid(tmp_path, result, "meters.mid")
        out = str(tmp_path / "meters.musicxml")
        notation.mid_to_musicxml(mid, out)
        root = ET.parse(out).getroot()
        times = [(t.find("beats").text, t.find("beat-type").text)
                 for t in root.findall(".//time")]
        assert ("7", "8") in times and ("6", "8") in times
        assert len(root.findall(".//measure")) == 4

    def test_ghosts_and_accents_survive_the_round_trip(self, tmp_path):
        import xml.etree.ElementTree as ET
        import notation
        result = assemble(style="zona", bars=4, tempo=140, humanize=0.5,
                          seed=3, generative=True)
        mid = self._make_mid(tmp_path, result, "zona.mid")
        out = str(tmp_path / "zona.musicxml")
        notation.mid_to_musicxml(mid, out)
        root = ET.parse(out).getroot()
        notes = [n for n in root.findall(".//note") if n.find("rest") is None]
        ghosts = [n for n in notes if n.find("notehead[@parentheses='yes']") is not None]
        accents = root.findall(".//accent")
        assert ghosts, "zona ghost chatter must render in parentheses"
        assert accents, "accents must be marked"

    def test_voice_durations_balance_every_measure(self, tmp_path):
        import xml.etree.ElementTree as ET
        import notation
        result = assemble(style="screamo", bars=4, tempo=180, humanize=0.4,
                          seed=7, generative=True)
        mid = self._make_mid(tmp_path, result, "sc.mid")
        out = str(tmp_path / "sc.musicxml")
        notation.mid_to_musicxml(mid, out)
        root = ET.parse(out).getroot()
        for m in root.findall(".//measure"):
            sums = {}
            for n in m.findall("note"):
                if n.find("chord") is not None:
                    continue
                v = n.find("voice").text
                sums[v] = sums.get(v, 0) + int(n.find("duration").text)
            assert len(set(sums.values())) <= 1, f"measure {m.get('number')}: {sums}"


# ── Doubled-note regressions (validate_midi --full caught these, pytest did not) ──

def _dupes(events):
    """(tick, instrument) pairs that appear more than once."""
    from collections import Counter
    return [k for k, n in Counter((e[0], e[1]) for e in events).items() if n > 1]


class TestDoubledNotes:
    """A hit must reach the sampler once. Each test names the bug it pins."""

    def test_lone_hihat_pedal_survives_once(self):
        # hihat_pedal was in the cymbal set AND the foot set, so a pedal alone
        # on a slot came out twice (zona's comping cell, every pass).
        out = _validate_physical_constraints([(1, 2, 0.0, "hihat_pedal", "soft")])
        assert len(out) == 1

    def test_pedal_coexists_with_hands_and_does_not_displace_the_hat(self):
        hits = [(1, 1, 0.0, "hihat_pedal", "soft"), (1, 1, 0.0, "hihat_closed", "normal"),
                (1, 1, 0.0, "kick", "normal")]
        out = _validate_physical_constraints(hits)
        assert sorted(h[3] for h in out) == ["hihat_closed", "hihat_pedal", "kick"]

    def test_lone_hihat_pedal_survives_once_in_layer_conflicts(self):
        out = _resolve_layer_conflicts([(1, 2, 0.0, "hihat_pedal", "soft")])
        assert len(out) == 1

    def test_zona_comping_has_no_doubled_pedal(self):
        r = assemble(cell_name="prob_jazz_comp_4_4", bars=8, tempo=140, humanize=0.0, seed=3)
        assert _dupes(r["events"]) == []

    @pytest.mark.parametrize("section", ["chorus", "blast", "breakdown", "drive"])
    def test_arrangement_section_start_is_not_stacked(self, section):
        # assemble_arrangement injected a crash+kick on beat 1 of every intense
        # section whether or not the cell already played them: 129 of 132
        # section starts across the styles doubled a kick or crash.
        bad = []
        for style in STYLE_POOLS:
            r = assemble_arrangement(style, f"2:verse 2:{section}", tempo=150,
                                     humanize=0.0, seed=5)
            bad += [(style, d) for d in _dupes(r["events"])]
        assert bad == []

    def test_arrangement_still_opens_an_intense_section_with_crash_and_kick(self):
        # The guard must not turn the accent off: every style still gets a
        # crash and a kick on the downbeat of its blast.
        for style in STYLE_POOLS:
            r = assemble_arrangement(style, "2:verse 2:blast", tempo=150, humanize=0.0, seed=5)
            tick = calculate_bar_start_ticks(3, r["time_signatures"])
            at = {e[1] for e in r["events"] if e[0] == tick}
            assert any(i.startswith("crash") for i in at), style
            assert "kick" in at, style

    def test_write_midi_collapses_same_tick_same_pitch(self, tmp_path):
        ts = [{"bar_start": 1, "bar_end": 1, "numerator": 4, "denominator": 4}]
        events = [(0, "kick", 90), (0, "kick", 120), (480, "snare", 100)]
        out = str(tmp_path / "dup.mid")
        write_midi(events, 120, ts, "ugritone", out)
        ons = [(m.note, m.velocity) for m in mido.MidiFile(out).tracks[0]
               if m.type == "note_on" and m.velocity > 0]
        assert len(ons) == 2
        assert (36, 120) in ons or any(v == 120 for _, v in ons)  # loudest kept


class TestLayerModeRealization:
    """Layer mode must key realized cells by OUTPUT bar (PROJECT.md lesson 5)."""

    @pytest.mark.parametrize("meter", ["3/4", "5/4", "6/4", "6/8", "7/8"])
    def test_layered_odd_meter_matches_the_bar(self, meter):
        # The layered dummy cell had no time_sig, so the meter adapter treated
        # it as 4/4 and vamped/clipped every bar in any other meter.
        num, den = (int(x) for x in meter.split("/"))
        pool = [n for n in BUILTIN_CELLS
                if BUILTIN_CELLS[n].get("time_sig") == (num, den)
                and BUILTIN_CELLS[n].get("role") == "groove"
                and BUILTIN_CELLS[n].get("type") not in ("probability", "euclidean")]
        if not pool:
            pytest.skip(f"no fixed {meter} groove cell")
        name = pool[0]
        r = assemble_layered({"kick": name, "snare": name, "cymbal": name, "toms": name},
                             bars=2, tempo=120, time_sig=meter, humanize=0.0, seed=1)
        plain = assemble(cell_name=name, bars=2, tempo=120, time_sig=meter, humanize=0.0, seed=1)
        assert _dupes(r["events"]) == []
        # plain assemble() adds a bar-1 crash that layer mode does not; the
        # adapter bug used to ADD ~9 vamped hits instead.
        assert 0 <= len(plain["events"]) - len(r["events"]) <= 1
        assert {(e[0], e[1]) for e in r["events"]} <= {(e[0], e[1]) for e in plain["events"]}

    def test_euclidean_layer_phases_across_bars(self):
        r = assemble_layered({"toms": "euclid_noise_polymeter_4_4"}, bars=4, tempo=120,
                             humanize=0.0, seed=1)
        bar = calculate_bar_start_ticks(2, r["time_signatures"])
        per_bar = [sorted(e[0] - i * bar for e in r["events"] if i * bar <= e[0] < (i + 1) * bar)
                   for i in range(4)]
        assert len({tuple(b) for b in per_bar}) > 1, "every bar replayed bar 1: phasing lost"

    @pytest.mark.parametrize("layer", ["kick", "snare", "cymbal"])
    def test_prob_layer_matches_the_realized_grid(self, layer):
        # A single probability layer must play exactly what the grid realizes
        # over the whole pattern, bar for bar. Per-bar re-realization made trig
        # conditions (`2:2` answers, `1st`/`last`) unreachable under --kick etc.
        import random
        name = "prob_jazz_comp_4_4"
        r = assemble_layered({layer: name}, bars=4, tempo=120, humanize=0.0, seed=7)
        realized = realize_probability_grid(get_cell(name), 4, random.Random(7))
        want = _resolve_layer_conflicts(extract_layer(realized, layer))
        ts = r["time_signatures"]
        want_ticks = sorted((position_to_ticks(b, beat, sub, ts), inst)
                            for b, beat, sub, inst, _ in want)
        assert sorted((e[0], e[1]) for e in r["events"]) == want_ticks


# ── Meter adapter ─────────────────────────────────────────────────────────────

_ADAPT_METERS = [(3, 4), (4, 4), (5, 4), (6, 4), (6, 8), (7, 8), (9, 8), (12, 8), (2, 4), (15, 4)]


def _bar_ticks(sig):
    return sig[0] * (DEFAULT_PPQ * 4 // sig[1])


def _tick_in_bar(hit, sig):
    _, beat, sub, _, _ = hit
    return (beat - 1 + sub) * (DEFAULT_PPQ * 4 // sig[1])


def _old_adapter(bar_hits, cell_beats, bar_beats):
    """The adapter as it was before denominators were considered (reference)."""
    if cell_beats == bar_beats:
        return bar_hits
    adapted = [h for h in bar_hits if h[1] <= bar_beats]
    shift = cell_beats
    while shift < bar_beats:
        adapted += [(b, beat + shift, s, i, v)
                    for b, beat, s, i, v in bar_hits if beat + shift <= bar_beats]
        shift += cell_beats
    return adapted


class TestMeterAdapter:
    HITS = [(1, 1, 0.0, "kick", "accent"), (1, 2, 0.0, "snare", "normal"),
            (1, 2, 0.5, "hihat_closed", "soft"), (1, 3, 0.25, "kick", "normal"),
            (1, 4, 0.0, "snare", "accent"), (1, 4, 0.75, "snare_ghost", "ghost")]

    @pytest.mark.parametrize("cn,bn", [(4, 6), (4, 3), (4, 5), (7, 4), (6, 9), (3, 3)])
    @pytest.mark.parametrize("den", [4, 8])
    def test_same_denominator_is_unchanged(self, cn, bn, den):
        # The equal-denominator path decides RNG order for every adapted bar
        # already heard in Bitwig: it must stay byte-identical.
        got = _adapt_to_bar(self.HITS, (cn, den), (bn, den))
        assert got == _old_adapter(self.HITS, cn, bn)

    def test_quarter_note_stays_a_quarter_in_a_six_eight_bar(self):
        # 4/4 beat 2 is tick 480. In 6/8 (240-tick beats) that is beat 3. It used
        # to land on beat 2 (tick 240): the whole cell at double speed.
        got = _adapt_to_bar(self.HITS, (4, 4), (6, 8))
        snare = [h for h in got if h[3] == "snare"]
        assert (1, 3, 0.0) == snare[0][:3]
        assert _tick_in_bar(snare[0], (6, 8)) == 480

    def test_a_wider_cell_is_clipped_not_compressed(self):
        # 4/4 in 7/8: the figure keeps its pulse and loses what passes the bar.
        got = _adapt_to_bar(self.HITS, (4, 4), (7, 8))
        assert all(_tick_in_bar(h, (7, 8)) < _bar_ticks((7, 8)) for h in got)
        # beat 4 of the cell is at tick 1440; the 7/8 bar is 1680 long, so it stays.
        assert any(h[3] == "snare" and _tick_in_bar(h, (7, 8)) == 1440 for h in got)

    def test_a_six_eight_cell_vamps_twice_into_six_four(self):
        cell = [(1, 1, 0.0, "kick", "accent"), (1, 4, 0.0, "snare", "accent")]
        got = _adapt_to_bar(cell, (6, 8), (6, 4))
        assert [_tick_in_bar(h, (6, 4)) for h in got] == [0, 720, 1440, 2160]

    @pytest.mark.parametrize("cell_sig", _ADAPT_METERS)
    @pytest.mark.parametrize("bar_sig", _ADAPT_METERS)
    def test_every_adapted_hit_lands_inside_the_bar(self, cell_sig, bar_sig):
        hits = [h for h in self.HITS if h[1] <= cell_sig[0]]
        got = _adapt_to_bar(hits, cell_sig, bar_sig)
        assert got, "an adapted bar must never be silent"
        for h in got:
            assert 0 <= _tick_in_bar(h, bar_sig) < _bar_ticks(bar_sig), (cell_sig, bar_sig, h)

    def test_degenerate_signatures_do_not_loop_forever(self):
        assert _adapt_to_bar(self.HITS, (4, 0), (4, 4)) == self.HITS
        assert _adapt_to_bar(self.HITS, (0, 4), (4, 4)) == self.HITS

    @pytest.mark.parametrize("meter", ["6/8", "7/8", "9/8", "12/8", "2/4"])
    def test_a_forced_meter_plays_inside_its_bars_for_every_style(self, meter):
        num, den = (int(x) for x in meter.split("/"))
        for style in STYLE_POOLS:
            r = assemble(style=style, bars=4, tempo=140, time_sig=meter, humanize=0.0, seed=3)
            end = calculate_bar_start_ticks(5, r["time_signatures"])
            assert r["events"], style
            assert all(0 <= e[0] < end for e in r["events"]), (style, meter)


# ── Drift checks: the plugin's data files must match their sources ────────────

class TestDrift:
    """These run in CI. The plugin embeds builtin.json and checks a golden
    vector, and either can go stale silently when the Python side changes."""

    def test_builtin_json_matches_cell_library(self):
        import export_cells
        assert export_cells.is_current(), (
            "plugin/cells/builtin.json is stale: run `python export_cells.py` and commit it")

    def test_golden_vector_matches_the_reference_engine(self):
        import export_golden
        assert export_golden.is_current(), (
            "plugin/fixtures/golden_vector.json is stale: if the engine change was intended, "
            "run `python export_golden.py`, re-verify BOTH suites, and commit it")

    def test_a_missing_or_corrupt_export_reads_as_stale(self, tmp_path):
        import export_cells
        bad = tmp_path / "builtin.json"
        assert not export_cells.is_current(str(bad))
        bad.write_text("{not json")
        assert not export_cells.is_current(str(bad))


# ── Input validation: bad input is a message, not a traceback ─────────────────

class TestInputValidation:
    @pytest.mark.parametrize("text,want", [("4/4", (4, 4)), ("7/8", (7, 8)), ("15/4", (15, 4)),
                                           ("2/2", (2, 2)), ("5/16", (5, 16))])
    def test_good_time_signatures(self, text, want):
        from assembler import parse_time_sig
        assert parse_time_sig(text) == want

    @pytest.mark.parametrize("text", ["4/0", "0/4", "4", "x/y", "", "4/3", "33/4", "-1/4", "4/4/4", "7/32"])
    def test_bad_time_signatures_are_value_errors(self, text):
        from assembler import parse_time_sig
        with pytest.raises(ValueError):
            parse_time_sig(text)

    @pytest.mark.parametrize("kwargs", [{"tempo": 0}, {"tempo": -5}, {"bars": 0}, {"bars": -2}])
    def test_engine_rejects_a_run_it_cannot_do(self, kwargs):
        # tempo 0 divided by zero in the humanizer; bars <= 0 wrote an empty file.
        with pytest.raises(ValueError):
            assemble(style="screamo", **kwargs)

    def test_degenerate_meters_are_rejected_everywhere(self):
        with pytest.raises(ValueError):
            assemble(style="screamo", time_sig="4/0")
        with pytest.raises(ValueError):
            assemble_arrangement("screamo", "4:verse", time_sig="0/4")
        with pytest.raises(ValueError):
            assemble_layered({"kick": "blast_traditional"}, time_sig="4/0")
        with pytest.raises(ValueError):
            parse_arrangement("4:verse@7/0")

    def test_an_unknown_section_is_an_error_not_the_first_cell(self):
        with pytest.raises(ValueError, match="Unknown section type 'blasst'"):
            parse_arrangement("4:verse 2:blasst")
        # Every real section still parses.
        for sec in SECTION_PREFERENCES:
            assert parse_arrangement(f"2:{sec}")[0][1] == sec

    @pytest.mark.parametrize("args,needle", [
        (["--tempo", "0"], "Tempo must be above 0"),
        (["--time-sig", "4/0"], "Unsupported time signature"),
        (["--bars", "0"], "Bars must be at least 1"),
        (["--humanize", "5"], "--humanize must be between"),
        (["--swing", "2"], "--swing must be between"),
        (["--vary", "3"], "--vary must be between"),
        (["--variations", "0"], "--variations must be at least 1"),
        (["--fill-every", "-1"], "--fill-every must be"),
        (["-a", "4:foo"], "Unknown section type"),
        (["--kit", "nope"], "Kit mapping not found"),
    ])
    def test_cli_reports_bad_input_without_a_traceback(self, args, needle, tmp_path):
        import subprocess, sys
        run = subprocess.run(
            [sys.executable, "drumgen.py", "--style", "screamo", "--bars", "2",
             "-o", str(tmp_path / "x.mid"), *args],
            capture_output=True, text=True, cwd=os.path.dirname(os.path.abspath(__file__)),
        )
        assert run.returncode != 0
        assert "Traceback" not in run.stderr, run.stderr
        assert needle in run.stderr, run.stderr

    def test_cli_unknown_cell_message_is_not_a_repr(self, tmp_path):
        import subprocess, sys
        run = subprocess.run(
            [sys.executable, "drumgen.py", "--cell", "nope", "-o", str(tmp_path / "x.mid")],
            capture_output=True, text=True, cwd=os.path.dirname(os.path.abspath(__file__)),
        )
        assert run.returncode == 1
        assert "\\n" not in run.stderr, "KeyError repr leaked a literal backslash-n"
        assert "Traceback" not in run.stderr


# ── Platform paths ────────────────────────────────────────────────────────────

class TestPlatformPaths:
    def test_native_linux_is_not_wsl_just_because_mnt_c_exists(self, monkeypatch):
        import platform_paths
        calls = []
        monkeypatch.setattr(platform_paths.subprocess, "run", lambda *a, **k: calls.append(a))
        monkeypatch.setattr(platform_paths, "is_wsl", lambda: False)
        monkeypatch.setattr(platform_paths.sys, "platform", "linux")
        assert platform_paths.default_output_dir() == str(platform_paths.REPO_OUTPUT)
        assert calls == [], "must not spawn cmd.exe off WSL"

    def test_wsl_is_detected_from_the_kernel_not_a_directory(self, monkeypatch, tmp_path):
        import platform_paths
        monkeypatch.setattr(platform_paths.sys, "platform", "linux")
        fake = tmp_path / "version"
        monkeypatch.setattr(platform_paths, "Path", lambda p: fake)
        fake.write_text("Linux version 5.15.0-microsoft-standard-WSL2")
        assert platform_paths.is_wsl()
        fake.write_text("Linux version 6.1.0-generic")
        assert not platform_paths.is_wsl()

    @pytest.mark.parametrize("platform,wsl,want", [
        ("linux", False, "xdg-open"), ("darwin", False, "open"), ("linux", True, "explorer.exe"),
    ])
    def test_open_folder_uses_the_platforms_launcher(self, monkeypatch, platform, wsl, want):
        import platform_paths
        launched = []
        monkeypatch.setattr(platform_paths.sys, "platform", platform)
        monkeypatch.setattr(platform_paths, "is_wsl", lambda: wsl)
        monkeypatch.setattr(platform_paths.subprocess, "Popen", lambda cmd, **k: launched.append(cmd))
        monkeypatch.setattr(platform_paths.subprocess, "run",
                            lambda *a, **k: type("R", (), {"returncode": 1, "stdout": ""})())
        cmd = platform_paths.open_folder("/home/x/out")
        assert cmd[0] == want
        assert launched == [cmd]

    def test_open_folder_without_a_launcher_does_not_crash(self, monkeypatch):
        import platform_paths
        monkeypatch.setattr(platform_paths.sys, "platform", "linux")
        monkeypatch.setattr(platform_paths, "is_wsl", lambda: False)
        def boom(*a, **k):
            raise FileNotFoundError("xdg-open")
        monkeypatch.setattr(platform_paths.subprocess, "Popen", boom)
        assert platform_paths.open_folder("/tmp") is None


class TestReportedCell:
    def test_assemble_reports_the_cell_that_played(self):
        r = assemble(style="faraquet", bars=2, tempo=140, time_sig="7/8", humanize=0.0, seed=1)
        assert r["cell_name"] in CELLS
        assert tuple(CELLS[r["cell_name"]]["time_sig"]) == (7, 8), \
            "a 7/8 request must report a 7/8 cell, not the style's first pool cell"

    def test_an_explicit_cell_is_reported_as_itself(self):
        r = assemble(cell_name="blast_traditional", bars=2, tempo=180, humanize=0.0, seed=1)
        assert r["cell_name"] == "blast_traditional"

    def test_every_fill_is_one_bar(self):
        # assemble() indexes a fill as (bar_idx % num_bars) + 1, which is only
        # right for one-bar fills. This keeps the ceiling honest.
        multi = [n for n, c in BUILTIN_CELLS.items() if c.get("role") == "fill" and c["num_bars"] != 1]
        assert multi == []


class TestSectionDriftKeys:
    def test_every_drift_key_is_a_reachable_section(self):
        from humanizer import _SECTION_DRIFT, _SECTION_TYPE_TAGS
        reachable = set(SECTION_PREFERENCES) | {sec for sec, _ in _SECTION_TYPE_TAGS}
        assert sorted(set(_SECTION_DRIFT) - reachable) == []


# ── Section loans and true labels (docs/label-and-style-review.md) ──────────

METERS = [(4, 4), (3, 4), (5, 4), (6, 4), (7, 8), (6, 8)]


def _section_picks(style, section, seeds=20):
    """Every (meter, cell) that the style plays in the section as the plugin
    picks it: built-in cells only (mined ones differ per machine), generative."""
    import random
    pool = [c for c in get_pool(style) if c.get("source") != "imported"]
    for meter in METERS:
        for seed in range(seeds):
            yield meter, get_section_loan(style, section, meter) or get_cell_for_section(
                pool, section, requested_time_sig=meter, rng=random.Random(seed),
                prefer_generative=True)


def _hits_per_quarter(cell, instrument=None):
    """Hits per quarter note, on average. Without an instrument, a soft hit
    counts as a part of a loud one, so the number says how busy the cell is."""
    weight = {"ghost": 0.25, "soft": 0.5, "normal": 0.8, "accent": 1.0}
    if cell.get("type") == "probability":
        hits = [(inst, p, v) for _, _, _, inst, p, v, _ in _normalize_grid(cell)]
    else:
        hits = [(h[-2], 1, h[-1]) for h in cell["hits"]]
    num, den = cell["time_sig"]
    quarters = cell["num_bars"] * num * 4 / den
    if instrument:
        return sum(p for inst, p, _ in hits if inst == instrument) / quarters
    return sum(p * weight[v] for _, p, v in hits) / quarters


class TestSectionLoans:
    def test_every_loan_names_a_builtin_cell_that_fits(self):
        for style, loans in SECTION_LOANS.items():
            assert style in STYLE_POOLS
            for section, names in loans.items():
                wanted = {"blast"} if section == "blast" else set(SECTION_PREFERENCES[section])
                for name in names:
                    assert CELLS[name].get("source") != "imported"
                    assert wanted & set(CELLS[name]["tags"]), f"{style}/{section}: {name}"

    def test_a_loan_follows_the_meter(self):
        played = {meter: get_section_loan("lord_snow", "intro", meter)["name"][-3:]
                  for meter in METERS}
        assert played == {(4, 4): "4_4", (3, 4): "3_4", (6, 8): "3_4",
                          (5, 4): "4_4", (6, 4): "4_4", (7, 8): "4_4"}

    def test_a_song_plays_the_loan(self):
        result = assemble_arrangement("raein", "2:blast", tempo=150, seed=1, humanize=0.0)
        kicks = [e for e in result["events"] if e[1] == "kick"]
        assert "daitro_blast_release" not in STYLE_POOLS["raein"]
        assert len(kicks) >= 1.5 * 8, "raein has no blast of its own"

    def test_a_lord_snow_chorus_is_never_the_verse(self):
        """Both could be lord_snow_static_wall, so a song stayed on one groove.
        Cut to fewer beats, the chorus still has a snare in every bar."""
        verses = {cell["name"] for _, cell in _section_picks("lord_snow", "verse")}
        choruses = {cell["name"] for _, cell in _section_picks("lord_snow", "chorus")}
        assert choruses == {"lord_snow_crash_drive_4_4"} and not choruses & verses
        for num, den in METERS:
            bar = num * 4 * DEFAULT_PPQ // den
            events = assemble_arrangement("lord_snow", f"4:chorus@{num}/{den}", tempo=168, seed=3,
                                          humanize=0.0, generative=True)["events"]
            assert {e[0] // bar for e in events if e[1] == "snare"} == {0, 1, 2, 3}, (num, den)

    @pytest.mark.parametrize("band, quiet, heavy, breakdown", [
        ("lord_snow", "lord_snow_slow_six", "lord_snow_crash_drive_4_4",
         "emoviolence_angular_breakdown"),
        ("kidcrash", "kidcrash_slow_six", "kidcrash_crash_wash", "posthardcore_halftime_breakdown"),
    ])
    def test_the_three_parts_to_jam_on(self, band, quiet, heavy, breakdown):
        """The pads of BITWIG.md section 3: each part is one groove, whatever the seed."""
        for section, want in [("atmospheric", quiet), ("chorus", heavy), ("breakdown", breakdown)]:
            played = {cell["name"] for meter, cell in _section_picks(band, section)
                      if meter in ((4, 4), (3, 4))}
            if section == "atmospheric":
                assert played == {f"{want}_4_4", f"{want}_3_4"}
            else:
                assert played == {want}

    def test_quiet_sections_play_a_cell_that_fits_in_every_meter(self):
        """In 4/4, 59 of 120 pairs of style and quiet section had no fitting
        cell and played a normal groove."""
        bad = {(style, section, meter, cell["name"])
               for style in STYLE_POOLS for section in ("intro", "build", "atmospheric", "outro")
               for meter, cell in _section_picks(style, section)
               if not set(SECTION_PREFERENCES[section]) & set(cell["tags"])}
        # A native 7/8 groove beats a 4/4 build cut to 7/8.
        assert bad == {("zona", "build", (7, 8), "zona_comp_7_8")}

    def test_an_opening_or_ending_is_not_as_busy_as_a_groove(self):
        """A tag is not a promise: kidcrash opened on kidcrash_tumble, which is
        tagged sparse and plays 3 loud hits per quarter note."""
        bad = {(style, section, meter, cell["name"])
               for style in STYLE_POOLS for section in ("intro", "atmospheric", "outro")
               for meter, cell in _section_picks(style, section) if _hits_per_quarter(cell) > 2.5}
        assert bad == set()

    def test_a_cell_that_blasts_by_tag_blasts_by_note(self):
        """The plugin says BLAST when the cell has the tag, so the tag has to be
        true for every cell that can win. The basic blast has 2 of each."""
        for style in STYLE_POOLS:
            for meter, cell in _section_picks(style, "blast"):
                if "blast" in cell["tags"]:
                    for drum in ("kick", "snare"):
                        assert _hits_per_quarter(cell, drum) >= 1.5, (style, meter, cell["name"])


class TestSlowSix:
    @pytest.mark.parametrize("band", ["lord_snow", "kidcrash"])
    @pytest.mark.parametrize("meter", [4, 3])
    def test_the_six_beat_cycle_runs_over_the_bar_line(self, band, meter):
        """A snare three beats after each kick, a kick three beats after each
        snare, on every pass, in both meters."""
        cell = CELLS[f"{band}_slow_six_{meter}_4"]
        spine = sorted(((e[0] - 1) * meter + e[1] - 1, e[3]) for e in cell["grid"]
                       if e[3] in ("kick", "snare") and e[4] >= 0.95)
        beats = meter * cell["num_bars"]
        assert spine == [(b, "snare" if b % 6 else "kick") for b in range(0, beats, 3)]

    @pytest.mark.parametrize("band", ["lord_snow", "kidcrash"])
    @pytest.mark.parametrize("meter", ["4/4", "3/4", "6/8"])
    def test_a_short_intro_still_has_a_snare(self, band, meter):
        """In 3/4 the 4/4 cell lost beat 4, so a 2-bar intro had no snare."""
        with_snare = 0
        for seed in range(20):
            events = assemble_arrangement(band, f"2:intro@{meter}", tempo=168, seed=seed,
                                          humanize=0.0)["events"]
            with_snare += any(e[1] == "snare" for e in events)
        assert with_snare >= 17

    @pytest.mark.parametrize("band", ["lord_snow", "kidcrash"])
    @pytest.mark.parametrize("bars, meter, whole", [(12, 4, True), (8, 4, False),
                                                    (12, 3, True), (8, 3, True)])
    def test_twelve_bars_loop_without_a_limp(self, band, bars, meter, whole):
        """BITWIG.md tells you to loop the quiet part over 12 bars: the cycle
        is six beats, and 8 bars of 4/4 cut it at the loop point."""
        beats = bars * meter
        for seed in range(10):
            events = assemble_arrangement(band, f"{bars}:atmospheric@{meter}/4", tempo=168,
                                          seed=seed, humanize=0.0, generative=True)["events"]
            snares = [e[0] // DEFAULT_PPQ for e in events if e[1] == "snare"]
            gaps = {(b - a) % beats % 6 for a, b in zip(snares, snares[1:] + snares[:1])}
            assert (gaps == {0}) == whole


class TestVerse:
    def test_a_verse_blasts_only_where_blasting_is_the_groove(self):
        """zona had no verse tag at all, so one verse in five was a bomb blast."""
        blasting = {style for style in STYLE_POOLS
                    for _, cell in _section_picks(style, "verse") if "blast" in cell["tags"]}
        assert blasting == {"black_metal", "blast", "deafheaven", "liturgy"}


class TestBlastFeel:
    """Blasts sounded like a machine: a quarter of the strokes at exactly 127,
    and the snare on the grid (styles/drumgen-style-dna.md wants it late)."""

    @staticmethod
    def _feel(style):
        """Loudest kick or snare, and how late the snare is against the kick, in
        ms, for a blast section at 40% humanize over 10 seeds."""
        tempo, ticks = 168, {"kick": [], "snare": []}
        loudest = 0
        for seed in range(10):
            result = assemble_arrangement(style, "8:blast", tempo=tempo, humanize=0.4, seed=seed,
                                          generative=True)
            for tick, instrument, velocity in result["events"]:
                if instrument in ticks:
                    ticks[instrument].append((tick + 60) % 120 - 60)
                    loudest = max(loudest, velocity)
        mean = {inst: sum(offs) / len(offs) for inst, offs in ticks.items()}
        return loudest, (mean["snare"] - mean["kick"]) * 60000 / tempo / DEFAULT_PPQ

    def test_a_blast_breathes_and_its_snare_is_late(self):
        loudest, late_ms = self._feel("screamo")
        assert loudest < 127
        assert 2 < late_ms < 5

    def test_a_burst_beat_stays_a_burst(self):
        """Its flam (0.02 beats, 7 ms here) is in the cell, and the late snare
        adds to it. The style guide (1B) allows 5 to 15 ms."""
        loudest, late_ms = self._feel("liturgy")
        assert loudest < 127
        assert 8 < late_ms < 15

    @pytest.mark.parametrize("cell, loose", [
        ("blast_traditional", True), ("euclid_blackmetal_pulse_4_4", True),
        ("liturgy_burst_beat", True), ("fill_blast_stutter_4_4", False), ("motorik_build", False),
    ])
    def test_only_a_blast_groove_gets_the_loose_timing(self, cell, loose, monkeypatch):
        seen = []
        real = Humanizer.humanize_timing

        def spy(self, *args, blast=False, **kwargs):
            seen.append(blast)
            return real(self, *args, blast=blast, **kwargs)

        monkeypatch.setattr(Humanizer, "humanize_timing", spy)
        assemble(cell_name=cell, bars=2, seed=1)
        assert any(seen) == loose


# ── GUI pattern preview (pattern_text.py) ────────────────────────────────────

class TestPatternPreview:
    """The Streamlit preview drew four columns per beat in every meter, so a
    7/8 bar showed 28 '1 e + a' columns of 32nds, and it bucketed every bar by
    the FIRST section's meter, so mixed-meter arrangements landed in the wrong
    bars. One column per sixteenth now, bars from the real meter map."""

    def test_four_four_layout(self):
        from pattern_text import build_pattern_preview
        ts = [{"bar_start": 1, "bar_end": 1, "numerator": 4, "denominator": 4}]
        out = build_pattern_preview([(0, "kick", 110), (480, "snare", 80)], ts).splitlines()
        assert out[0].split(":", 1)[1].split() == "1 e + a 2 e + a 3 e + a 4 e + a".split()
        assert out[1].split()[1] == "X"           # kick on 1, accent
        assert out[2].split()[5] == "x"           # snare on 2, normal

    def test_seven_eight_has_one_column_per_sixteenth(self):
        from pattern_text import build_pattern_preview
        ts = [{"bar_start": 1, "bar_end": 1, "numerator": 7, "denominator": 8}]
        out = build_pattern_preview([(0, "kick", 110), (120, "snare_ghost", 30)], ts).splitlines()
        labels = out[0].split(":", 1)[1].split()
        assert labels == "1 + 2 + 3 + 4 + 5 + 6 + 7 +".split()
        ghost = out[2].split()[1:]
        assert ghost[1] == "o", "tick 120 is the second sixteenth of beat 1"

    def test_mixed_meter_bars_land_in_their_own_bar(self):
        from pattern_text import build_pattern_preview
        r = assemble_arrangement("faraquet", "1:verse@4/4 1:verse@7/8", tempo=140,
                                 humanize=0.0, seed=1)
        out = build_pattern_preview(r["events"], r["time_signatures"])
        assert "Bar 1:" in out and "Bar 2 (7/8):" in out
        bar2 = out.split("Bar 2 (7/8):", 1)[1].split("\n")[0].split()
        assert len(bar2) == 14

    def test_empty(self):
        from pattern_text import build_pattern_preview
        ts = [{"bar_start": 1, "bar_end": 1, "numerator": 4, "denominator": 4}]
        assert build_pattern_preview([], ts) == "No events to display."


# ── Auto-tagging learns section function (the corpus-stage blocker) ─────────

class TestAutoTagFunction:
    """auto_tag_cell emitted only density/blast/halftime/fill tags, so no
    imported cell could ever score for an intro, build, atmospheric or outro
    section. The thresholds are pinned to the authored library: an authored
    build reads as a build, an authored groove does not."""

    @staticmethod
    def _as_imported(name):
        from assembler import _normalize_hits
        c = CELLS[name]
        return {"name": name, "hits": [list(h) for h in _normalize_hits(c)],
                "time_sig": c["time_sig"], "num_bars": c["num_bars"], "role": "groove"}

    @pytest.mark.parametrize("name", ["daitro_quiet_build", "deafheaven_build_to_blast",
                                      "city_of_caterpillar_build", "transition_cymbal_swell",
                                      "motorik_build"])
    def test_authored_builds_read_as_builds(self, name):
        from midi_reader import auto_tag_cell
        tags = auto_tag_cell(self._as_imported(name))["tags"]
        assert "build" in tags and "crescendo" in tags

    @pytest.mark.parametrize("name", ["faraquet_7_8", "postpunk_busy", "atdi_relationship_groove",
                                      "kidcrash_crash_wash", "raein_octopus_groove", "qanu_dancepunk",
                                      "daitro_blast_release", "liturgy_pillar_stabs",
                                      "deafheaven_shimmer_blast"])
    def test_grooves_and_releases_are_not_builds(self, name):
        from midi_reader import auto_tag_cell
        assert "build" not in auto_tag_cell(self._as_imported(name))["tags"]

    def test_authored_quiet_material_reads_as_quiet(self):
        from midi_reader import auto_tag_cell
        assert "quiet" in auto_tag_cell(self._as_imported("blackmetal_atmospheric"))["tags"]
        for loud in ("raein_melodic_drive", "postpunk_busy", "blast_traditional"):
            assert "quiet" not in auto_tag_cell(self._as_imported(loud))["tags"], loud

    def test_one_bar_cells_and_fills_are_never_builds(self):
        from midi_reader import auto_tag_cell
        cell = {"hits": [[1, b, 0.0, "kick", "accent"] for b in (1, 2, 3, 4)],
                "time_sig": (4, 4), "num_bars": 1}
        assert "build" not in auto_tag_cell(cell)["tags"]
        fill = {"hits": [[1, 1, 0.0, "tom_high", "soft"], [2, 1, 0.0, "tom_low", "accent"],
                         [2, 2, 0.0, "tom_floor", "accent"], [2, 3, 0.0, "tom_floor", "accent"]],
                "time_sig": (4, 4), "num_bars": 2, "role": "groove"}
        tags = auto_tag_cell(fill)["tags"]
        assert "fill" in tags and "build" not in tags

    def test_a_rendered_build_survives_the_midi_round_trip(self, tmp_path):
        # The real import path: .mid file -> midi_to_cell -> auto_tag_cell.
        from midi_reader import midi_to_cell, auto_tag_cell
        r = assemble(cell_name="daitro_quiet_build", bars=8, tempo=120, humanize=0.0, seed=1)
        mid = str(tmp_path / "build.mid")
        write_midi(r["events"], 120, r["time_signatures"], "ugritone", mid)
        cell = auto_tag_cell(midi_to_cell(mid, kit_name="ugritone"))
        assert "build" in cell["tags"], cell["tags"]


class TestTagToPools:
    """TAG_TO_POOLS is how an imported cell joins style pools. Nine pools
    (zona among them) had no route at all, so an imported cell could never
    play in them however it was tagged."""

    def test_every_style_pool_is_reachable_by_some_tag(self):
        from cell_library import TAG_TO_POOLS
        reachable = {p for pools in TAG_TO_POOLS.values() for p in pools}
        assert sorted(set(STYLE_POOLS) - reachable) == []

    def test_every_route_names_a_real_pool(self):
        from cell_library import TAG_TO_POOLS
        bad = {t: p for t, pools in TAG_TO_POOLS.items() for p in pools if p not in STYLE_POOLS}
        assert bad == {}

    def test_an_imported_zona_cell_joins_the_zona_pool(self, monkeypatch):
        import copy
        import cell_library
        fake = {"name": "imported_zona_test", "tags": ["imported", "zona", "quiet"],
                "time_sig": (4, 4), "num_bars": 1, "humanize": 0.4, "role": "groove",
                "hits": [(1, 1, 0.0, "kick", "soft")], "source": "imported"}
        cells = dict(cell_library.CELLS, imported_zona_test=fake)
        pools = copy.deepcopy(cell_library.STYLE_POOLS)
        monkeypatch.setattr(cell_library, "CELLS", cells)
        monkeypatch.setattr(cell_library, "STYLE_POOLS", pools)
        cell_library._integrate_user_cells_into_pools()
        assert "imported_zona_test" in pools["zona"]
        assert fake["_pools"] == ["zona"]


# ── Generated song forms ──────────────────────────────────────────────────────

def _plugin_valid_arrangement(arr):
    """params.rs valid_arrangement, transcribed: what the plugin will play."""
    total, any_ = 0, False
    for token in arr.split():
        if ":" not in token:
            return False
        bars, rest = token.split(":", 1)
        if not bars.isdigit() or not 1 <= int(bars) <= 32:
            return False
        if "@" in rest:
            rest, ts = rest.split("@", 1)
            n, _, d = ts.partition("/")
            if not (n.isdigit() and 1 <= int(n) <= 15 and d in ("4", "8")):
                return False
        if rest.lower() not in SECTION_PREFERENCES:
            return False
        total += int(bars)
        any_ = True
    return any_ and total <= 64


class TestGeneratedForms:
    """arrangement_gen: shape + form seed -> an arrangement string. The rules
    are the ones docs/generated-arrangements.md promises."""

    SEEDS = range(2000)
    STYLES = ["fugazi", "posthardcore", "zona", "kidcrash", "screamo", "blast"]

    @staticmethod
    def _sections(shape, seed, style="fugazi", meter_auto=True):
        import arrangement_gen as ag
        return ag.generate_sections(shape, seed, ag.style_meters(style), meter_auto=meter_auto)

    def test_splitmix64_is_the_reference_stream(self):
        # Vigna's SplitMix64 seeded with 0: the Rust port must draw these too.
        from arrangement_gen import Dice
        d = Dice(0, 0)
        assert [d.draw() for _ in range(3)] == [
            0xE220A8397B1DCDAF, 0x6E789E6AA1B965F4, 0x06C45D188009454F]

    def test_every_form_is_playable_by_both_engines(self):
        import arrangement_gen as ag
        for shape in ag.FORMS:
            for style in self.STYLES:
                for seed in self.SEEDS:
                    arr = ag.generate_form(shape, seed, style=style)
                    assert _plugin_valid_arrangement(arr), (shape, style, seed, arr)
                    parse_arrangement(arr)  # the Python engine accepts it too

    def test_length_stays_in_range(self):
        import arrangement_gen as ag
        for shape in ag.FORMS:
            for seed in self.SEEDS:
                total = sum(b for b, _, _ in self._sections(shape, seed))
                assert ag.MIN_BARS <= total <= ag.MAX_BARS, (shape, seed, total)

    def test_fills_only_lead_into_intense_sections(self):
        import arrangement_gen as ag
        for shape in ag.FORMS:
            for seed in self.SEEDS:
                secs = [s for _, s, _ in self._sections(shape, seed)]
                for i, s in enumerate(secs):
                    if s == "fill":
                        assert i + 1 < len(secs) and secs[i + 1] in ag.INTENSE, (shape, seed, secs)

    def test_silence_is_a_spice(self):
        import arrangement_gen as ag
        for shape, form in ag.FORMS.items():
            for seed in self.SEEDS:
                secs = self._sections(shape, seed)
                names = [s for _, s, _ in secs]
                assert names[0] != "silence" and names[-1] != "silence", (shape, seed)
                assert names.count("silence") <= form["max_silences"], (shape, seed)
                assert all(b == 1 for b, s, _ in secs if s == "silence")
                assert all(not (a == b == "silence") for a, b in zip(names, names[1:]))

    def test_no_section_repeats_itself_back_to_back(self):
        import arrangement_gen as ag
        for shape in ag.FORMS:
            for seed in self.SEEDS:
                secs = [(s, ts) for _, s, ts in self._sections(shape, seed)]
                for a, b in zip(secs, secs[1:]):
                    assert a != b or a[0] in ("fill", "silence"), (shape, seed, secs)

    def test_odd_lengths_only_where_the_records_use_them(self):
        import arrangement_gen as ag
        for shape in ag.FORMS:
            if shape in ("maze", "stop_go"):
                continue
            for seed in self.SEEDS:
                odd = [(b, s) for b, s, _ in self._sections(shape, seed) if b % 2 and b != 1]
                assert odd == [], (shape, seed, odd)

    def test_meter_turns_honour_the_meter_promise(self):
        import arrangement_gen as ag
        for style in self.STYLES:
            own = set(ag.style_meters(style))
            for shape, form in ag.FORMS.items():
                for seed in self.SEEDS:
                    turned = [(s, ts) for _, s, ts in self._sections(shape, seed, style) if ts]
                    assert len(turned) <= form["turns"], (shape, seed, turned)
                    for sec, ts in turned:
                        assert sec in ag.TURNABLE and ts in own and ts != (4, 4), (style, shape, seed)

    def test_a_four_four_only_style_never_turns(self):
        import arrangement_gen as ag
        assert ag.style_meters("kidcrash") == [(4, 4)]
        for seed in self.SEEDS:
            assert "@" not in ag.generate_form("maze", seed, style="kidcrash")

    def test_a_forced_meter_holds_the_whole_form(self):
        import arrangement_gen as ag
        for seed in self.SEEDS:
            assert "@" not in ag.generate_form("maze", seed, style="fugazi", meter_auto=False)

    def test_the_turns_happen_somewhere(self):
        import arrangement_gen as ag
        forms = [ag.generate_form(s, seed, style="fugazi") for s in ("arc", "maze") for seed in range(200)]
        assert sum("@" in f for f in forms) > 100

    def test_structure_does_not_depend_on_the_style(self):
        """'ARC 42' is the same skeleton everywhere; only the turns differ."""
        import arrangement_gen as ag
        strip = lambda secs: [(b, s) for b, s, _ in secs]
        for shape in ag.FORMS:
            for seed in range(300):
                shapes = {tuple(strip(self._sections(shape, seed, st))) for st in self.STYLES}
                assert len(shapes) == 1, (shape, seed)

    def test_same_seed_same_form_and_seeds_differ(self):
        import arrangement_gen as ag
        for shape in ag.FORMS:
            forms = [ag.generate_form(shape, seed, style="fugazi") for seed in range(200)]
            assert forms == [ag.generate_form(shape, seed, style="fugazi") for seed in range(200)]
            assert len(set(forms)) >= 40, (shape, len(set(forms)))

    def test_shapes_keep_their_character(self):
        for seed in range(500):
            names = lambda shape: [s for _, s, _ in self._sections(shape, seed)]
            arc = names("arc")
            assert "build" in arc and arc.index("build") < max(
                i for i, s in enumerate(arc) if s in ("blast", "drive"))
            assert "blast" not in names("slow_burn") and "chorus" not in names("slow_burn")
            assert names("quiet_loud")[0] == "atmospheric" and "blast" in names("quiet_loud")
            vc = names("verse_chorus")
            assert vc.count("verse") == 2 and vc.count("chorus") >= 2
            assert "breakdown" in names("stop_go")
            assert len([s for s in names("maze") if s not in ("fill", "silence")]) >= 5

    def test_unknown_shape_and_bad_seed_are_rejected(self):
        import arrangement_gen as ag
        with pytest.raises(ValueError, match="Unknown form"):
            ag.generate_form("sonata", 1)
        with pytest.raises(ValueError, match="Form seed"):
            ag.generate_form("arc", -1)

    def test_form_name_fits_a_songs_txt_name(self):
        import arrangement_gen as ag
        for shape in ag.FORMS:
            assert len(ag.form_name(shape, ag.FORM_SEED_MAX)) <= 10
            assert len(ag.FORMS[shape]["label"]) <= 10

    def test_cli_plays_the_form_and_prints_it(self, tmp_path):
        import subprocess, sys
        import arrangement_gen as ag
        out = tmp_path / "f.mid"
        run = subprocess.run(
            [sys.executable, "drumgen.py", "--style", "fugazi", "--form", "maze",
             "--form-seed", "2", "--seed", "1", "-o", str(out)],
            capture_output=True, text=True, cwd=os.path.dirname(os.path.abspath(__file__)),
        )
        assert run.returncode == 0, run.stderr
        form = ag.generate_form("maze", 2, style="fugazi")
        assert f"MAZE 2 | {form}" in run.stdout
        total = sum(int(t.split(":")[0]) for t in form.split())
        assert f"Bars: {total}" in run.stdout
        assert out.exists()

    @pytest.mark.parametrize("args,needle", [
        (["--form", "arc", "-a", "4:verse"], "--form and --arrangement"),
        (["--form-seed", "3"], "--form-seed needs --form"),
        (["--form", "arc", "--form-seed", "10000"], "--form-seed must be between"),
        (["--form", "arc", "--toms", "blast_traditional"], "cannot be used with --arrangement or --form"),
    ])
    def test_cli_form_misuse(self, args, needle, tmp_path):
        import subprocess, sys
        run = subprocess.run(
            [sys.executable, "drumgen.py", "--style", "fugazi", "-o", str(tmp_path / "x.mid"), *args],
            capture_output=True, text=True, cwd=os.path.dirname(os.path.abspath(__file__)),
        )
        assert run.returncode != 0
        assert needle in run.stderr, run.stderr
