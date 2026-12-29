#!/usr/bin/env python3
"""Strength sets and video reviews, kept in local/ (ignored by git).

  squats.py log <exercise> <lb> <reps> [--at "2026-01-31 18:05"] [--note text] [--new]
                                         save one set; 0 lb is bodyweight, --new allows a new exercise name
  squats.py undo                         remove the last set saved with log, unless it has been reviewed
  squats.py link <exercise> <link>       remember the iCloud folder that holds an exercise's videos
  squats.py fetch <exercise>             copy new videos from the remembered folder
  squats.py fetch <iCloud folder link>   copy new squat videos into local/squat/videos/
  squats.py fetch-pull-ups <link>        the same, into local/pull-up/videos/
  squats.py build                        write squat-log.md and the dashboard's squat-sessions.json
  squats.py build-pull-ups               write pull-up-log.md and the dashboard's pull-up-sessions.json
  squats.py summary                      print the only text that may be published, and only on request

A review edits sessions.json, reps.json and plan.json, then runs its build command.
A squat or pull-up session without a video has an empty "clip" and no rows in reps.json.
Every other exercise lives in strength-sessions.json, which the dashboard reads as it is.
"""
import argparse
import base64
import json
import os
import re
import shutil
import subprocess
import sys
import urllib.parse
import urllib.request
from datetime import datetime, timezone
from pathlib import Path


def main_folder():
    """The main checkout, even from a git worktree: a worktree's ignored files are deleted with it."""
    here = Path(__file__).resolve().parent.parent
    git = subprocess.run(["git", "-C", str(here), "rev-parse", "--path-format=absolute", "--git-common-dir"], capture_output=True, text=True)
    return Path(git.stdout.strip()).parent if git.returncode == 0 else here


LOCAL = main_folder() / "local"
VIDEO_TYPES = {"mov", "mp4", "m4v"}
RESOLVE = "https://ckdatabasews.icloud.com/database/1/com.apple.cloudkit/production/public/records/resolve"
CHANGES = "/database/1/com.apple.clouddocs/production/shared/changes/zone"
REP_FIELDS = ("rep", "down_s", "up_s", "pause_before_s", "lean_down_deg", "lean_bottom_deg", "lean_up_deg", "extra_lean_deg")
EXERCISES = ("squat", "pull up", "deadlift", "romanian deadlift", "bench press", "overhead press", "barbell row", "lunge", "hip thrust", "leg press")
ALIASES = {"back squat": "squat", "pullup": "pull up", "dl": "deadlift", "rdl": "romanian deadlift", "bench": "bench press",
           "ohp": "overhead press", "row": "barbell row"}
PULL_UP_FIELDS = ("id", "recorded_at", "clip", "reps", "set_s", "avg_up_s", "avg_down_s", "avg_elbow_bottom_deg", "verdict", "fix")


def write(path, text):
    """Replace a file in one step, so a failed run never leaves half a file."""
    part = path.with_name(path.name + ".part")
    part.write_text(text)
    part.replace(path)


def load(name, exercise="squat"):
    return json.loads((LOCAL / exercise / name).read_text())


def day(session):
    return datetime.fromisoformat(session["recorded_at"])


def reviewed(exercise, target, removed=None):
    """Checked sessions, oldest first, each with its reps, and the results file they replace."""
    sessions, reps = sorted(load("sessions.json", exercise)["rows"], key=day), load("reps.json", exercise)["rows"]
    ids = [s["id"] for s in sessions]
    if len(set(ids)) != len(ids):
        sys.exit("Two sessions share an id")
    if strays := {r["session"] for r in reps} - set(ids):
        sys.exit(f"reps.json has reps for unknown sessions: {sorted(strays)}")
    old = json.loads(target.read_text()) if target.exists() else {}
    if lost := {s["id"] for s in old.get("sessions", [])} - set(ids) - {removed}:
        sys.exit(f"sessions.json is missing sessions the dashboard already has: {sorted(lost)}")
    pairs = []
    for s in sessions:
        if day(s).tzinfo is None:
            sys.exit(f"{s['id']}: recorded_at needs a time zone, like 2026-01-31T18:05:00-06:00")
        mine = sorted((r for r in reps if r["session"] == s["id"]), key=lambda r: r["rep"])
        if not s.get("clip"):
            if mine:
                sys.exit(f"{s['id']}: has rep data but no clip")
            # No rep rows to check these against, and one bad value would blank the whole panel.
            numbers = [s["reps"]] + ([s["weight_lb"]] if exercise == "squat" else [])
            if type(s["reps"]) is not int or any(type(n) not in (int, float) or n <= 0 for n in numbers):
                sys.exit(f"{s['id']}: weight and reps must be numbers above 0")
            pairs.append((s | {"clip": ""}, mine))
            continue
        if [r["rep"] for r in mine] != list(range(1, s["reps"] + 1)):
            sys.exit(f"{s['id']}: reps.json does not have reps 1 to {s['reps']}")
        for r in mine:
            if not (LOCAL / exercise / r["frames"]).is_file():
                sys.exit(f"{s['id']}: {r['frames']} is missing")
        pairs.append((s, mine))
    return pairs, old


