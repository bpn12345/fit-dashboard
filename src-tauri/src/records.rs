//! Personal records: best times per distance across all activities, how each record improved
//! over time, and one activity's best efforts with their all-time rank.

use anyhow::{ensure, Context, Result};
use chrono::NaiveDate;
use duckdb::params;
use serde::Serialize;

use crate::{best_efforts::EFFORT_DISTANCES, database::Database};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EffortRow {
    pub activity_id: i64,
    pub date: String,
    pub duration_s: f64,
    pub pace_s_per_km: f64,
    pub start_offset_s: f64,
    pub end_offset_s: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct DistanceRecord {
    pub key: &'static str,
    pub distance_m: f64,
    /// Fastest three, fastest first.
    pub top: Vec<EffortRow>,
    /// Each time the record was broken, oldest first; the last entry is the current record.
    pub progression: Vec<EffortRow>,
    /// Activities that cover this distance.
    pub attempts: i64,
}

/// An activity left out of records because its average speed is impossible for its sport
/// (usually a ride or drive recorded as a run).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ExcludedActivity {
    pub activity_id: i64,
    pub date: String,
    pub avg_speed_m_s: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PersonalRecords {
    pub distances: Vec<DistanceRecord>,
    pub excluded: Vec<ExcludedActivity>,
}

/// SQL condition (activities aliased `a`) for an activity whose overall average speed is
/// possible for its sport. On foot the limit is 6.5 m/s (2:34 per km), above 5k world-record
/// pace; other sports get 40 m/s. Records, ranks and the Ask panel all use it.
pub const PLAUSIBLE_SQL: &str = "(a.duration_s > 0 AND a.distance_m / a.duration_s <= CASE \
    WHEN lower(a.sport) LIKE '%run%' OR lower(a.sport) LIKE '%walk%' OR lower(a.sport) LIKE '%hik%' THEN 6.5 \
    ELSE 40.0 END)";

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RankedEffort {
    pub key: &'static str,
    pub distance_m: f64,
    pub duration_s: f64,
    pub pace_s_per_km: f64,
    pub start_offset_s: f64,
    pub end_offset_s: f64,
    /// 1 = fastest of all activities of this sport.
    pub rank: i64,
    pub attempts: i64,
}

fn row(r: &duckdb::Row<'_>) -> duckdb::Result<EffortRow> {
    let duration_s: f64 = r.get(2)?;
    let distance_m: f64 = r.get(5)?;
    Ok(EffortRow {
        activity_id: r.get(0)?,
        date: r.get(1)?,
        duration_s,
        pace_s_per_km: duration_s / (distance_m / 1000.0),
        start_offset_s: r.get(3)?,
        end_offset_s: r.get(4)?,
    })
}

const EFFORT_COLS: &str = "e.activity_id, CAST(CAST(a.start_ts_utc AS DATE) AS VARCHAR), e.duration_s, \
    e.start_offset_s, e.end_offset_s, e.distance_m";

/// Records for every tracked distance, for one sport (case-insensitive).
pub fn personal_records(db: &Database, sport: &str) -> Result<PersonalRecords> {
    db.with_conn(|conn| {
        let mut out = Vec::new();
        for (key, distance_m) in EFFORT_DISTANCES {
            let mut stmt = conn.prepare(&format!(
                "SELECT {EFFORT_COLS} FROM activity_best_efforts e JOIN activities a ON a.id = e.activity_id \
                 WHERE e.effort_key = ?1 AND lower(a.sport) = lower(?2) AND {PLAUSIBLE_SQL} ORDER BY a.start_ts_utc, e.activity_id"
            ))?;
            let chronological = stmt.query_map(params![key, sport], row)?.collect::<duckdb::Result<Vec<_>>>()?;

            let mut progression: Vec<EffortRow> = Vec::new();
            for e in &chronological {
                if progression.last().map_or(true, |best| e.duration_s < best.duration_s) {
                    progression.push(e.clone());
                }
            }
            let mut top = chronological.clone();
            top.sort_by(|a, b| a.duration_s.total_cmp(&b.duration_s).then(a.date.cmp(&b.date)));
            top.truncate(3);
            out.push(DistanceRecord { key, distance_m, top, progression, attempts: chronological.len() as i64 });
        }
        let mut stmt = conn.prepare(&format!(
            "SELECT a.id, CAST(CAST(a.start_ts_utc AS DATE) AS VARCHAR), a.distance_m / NULLIF(a.duration_s, 0) \
             FROM activities a WHERE lower(a.sport) = lower(?1) AND NOT {PLAUSIBLE_SQL} ORDER BY a.start_ts_utc"
        ))?;
        let excluded = stmt
            .query_map(params![sport], |r| {
                Ok(ExcludedActivity { activity_id: r.get(0)?, date: r.get(1)?, avg_speed_m_s: r.get::<_, Option<f64>>(2)?.unwrap_or(0.0) })
            })?
            .collect::<duckdb::Result<Vec<_>>>()?;
        Ok(PersonalRecords { distances: out, excluded })
    })
}

/// An inclusive range of calendar days (UTC start date, as shown in the records); either end may be open.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DateRange {
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
}

