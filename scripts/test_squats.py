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


if __name__ == "__main__":
    unittest.main()