def save(exercise, target, schema, old, rows, title, command, table):
    out = {"schema": schema, "generated_at": datetime.now(timezone.utc).isoformat(timespec="seconds")}
    out |= {k: v for k, v in old.items() if k not in ("schema", "generated_at", "sessions")}
    source, plan = load("sessions.json", exercise), load("plan.json", exercise)["rows"]
    log = [f"# {title} log", "", f"Generated by `scripts/squats.py {command}`. Edit the JSON files, not this one.", "", *table]
    for s in sorted(source["rows"], key=day):
        log += ["", f"## {s['id']}", ""] + [f"- {k.capitalize()}: {s[k]}" for k in ("verdict", "good", "fix") if s.get(k)]
    log += ["", "## Next session", ""] + [f"{p['step']}. {p['title']}: {p['detail']}" for p in plan]
    log += ["", "## How it was measured", ""] + [f"- {m['label']}: {m['value']}" for m in source.get("meta", [])]
    write(target, json.dumps(out | {"sessions": rows}, indent=1) + "\n")
    write(LOCAL / exercise / f"{exercise}-log.md", "\n".join(log) + "\n")
    print(f"Built {len(rows)} sessions, {sum(s['reps'] for s in rows)} reps")


def build(removed=None):
    target = LOCAL / "squat-sessions.json"
    pairs, old = reviewed("squat", target, removed)
    rows = [{k: v for k, v in s.items() if k not in ("label", "time", "logged_at")} | {"rep_data": [{k: r.get(k) for k in REP_FIELDS} for r in reps]}
            for s, reps in pairs]
    table = ["| Date | Clip | Weight | Plates per side | Reps | Depth | Safety arms | Footwear |", "|---|---|---|---|---|---|---|---|"]
    table += [f"| {day(s):%Y-%m-%d} | {s['clip'] or 'No video'} | {s['weight_lb']} lb ({s['weight_status'].lower()}) | {s.get('plates_per_side') or '–'} | {s['reps']} "
              f"| {s.get('depth') or '–'} | {s.get('safety_arms') or '–'} | {s.get('footwear') or '–'} |" for s, _ in pairs]
    save("squat", target, "squat-sessions/1", old, rows, "Squat", "build", table)


def halves(reps, key):
    """Average of the first and second half of a set, to show slowing down in a set of any length."""
    middle = len(reps) // 2
    parts = [[r[key] for r in part if r.get(key) is not None] for part in (reps[:middle], reps[middle:])]
    return " / ".join(f"{sum(p) / len(p):.1f}" if p else "–" for p in parts)


def build_pull_ups(removed=None):
    target = LOCAL / "pull-up-sessions.json"
    pairs, old = reviewed("pull-up", target, removed)
    rows = [{k: s.get(k) for k in PULL_UP_FIELDS} for s, _ in pairs]
    table = ["| Session | Clip | Reps | Set time | Up, first / second half | Down, first / second half | Neck above hands, first / second half | Elbow at the bottom |",
             "|---|---|---|---|---|---|---|---|"]
    for s, reps in pairs:
        elbow = s.get("avg_elbow_bottom_deg")
        table.append(f"| {s['id']} | {s['clip'] or 'No video'} | {s['reps']} | {s.get('set_s') or '–'} s | {halves(reps, 'up_s')} s | {halves(reps, 'down_s')} s "
                     f"| {halves(reps, 'neck_above_hands_pct')}% | {'–' if elbow is None else format(elbow, '.0f') + '°'} |")
    save("pull-up", target, "pull-up-sessions/1", old, rows, "Pull-up", "build-pull-ups", table)


def summary():
    print("| Date | Weight | Reps | Verdict |\n|---|---|---|---|")
    for s in sorted(load("sessions.json")["rows"], key=day):
        print(f"| {day(s):%Y-%m-%d} | {s['weight_lb']} lb | {s['reps']} | {(s.get('verdict') or '') if s.get('clip') else 'No video'} |")