impl DateRange {
    /// Parses `YYYY-MM-DD` bounds; empty or missing means open. `from` must not be after `to`.
    pub fn parse(from: Option<&str>, to: Option<&str>) -> Result<Self> {
        let day = |value: Option<&str>| -> Result<Option<NaiveDate>> {
            match value.map(str::trim).filter(|v| !v.is_empty()) {
                None => Ok(None),
                Some(v) => NaiveDate::parse_from_str(v, "%Y-%m-%d")
                    .map(Some)
                    .with_context(|| format!("Invalid date {v:?}, expected YYYY-MM-DD")),
            }
        };
        let range = DateRange { from: day(from)?, to: day(to)? };
        if let (Some(from), Some(to)) = (range.from, range.to) {
            ensure!(from <= to, "The range starts after it ends");
        }
        Ok(range)
    }

    /// SQL condition on activities aliased `a`. Dates come from `NaiveDate`, so the literal is safe.
    fn sql(&self) -> String {
        let mut out = String::new();
        if let Some(from) = self.from {
            out.push_str(&format!(" AND CAST(a.start_ts_utc AS DATE) >= DATE '{}'", from.format("%Y-%m-%d")));
        }
        if let Some(to) = self.to {
            out.push_str(&format!(" AND CAST(a.start_ts_utc AS DATE) <= DATE '{}'", to.format("%Y-%m-%d")));
        }
        out
    }
}

/// The four distances the Milestones panel always shows.
pub const MILESTONES: [&str; 4] = ["5k", "1mi", "10k", "10mi"];

/// One milestone: the best effort within a date range, next to the all-time record.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Milestone {
    pub key: &'static str,
    pub distance_m: f64,
    /// Fastest effort in the range, if any run in it covers the distance.
    pub best: Option<EffortRow>,
    /// Runs in the range that cover the distance.
    pub attempts: i64,
    pub all_time_best: Option<EffortRow>,
}

/// Best 5k, mile, 10k and 10 miles for one sport within `range`, each with its all-time best.
/// All four are always returned, with `best: None` when no run in the range covers the distance.
pub fn milestones(db: &Database, sport: &str, range: DateRange) -> Result<Vec<Milestone>> {
    db.with_conn(|conn| {
        let best_in = |key: &str, range: DateRange| -> duckdb::Result<(Option<EffortRow>, i64)> {
            let from = format!(
                "FROM activity_best_efforts e JOIN activities a ON a.id = e.activity_id \
                 WHERE e.effort_key = ?1 AND lower(a.sport) = lower(?2) AND {PLAUSIBLE_SQL}{}",
                range.sql()
            );
            let mut stmt = conn.prepare(&format!("SELECT {EFFORT_COLS} {from} ORDER BY e.duration_s, a.start_ts_utc LIMIT 1"))?;
            let best = stmt.query_map(params![key, sport], row)?.next().transpose()?;
            let count = conn.query_row(&format!("SELECT COUNT(*) {from}"), params![key, sport], |r| r.get(0))?;
            Ok((best, count))
        };
        let mut out = Vec::new();
        for key in MILESTONES {
            let (key, distance_m) = *EFFORT_DISTANCES
                .iter()
                .find(|(k, _)| *k == key)
                .expect("milestone keys are tracked distances");
            let (best, attempts) = best_in(key, range)?;
            let (all_time_best, _) = best_in(key, DateRange::default())?;
            out.push(Milestone { key, distance_m, best, attempts, all_time_best });
        }
        Ok(out)
    })
}

/// One row of a distance ranking: an activity's best effort at that distance.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RankingRow {
    pub rank: i64,
    pub activity_id: i64,
    pub date: String,
    pub duration_s: f64,
    pub pace_s_per_km: f64,
    pub start_offset_s: f64,
    pub end_offset_s: f64,
    /// Length of the whole activity, for context.
    pub activity_distance_m: f64,
}

