"""Run: python3 scripts/test_squats.py"""
import contextlib
import io
import json
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import squats


class SquatsTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.local = Path(folder.name)
        (self.local / "squat/frames").mkdir(parents=True)
        (self.local / "squat/frames/1.jpg").write_bytes(b"x")
        self.session = {"id": "a", "recorded_at": "2026-01-02T18:00:00-06:00", "clip": "c", "weight_lb": 100,
                        "weight_status": "Confirmed", "reps": 1, "verdict": "Steady", "fix": "Private cue"}
        self.save("sessions", [self.session])
        self.save("reps", [{"session": "a", "rep": 1, "down_s": 1.5, "frames": "frames/1.jpg"}])
        self.save("plan", [{"step": 1, "title": "t", "detail": "d"}])
        patcher = mock.patch.object(squats, "LOCAL", self.local)
        patcher.start()
        self.addCleanup(patcher.stop)

    def save(self, name, rows):
        (self.local / f"squat/{name}.json").write_text(json.dumps({"rows": rows}))

    def run_quiet(self, call, *args):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            call(*args)
        return out.getvalue()

    def test_build_writes_the_dashboard_file_and_log(self):
        self.run_quiet(squats.build)
        file = json.loads((self.local / "squat-sessions.json").read_text())
        self.assertEqual(file["sessions"][0]["rep_data"][0]["down_s"], 1.5)
        self.assertIn("Steady", (self.local / "squat/squat-log.md").read_text())

    def test_a_bad_review_leaves_the_dashboard_file_alone(self):
        self.run_quiet(squats.build)
        before = (self.local / "squat-sessions.json").read_text()
        for name, rows in [("sessions", []), ("sessions", [self.session | {"reps": 2}]), ("reps", [])]:
            good = (self.local / f"squat/{name}.json").read_text()
            self.save(name, rows)
            with self.assertRaises(SystemExit):
                squats.build()
            (self.local / f"squat/{name}.json").write_text(good)
        self.assertEqual(before, (self.local / "squat-sessions.json").read_text())

    def test_a_session_without_a_video_can_be_logged_and_reviewed_later(self):
        logged = {"id": "b", "recorded_at": "2026-01-04T18:00:00-06:00", "clip": "", "weight_lb": 110,
                  "weight_status": "Confirmed", "reps": 8, "verdict": "Private note"}
        self.save("sessions", [self.session, logged])
        self.run_quiet(squats.build)
        row = json.loads((self.local / "squat-sessions.json").read_text())["sessions"][1]
        self.assertEqual((row["clip"], row["reps"], row["rep_data"]), ("", 8, []))
        log = (self.local / "squat/squat-log.md").read_text()
        self.assertIn("| 2026-01-04 | No video | 110 lb (confirmed) | – | 8 | – | – | – |", log)
        self.assertNotIn("None", log)
        summary = self.run_quiet(squats.summary)
        self.assertIn("| 2026-01-04 | 110 lb | 8 | No video |", summary)
        self.assertNotIn("Private note", summary)

        for bad in ({"reps": "8"}, {"reps": 0}, {"weight_lb": None}, {"weight_lb": 0}, {"clip": "v"}):
            self.save("sessions", [self.session, logged | bad])
            with self.assertRaises(SystemExit):
                squats.build()

        self.save("sessions", [self.session, logged | {"clip": "v", "reps": 1}])
        self.save("reps", [{"session": i, "rep": 1, "down_s": 1.5, "frames": "frames/1.jpg"} for i in "ab"])
        self.run_quiet(squats.build)
        self.assertEqual(len(json.loads((self.local / "squat-sessions.json").read_text())["sessions"][1]["rep_data"]), 1)
        self.save("sessions", [self.session, logged | {"reps": 1}])
        with self.assertRaises(SystemExit):
            squats.build()

    def test_summary_holds_only_date_weight_reps_and_verdict(self):
        text = self.run_quiet(squats.summary)
        self.assertIn("| 2026-01-02 | 100 lb | 1 | Steady |", text)
        self.assertNotIn("Private cue", text)

    def test_fetch_saves_new_videos_and_never_overwrites(self):
        address = "https://cvws.icloud-content.com/x"
        with mock.patch.object(squats, "videos", return_value=[("a.MOV", 3, address)]), \
                mock.patch("urllib.request.urlopen", side_effect=lambda *a, **k: io.BytesIO(b"abc")) as opened:
            self.run_quiet(squats.fetch, "link")
            self.run_quiet(squats.fetch, "link")
            self.assertEqual(opened.call_count, 1)
        video = self.local / "squat/videos/a.MOV"
        self.assertEqual(video.read_bytes(), b"abc")
        for listing in [("a.MOV", 4, address), ("b.MOV", 9, address), ("../b.MOV", 3, address), ("b.MOV", 3, "https://example.com/x")]:
            with mock.patch.object(squats, "videos", return_value=[listing]), \
                    mock.patch("urllib.request.urlopen", side_effect=lambda *a, **k: io.BytesIO(b"abc")), \
                    contextlib.suppress(SystemExit):
                self.run_quiet(squats.fetch, "link")
        self.assertEqual([p.name for p in video.parent.iterdir()], ["a.MOV"])
        self.assertEqual(video.read_bytes(), b"abc")

    def pull_ups(self, reps=3):
        folder = self.local / "pull-up"
        (folder / "frames").mkdir(parents=True, exist_ok=True)
        (folder / "frames/1.jpg").write_bytes(b"x")
        session = {"id": "p", "recorded_at": "2026-01-03T09:00:00-06:00", "clip": "c", "reps": 3, "set_s": 9, "avg_up_s": 1.0,
                   "avg_down_s": 2.0, "avg_elbow_bottom_deg": 160.0, "verdict": "Even", "fix": "Slower", "good": "Not for the file"}
        rows = [{"session": "p", "rep": n, "up_s": float(n), "down_s": n * 2.0, "frames": "frames/1.jpg"} for n in range(1, reps + 1)]
        for name, value in [("sessions", [session]), ("reps", rows), ("plan", [])]:
            (folder / f"{name}.json").write_text(json.dumps({"rows": value}))

    def test_build_pull_ups_writes_only_what_the_panel_needs(self):
        self.pull_ups()
        self.run_quiet(squats.build_pull_ups)
        file = json.loads((self.local / "pull-up-sessions.json").read_text())
        self.assertEqual(file["schema"], "pull-up-sessions/1")
        self.assertEqual(set(file["sessions"][0]), set(squats.PULL_UP_FIELDS))
        # Three reps: the middle one counts in the second half.
        self.assertIn("| 1.0 / 2.5 s | 2.0 / 5.0 s |", (self.local / "pull-up/pull-up-log.md").read_text())
        self.assertFalse((self.local / "squat-sessions.json").exists())

    def dashboard(self, name):
        return json.loads((self.local / f"{name}-sessions.json").read_text())["sessions"]

    def test_log_puts_each_exercise_in_its_own_place(self):
        self.pull_ups()
        self.run_quiet(squats.log_set, "Squats", 205.0, 5, "2026-01-05 18:00", "Felt easy")
        self.run_quiet(squats.log_set, "back squat", 205.0, 4, "2026-01-05 18:05")
        self.run_quiet(squats.log_set, "pull-ups", 25.0, 8, "2026-01-05 18:10", "Hard")
        self.run_quiet(squats.log_set, "DL", 227.5, 5, "2026-01-05 18:20")
        self.run_quiet(squats.log_set, "deadlifts", 225.0, 5, "2026-01-05 18:25")
        self.assertEqual([(s["id"], s["weight_lb"]) for s in self.dashboard("squat")], [("a", 100), ("2026-01-05", 205), ("2026-01-05-set2", 205)])
        self.assertEqual(self.dashboard("pull-up")[-1]["verdict"], "25 lb added. Hard")
        self.assertIn("| No video | 8 | – s |", (self.local / "pull-up/pull-up-log.md").read_text())
        self.assertEqual([(s["id"], s["exercise"], s["weight_lb"]) for s in self.dashboard("strength")],
                         [("2026-01-05-deadlift", "Deadlift", 227.5), ("2026-01-05-deadlift-set2", "Deadlift", 225)])
        self.assertIsNotNone(squats.datetime.fromisoformat(self.dashboard("strength")[0]["recorded_at"]).tzinfo)

    def test_log_refuses_mistakes_and_changes_nothing(self):
        self.run_quiet(squats.build)
        files = {p: p.read_text() for p in self.local.rglob("*.json")}
        for bad in [("dedlift", 225.0, 5), ("deadlift", 5.0, 225), ("deadlift", float("nan"), 5), ("deadlift", -5.0, 5), ("squat", 0.0, 5),
                    ("deadlift", 225.0, 5, "2999-01-01 10:00")]:
            with self.assertRaises(SystemExit):
                self.run_quiet(squats.log_set, *bad)
        self.assertEqual(files, {p: p.read_text() for p in self.local.rglob("*.json")})
        self.run_quiet(squats.log_set, "Face pull", 40.0, 12, None, None, True)
        self.run_quiet(squats.log_set, "face pulls", 40.0, 12)
        self.assertEqual({s["exercise"] for s in self.dashboard("strength")}, {"Face pull"})

    def test_undo_removes_only_the_last_logged_set(self):
        self.run_quiet(squats.log_set, "deadlift", 225.0, 5)
        self.run_quiet(squats.log_set, "squat", 205.0, 5, "2026-01-05 18:00")
        self.run_quiet(squats.undo)
        self.assertEqual(len(self.dashboard("strength")), 1)
        self.assertEqual([s["id"] for s in self.dashboard("squat")], ["a"])
        self.run_quiet(squats.undo)
        self.assertEqual(self.dashboard("strength"), [])
        with self.assertRaises(SystemExit):
            squats.undo()
        self.assertEqual([s["id"] for s in self.dashboard("squat")], ["a"], "a reviewed session is never undone")

    def test_fetch_uses_the_saved_link(self):
        address = "https://www.icloud.com/iclouddrive/abc#Lifts"
        self.run_quiet(squats.link, "deadlift", address)
        self.run_quiet(squats.link, "squat", address)
        with mock.patch.object(squats, "fetch") as fetch:
            squats.fetch_saved("DL")
            squats.fetch_saved("squats")
        self.assertEqual(fetch.call_args_list, [mock.call(address, "strength/deadlift"), mock.call(address, "squat")])
        for call in (lambda: squats.link("squat", "https://example.com/x"), lambda: squats.fetch_saved("pull-up")):
            with self.assertRaises(SystemExit):
                call()

    def test_build_pull_ups_rejects_a_missing_rep(self):
        self.pull_ups(reps=2)
        with self.assertRaises(SystemExit):
            squats.build_pull_ups()
        self.assertFalse((self.local / "pull-up-sessions.json").exists())


if __name__ == "__main__":
    unittest.main()