def build_strength(removed=None):
    """Nothing to derive: the log is the file the dashboard reads."""


# Where each kind of set is kept, the key of its rows, and what to run after a change.
def stores():
    return {"squat": (LOCAL / "squat/sessions.json", "rows", build),
            "pull up": (LOCAL / "pull-up/sessions.json", "rows", build_pull_ups),
            None: (LOCAL / "strength-sessions.json", "sessions", build_strength)}


def read_store(path):
    if path.name == "strength-sessions.json" and not path.exists():
        return {"schema": "strength-sessions/1", "generated_at": "", "sessions": []}
    return json.loads(path.read_text())


def change(path, data, rebuild, removed=None):
    """Save a log and rebuild from it, or leave both as they were."""
    before = path.read_text() if path.exists() else None
    if "generated_at" in data:
        data["generated_at"] = datetime.now(timezone.utc).isoformat(timespec="seconds")
    write(path, json.dumps(data, indent=1, ensure_ascii=False) + "\n")
    try:
        rebuild(removed)
    except BaseException:
        if before is not None:
            write(path, before)
        raise


def exercise_name(text, new=False):
    """One name per lift, so "DL" and "deadlifts" land in the same chart."""
    name = " ".join(re.sub(r"[-_\s]+", " ", text).lower().split())
    name = name if name.endswith("ss") else name.removesuffix("s")
    name = ALIASES.get(name, name)
    known = set(EXERCISES) | {s["exercise"].lower() for s in read_store(LOCAL / "strength-sessions.json")["sessions"]}
    if not name or (name not in known and not new):
        sys.exit(f'"{text}" is not a known exercise. Known: {", ".join(sorted(known))}. Check the name with the user, then add --new')
    return name


def log_set(exercise, weight, reps, at=None, note=None, new=False):
    name = exercise_name(exercise, new)
    if not (0 <= weight <= 1500 and 1 <= reps <= 100):
        sys.exit("Weight must be 0 to 1500 lb and reps 1 to 100. The order is weight, then reps")
    now = datetime.now().astimezone()
    when = (datetime.fromisoformat(at) if at else now).astimezone()
    if when > now:
        sys.exit(f"{when:%Y-%m-%d %H:%M} is in the future")
    path, key, rebuild = stores().get(name, stores()[None])
    data = read_store(path)
    base = f"{when:%Y-%m-%d}" + ("" if name in stores() else "-" + re.sub(r"[^a-z0-9]+", "-", name))
    ids, number = {s["id"] for s in data[key]}, 1
    while (session := base + (f"-set{number}" if number > 1 else "")) in ids:
        number += 1
    weight = int(weight) if weight == int(weight) else weight
    row = {"id": session, "recorded_at": when.isoformat(timespec="seconds"), "clip": "", "reps": reps, "verdict": note, "logged_at": now.isoformat()}
    if name == "squat":
        row |= {"label": f"{when:%b} {when.day}, {when.year}", "time": f"{when:%I:%M %p}".lstrip("0"), "weight_lb": weight, "weight_status": "Confirmed"}
    elif name == "pull up":
        # The panel has no weight column, so added weight goes in the note it does show.
        row |= {"verdict": ". ".join(filter(None, [f"{weight} lb added" if weight else None, note])) or None}
    else:
        row |= {"exercise": name.capitalize(), "weight_lb": weight, "fix": None}
    data[key].append(row)
    change(path, data, rebuild)
    print(f"SAVED {name}: {f'{weight} lb' if weight else 'bodyweight'} x {reps}, {when:%a %b %d %Y %H:%M} ({session})" + (f", note: {note}" if note else ""))


def undo():
    logged = [(s["logged_at"], s["id"], store) for store in stores().values() if store[0].exists()
              for s in read_store(store[0])[store[1]] if s.get("logged_at") and not s["clip"]]
    if not logged:
        sys.exit("There is no logged set to remove")
    _, session, (path, key, rebuild) = max(logged, key=lambda found: datetime.fromisoformat(found[0]))
    data = read_store(path)
    row = next(s for s in data[key] if s["id"] == session)
    data[key].remove(row)
    change(path, data, rebuild, session)
    print(f"REMOVED {session}: {row.get('weight_lb', '')} x {row['reps']}, {row['recorded_at']}")


def links():
    path = LOCAL / "video-links.json"
    return json.loads(path.read_text()) if path.exists() else {}


def link(exercise, address):
    name = exercise_name(exercise)
    share_id(address)
    write(LOCAL / "video-links.json", json.dumps(links() | {name: address}, indent=1) + "\n")
    print(f"Saved the video folder for {name}")