/// Every activity's best effort at one distance within `range`, fastest first, with its rank.
/// Unknown distance keys are an error; implausible activities are left out as in the records.
pub fn distance_ranking(db: &Database, key: &str, sport: &str, range: DateRange) -> Result<Vec<RankingRow>> {
    let Some((key, distance_m)) = EFFORT_DISTANCES.iter().find(|(k, _)| *k == key) else {
        anyhow::bail!("Unknown distance {key:?}");
    };
    db.with_conn(|conn| {
        let mut stmt = conn.prepare(&format!(
            "SELECT e.activity_id, CAST(CAST(a.start_ts_utc AS DATE) AS VARCHAR), e.duration_s, e.start_offset_s, \
                    e.end_offset_s, CAST(a.distance_m AS DOUBLE) \
             FROM activity_best_efforts e JOIN activities a ON a.id = e.activity_id \
             WHERE e.effort_key = ?1 AND lower(a.sport) = lower(?2) AND {PLAUSIBLE_SQL}{} \
             ORDER BY e.duration_s, a.start_ts_utc",
            range.sql()
        ))?;
        let rows = stmt.query_map(params![key, sport], |r| {
            let duration_s: f64 = r.get(2)?;
            Ok(RankingRow {
                rank: 0,
                activity_id: r.get(0)?,
                date: r.get(1)?,
                duration_s,
                pace_s_per_km: duration_s / (distance_m / 1000.0),
                start_offset_s: r.get(3)?,
                end_offset_s: r.get(4)?,
                activity_distance_m: r.get::<_, Option<f64>>(5)?.unwrap_or(0.0),
            })
        })?;
        let mut out = rows.collect::<duckdb::Result<Vec<_>>>()?;
        for (i, row) in out.iter_mut().enumerate() {
            row.rank = i as i64 + 1;
        }
        Ok(out)
    })
}

/// One activity's best efforts, each ranked against every activity of the same sport.
pub fn activity_efforts(db: &Database, activity_id: i64) -> Result<Vec<RankedEffort>> {
    db.with_conn(|conn| {
        let mut stmt = conn.prepare(&format!(
            "WITH same_sport AS (
                 SELECT e.* FROM activity_best_efforts e JOIN activities a ON a.id = e.activity_id
                 WHERE lower(a.sport) = (SELECT lower(sport) FROM activities WHERE id = ?1) AND {PLAUSIBLE_SQL})
             SELECT e.effort_key, e.distance_m, e.duration_s, e.start_offset_s, e.end_offset_s,
                    (SELECT COUNT(*) FROM same_sport s WHERE s.effort_key = e.effort_key AND s.duration_s < e.duration_s) + 1,
                    (SELECT COUNT(*) FROM same_sport s WHERE s.effort_key = e.effort_key)
             FROM activity_best_efforts e
             WHERE e.activity_id = ?1 AND e.activity_id IN (SELECT activity_id FROM same_sport)
             ORDER BY e.distance_m"
        ))?;
        let rows = stmt.query_map(params![activity_id], |r| {
            let key: String = r.get(0)?;
            let distance_m: f64 = r.get(1)?;
            let duration_s: f64 = r.get(2)?;
            Ok((key, distance_m, duration_s, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
        })?;
        let mut out = Vec::new();
        for item in rows {
            let (key, distance_m, duration_s, start_offset_s, end_offset_s, rank, attempts) = item?;
            // Map back to the static key so the API only ever returns known distances.
            let Some((key, _)) = EFFORT_DISTANCES.iter().find(|(k, _)| *k == key) else { continue };
            out.push(RankedEffort {
                key,
                distance_m,
                duration_s,
                pace_s_per_km: duration_s / (distance_m / 1000.0),
                start_offset_s,
                end_offset_s,
                rank,
                attempts,
            });
        }
        Ok(out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ask_tools::tests::db;

    // Test data (see ask_tools::tests::db): runs on 2025-12-20 (id 3, 3.5 m/s, 14 km),
    // 2026-01-10 (id 1, 3.0 m/s, 6 km), 2026-02-14 (id 2, 4.0 m/s, 12 km); a walk (id 4).

    fn find<'a>(recs: &'a [DistanceRecord], key: &str) -> &'a DistanceRecord {
        recs.iter().find(|r| r.key == key).unwrap()
    }

    #[test]
    fn records_list_every_distance_with_the_fastest_three() {
        let recs = personal_records(&db(), "running").unwrap().distances;
        assert_eq!(recs.len(), EFFORT_DISTANCES.len());
        let five = find(&recs, "5k");
        assert_eq!(five.attempts, 3);
        assert_eq!(five.top.iter().map(|e| e.activity_id).collect::<Vec<_>>(), vec![2, 3, 1]);
        assert!((five.top[0].duration_s - 1250.0).abs() < 0.01, "stored readings are f32, so allow 0.01 s");
        assert!((five.top[0].pace_s_per_km - 250.0).abs() < 0.01);
        let ten = find(&recs, "10k");
        assert_eq!(ten.top.iter().map(|e| e.activity_id).collect::<Vec<_>>(), vec![2, 3], "6 km run cannot hold a 10k");
        assert!(find(&recs, "half").top.is_empty());
    }

    #[test]
    fn progression_lists_each_time_the_record_was_broken() {
        let recs = personal_records(&db(), "running").unwrap().distances;
        let five = find(&recs, "5k");
        // Dec 2025 set it, Jan 2026 was slower (not a record), Feb 2026 broke it.
        assert_eq!(five.progression.iter().map(|e| e.date.as_str()).collect::<Vec<_>>(), vec!["2025-12-20", "2026-02-14"]);
        assert_eq!(five.progression.last().unwrap(), &five.top[0], "last step is the current record");
    }

    #[test]
    fn records_are_per_sport() {
        let walks = personal_records(&db(), "Walking").unwrap().distances;
        assert_eq!(find(&walks, "1k").top.iter().map(|e| e.activity_id).collect::<Vec<_>>(), vec![4]);
        assert!(find(&walks, "5k").top.is_empty());
    }

    #[test]
    fn implausibly_fast_activities_are_left_out_and_listed() {
        // A "run" averaging 8 m/s (a ride tagged as running): id 5.
        let db = db();
        let id = db.insert_activity(crate::ask_tools::tests::activity("2026-03-01", "running", 8.0, 900)).unwrap();
        let recs = personal_records(&db, "running").unwrap();
        assert!(find(&recs.distances, "5k").top.iter().all(|e| e.activity_id != id), "excluded from records");
        assert_eq!(recs.excluded.iter().map(|x| x.activity_id).collect::<Vec<_>>(), vec![id]);
        assert!((recs.excluded[0].avg_speed_m_s - 8.0).abs() < 0.01);
        assert!(activity_efforts(&db, id).unwrap().is_empty(), "no ranks for an excluded activity");
        let still_first = activity_efforts(&db, 2).unwrap();
        assert!(still_first.iter().all(|e| e.rank == 1), "excluded activity does not push others down");
        let tool = crate::ask_tools::run_tool(&db, "best_effort", &serde_json::json!({"distance": "1k"})).unwrap();
        assert!(tool.rows.iter().all(|r| r["activity_id"] != serde_json::json!(id)), "Ask uses the same rule");
    }

    #[test]
    fn distance_ranking_lists_every_run_fastest_first() {
        let db = db();
        let five = distance_ranking(&db, "5k", "running", DateRange::default()).unwrap();
        assert_eq!(five.iter().map(|r| (r.rank, r.activity_id)).collect::<Vec<_>>(), vec![(1, 2), (2, 3), (3, 1)]);
        assert!((five[0].activity_distance_m - 12_000.0).abs() < 1.0);
        let mile = distance_ranking(&db, "1mi", "running", DateRange::default()).unwrap();
        assert_eq!(mile.len(), 3, "all three runs cover a mile");
        assert!(mile.windows(2).all(|w| w[0].duration_s <= w[1].duration_s));
        assert!(distance_ranking(&db, "3k", "running", DateRange::default()).is_err());
        let fast = db.insert_activity(crate::ask_tools::tests::activity("2026-03-01", "running", 8.0, 900)).unwrap();
        assert!(distance_ranking(&db, "5k", "running", DateRange::default()).unwrap().iter().all(|r| r.activity_id != fast), "implausible runs are left out");
    }

    #[test]
    fn an_activitys_efforts_are_ranked_against_the_same_sport() {
        let db = db();
        let slowest = activity_efforts(&db, 1).unwrap();
        let five = slowest.iter().find(|e| e.key == "5k").unwrap();
        assert_eq!((five.rank, five.attempts), (3, 3));
        let fastest = activity_efforts(&db, 2).unwrap();
        assert!(fastest.iter().all(|e| e.rank == 1), "the 4 m/s run is fastest at every distance it covers");
        assert_eq!(fastest.iter().map(|e| e.key).collect::<Vec<_>>(), vec!["400m", "1k", "1mi", "5k", "10k"]);
        let walk = activity_efforts(&db, 4).unwrap();
        assert!(walk.iter().all(|e| e.attempts == 1), "the walk is compared with walks only");
        assert!(activity_efforts(&db, 999).unwrap().is_empty());
    }

    fn d(s: &str) -> Option<chrono::NaiveDate> {
        Some(s.parse().unwrap())
    }

    fn milestone<'a>(all: &'a [Milestone], key: &str) -> &'a Milestone {
        all.iter().find(|m| m.key == key).unwrap()
    }

    #[test]
    fn milestones_always_list_5k_mile_10k_and_10_miles() {
        let empty = DateRange { from: d("2020-01-01"), to: d("2020-12-31") };
        let all = milestones(&db(), "running", empty).unwrap();
        assert_eq!(all.iter().map(|m| m.key).collect::<Vec<_>>(), vec!["5k", "1mi", "10k", "10mi"]);
        let five = milestone(&all, "5k");
        assert_eq!((five.best.as_ref(), five.attempts), (None, 0), "no run in 2020");
        assert_eq!(five.all_time_best.as_ref().map(|e| e.activity_id), Some(2), "PR is still shown");
        let ten_mi = milestone(&all, "10mi");
        assert!(ten_mi.best.is_none() && ten_mi.all_time_best.is_none(), "no run is 10 miles long");
        assert!((ten_mi.distance_m - 16_093.44).abs() < 0.01);
    }

    #[test]
    fn a_range_gives_the_best_inside_it_next_to_the_all_time_pr() {
        let winter = DateRange { from: d("2025-12-01"), to: d("2026-01-31") };
        let all = milestones(&db(), "running", winter).unwrap();
        let five = milestone(&all, "5k");
        assert_eq!(five.best.as_ref().map(|e| e.activity_id), Some(3), "Dec run beats the Jan run");
        assert_eq!(five.attempts, 2);
        assert_eq!(five.all_time_best.as_ref().map(|e| e.activity_id), Some(2), "Feb run is the PR");
        assert_eq!(milestone(&all, "10k").best.as_ref().map(|e| e.activity_id), Some(3), "6 km Jan run has no 10k");
    }

    #[test]
    fn the_range_end_date_is_inclusive() {
        let one_day = DateRange { from: d("2026-02-14"), to: d("2026-02-14") };
        let five = milestone(&milestones(&db(), "running", one_day).unwrap(), "5k").clone();
        assert_eq!((five.best.map(|e| e.activity_id), five.attempts), (Some(2), 1));
        let open_end = DateRange { from: d("2026-01-01"), to: None };
        assert_eq!(milestone(&milestones(&db(), "running", open_end).unwrap(), "5k").attempts, 2);
    }

    #[test]
    fn milestones_leave_out_implausible_runs() {
        let db = db();
        db.insert_activity(crate::ask_tools::tests::activity("2026-03-01", "running", 8.0, 900)).unwrap();
        let march = DateRange { from: d("2026-03-01"), to: None };
        assert!(milestone(&milestones(&db, "running", march).unwrap(), "5k").best.is_none());
    }

    #[test]
    fn distance_ranking_can_be_limited_to_a_range() {
        let since_jan = DateRange { from: d("2026-01-01"), to: None };
        let five = distance_ranking(&db(), "5k", "running", since_jan).unwrap();
        assert_eq!(five.iter().map(|r| (r.rank, r.activity_id)).collect::<Vec<_>>(), vec![(1, 2), (2, 1)]);
    }

    #[test]
    fn date_ranges_are_parsed_strictly() {
        assert_eq!(DateRange::parse(None, None).unwrap(), DateRange::default());
        assert_eq!(DateRange::parse(Some("2026-01-01"), Some("")).unwrap(), DateRange { from: d("2026-01-01"), to: None });
        assert!(DateRange::parse(Some("2026-13-01"), None).is_err());
        assert!(DateRange::parse(Some("1 Jan"), None).is_err());
        assert!(DateRange::parse(Some("2026-02-01"), Some("2026-01-01")).is_err(), "from after to");
    }
}