def fetch_saved(exercise):
    name = exercise_name(exercise)
    if name not in links():
        sys.exit(f"No video folder is saved for {name}. Use: squats.py link {name!r} <iCloud folder link>")
    slug = name.replace(" ", "-")
    fetch(links()[name], slug if name in stores() else f"strength/{slug}")


def apple(url):
    """Addresses come from Apple's replies; only follow the ones that stay with Apple."""
    host = urllib.parse.urlparse(url)
    if host.scheme != "https" or not (host.hostname or "").endswith((".icloud.com", ".icloud-content.com")):
        sys.exit("iCloud sent an unexpected address")
    return url


def post(url, body):
    request = urllib.request.Request(apple(url), json.dumps(body).encode(), {"Origin": "https://www.icloud.com", "Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=60) as reply:
        return json.load(reply)


def share_id(link):
    found = re.match(r"https://(?:www\.)?icloud\.com/iclouddrive/([\w-]{1,64})(?:[#?/]|$)", link)
    if not found:
        sys.exit("That is not an iCloud Drive folder link")
    return found[1]


def videos(link):
    """(name, size, address) of each video in a shared folder. Same calls as src-tauri/src/icloud.rs."""
    share = post(RESOLVE, {"shortGUIDs": [{"value": share_id(link)}]})["results"][0]
    access = share.get("anonymousPublicAccess")
    if "share" not in share or not access:
        sys.exit('iCloud did not open that folder. Set its sharing to "Anyone with the link", View only')
    url = access["databasePartition"] + CHANGES + "?" + urllib.parse.urlencode({"remapEnums": "true", "publicAccessAuthToken": access["token"]})
    files, token, more = {}, None, True
    while more:
        zone = {"zoneID": share["zoneID"], "resultsLimit": 200} | ({"syncToken": token} if token else {})
        page = post(url, {"zones": [zone]})["zones"][0]
        for record in page["records"]:
            fields = record.get("fields", {})
            kind = fields.get("extension", {}).get("value") or ""
            if record.get("recordType") == "content" and not record.get("deleted") and kind.lower() in VIDEO_TYPES:
                stem = base64.b64decode(fields["encryptedBasename"]["value"]).decode()
                content = fields["fileContent"]["value"]
                files[record["recordName"]] = (f"{stem}.{kind}", content["size"], content["downloadURL"].replace("${f}", "file"))
        token, more = page["syncToken"], page.get("moreComing")
    return list(files.values())


def fetch(link, exercise="squat"):
    folder = LOCAL / exercise / "videos"
    folder.mkdir(parents=True, exist_ok=True)
    for name, size, url in videos(link):
        if name != Path(name).name or name.startswith("."):
            sys.exit("A video has an unsafe file name")
        path = folder / name
        if path.exists():
            if path.stat().st_size != size:
                print(f"SKIPPED {name}: a different video with this name is already here")
            continue
        if shutil.disk_usage(folder).free < size + 5_000_000_000:
            sys.exit(f"Not enough free space for {name} ({size / 1e6:.0f} MB)")
        part = path.with_name(name + ".part")
        with urllib.request.urlopen(apple(url), timeout=120) as reply, part.open("wb") as file:
            shutil.copyfileobj(reply, file, 1 << 20)
        if part.stat().st_size != size:
            part.unlink()
            sys.exit(f"The download of {name} was incomplete")
        part.rename(path)
        print(f"NEW {path} ({size / 1e6:.0f} MB)")


if __name__ == "__main__":
    os.umask(0o077)
    args = sys.argv[1:]
    if args[:1] == ["log"]:
        parser = argparse.ArgumentParser(prog="squats.py log")
        parser.add_argument("exercise")
        parser.add_argument("weight", type=float)
        parser.add_argument("reps", type=int)
        parser.add_argument("--at")
        parser.add_argument("--note")
        parser.add_argument("--new", action="store_true")
        log_set(**vars(parser.parse_args(args[1:])))
    elif args == ["undo"]:
        undo()
    elif len(args) == 3 and args[0] == "link":
        link(args[1], args[2])
    elif len(args) == 2 and args[0] == "fetch":
        fetch(args[1]) if args[1].startswith("https:") else fetch_saved(args[1])
    elif len(args) == 2 and args[0] == "fetch-pull-ups":
        fetch(args[1], "pull-up")
    elif args == ["build"]:
        build()
    elif args == ["build-pull-ups"]:
        build_pull_ups()
    elif args == ["summary"]:
        summary()
    else:
        sys.exit(__doc__)
