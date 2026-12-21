//! Fixed, tested queries the Ask panel can run. The AI only chooses one of these and its
//! arguments; every number in an answer comes from here. Results carry IDs, dates, sport and
//! numbers only, never activity names or coordinates, because they are sent to the model.

use anyhow::{anyhow, bail, Context, Result};
use chrono::{Duration, NaiveDate};
use duckdb::{params_from_iter, types::Value as DbValue, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::database::Database;

#[cfg(test)]
pub const TOOL_NAMES: [&str; 4] = ["best_effort", "rank_activities", "totals_by_period", "list_activities"];

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ToolOutput {
    /// "efforts", "activities" or "totals": tells the UI how to render rows.
    pub kind: &'static str,
    pub rows: Vec<Value>,
    /// Matching activities before the row limit (activities and efforts only).
    pub total_matches: i64,
}

#[derive(Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Filters {
    sport: Option<String>,
    date_from: Option<String>,
    date_to: Option<String>,
    min_distance_km: Option<f64>,
    max_distance_km: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct BestEffortInput {
    distance: String,
    #[serde(flatten)]
    filters: Filters,
    limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RankInput {
    metric: String,
    order: String,
    #[serde(flatten)]
    filters: Filters,
    limit: Option<i64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TotalsInput {
    metric: String,
    period: String,
    #[serde(flatten)]
    filters: Filters,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListInput {
    #[serde(flatten)]
    filters: Filters,
    limit: Option<i64>,
}

/// Runs one tool. Unknown names and invalid arguments are errors the model gets back verbatim.
pub fn run_tool(db: &Database, name: &str, input: &Value) -> Result<ToolOutput> {
    let input = strip_nulls(input);
    match name {
        "best_effort" => best_effort(db, parse(input)?),
        "rank_activities" => rank(db, parse(input)?),
        "totals_by_period" => totals(db, parse(input)?),
        "list_activities" => list(db, parse(input)?),
        other => bail!("Unknown tool {other}"),
    }
}

fn parse<T: for<'de> Deserialize<'de>>(input: Value) -> Result<T> {
    serde_json::from_value(input).map_err(|e| anyhow!("Invalid arguments: {e}"))
}

/// Strict tool schemas make every field required and nullable; treat null as "not given".
fn strip_nulls(input: &Value) -> Value {
    match input {
        Value::Object(map) => Value::Object(map.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect()),
        other => other.clone(),
    }
}

/// Builds the shared WHERE clause. Dates are inclusive calendar days in UTC.
fn where_clause(f: &Filters, params: &mut Vec<DbValue>) -> Result<String> {
    let mut parts = vec!["1=1".to_string()];
    if let Some(sport) = f.sport.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        parts.push("lower(a.sport) = lower(?)".into());
        params.push(DbValue::Text(sport.to_string()));
    }
    if let Some(d) = &f.date_from {
        parts.push("a.start_ts_utc >= CAST(? AS TIMESTAMP)".into());
        params.push(DbValue::Text(day(d)?.to_string()));
    }
    if let Some(d) = &f.date_to {
        parts.push("a.start_ts_utc < CAST(? AS TIMESTAMP)".into());
        params.push(DbValue::Text((day(d)? + Duration::days(1)).to_string()));
    }
    if let Some(km) = f.min_distance_km {
        parts.push("a.distance_m >= ?".into());
        params.push(DbValue::Double(km * 1000.0));
    }
    if let Some(km) = f.max_distance_km {
        parts.push("a.distance_m <= ?".into());
        params.push(DbValue::Double(km * 1000.0));
    }
    Ok(parts.join(" AND "))
}

fn day(s: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").with_context(|| format!("Invalid date {s:?}; use YYYY-MM-DD"))
}

fn limit(n: Option<i64>, max: i64) -> i64 {
    n.unwrap_or(5).clamp(1, max)
}

/// Columns every activity row returns, in this order (see `activity_row`).
const ACTIVITY_COLS: &str = "a.id, CAST(CAST(a.start_ts_utc AS DATE) AS VARCHAR), COALESCE(a.sport,''), \
    CAST(a.distance_m AS DOUBLE), CAST(a.duration_s AS DOUBLE), s.avg_heart_rate, s.elevation_gain_m";

const FROM_ACTIVITIES: &str = "FROM activities a LEFT JOIN activity_stats s ON s.activity_id = a.id";

fn activity_row(r: &duckdb::Row<'_>) -> duckdb::Result<Value> {
    let distance_m: Option<f64> = r.get(3)?;
    let duration_s: Option<f64> = r.get(4)?;
    let pace = match (distance_m, duration_s) {
        (Some(d), Some(t)) if d > 0.0 => Some(round1(t / (d / 1000.0))),
        _ => None,
    };
    Ok(json!({
        "activity_id": r.get::<_, i64>(0)?,
        "date": r.get::<_, String>(1)?,
        "sport": r.get::<_, String>(2)?,
        "distance_km": distance_m.map(|d| round2(d / 1000.0)),
        "duration_s": duration_s.map(round1),
        "avg_pace_s_per_km": pace,
        "avg_heart_rate": r.get::<_, Option<f64>>(5)?.map(round1),
        "elevation_gain_m": r.get::<_, Option<f64>>(6)?.map(round1),
    }))
}

fn count(conn: &Connection, wh: &str, params: &[DbValue]) -> Result<i64> {
    Ok(conn.query_row(&format!("SELECT COUNT(*) {FROM_ACTIVITIES} WHERE {wh}"), params_from_iter(params), |r| r.get(0))?)
}

fn best_effort(db: &Database, i: BestEffortInput) -> Result<ToolOutput> {
    let key = i.distance.trim().to_lowercase();
    if !crate::best_efforts::EFFORT_DISTANCES.iter().any(|(k, _)| *k == key) {
        let keys: Vec<&str> = crate::best_efforts::EFFORT_DISTANCES.iter().map(|(k, _)| *k).collect();
        bail!("Unknown distance {:?}; use one of {}", i.distance, keys.join(", "));
    }
    let mut params = vec![DbValue::Text(key.clone())];
    let wh = where_clause(&i.filters, &mut params)?;
    let n = limit(i.limit, 10);
    db.with_conn(|conn| {
        let sql = format!(
            "SELECT {ACTIVITY_COLS}, e.duration_s, e.start_offset_s, e.end_offset_s, e.distance_m \
             FROM activity_best_efforts e JOIN activities a ON a.id = e.activity_id \
             LEFT JOIN activity_stats s ON s.activity_id = a.id \
             WHERE e.effort_key = ? AND {wh} AND {plausible} ORDER BY e.duration_s ASC, a.start_ts_utc ASC LIMIT {n}",
            plausible = crate::records::PLAUSIBLE_SQL
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(&params), |r| {
                let mut row = activity_row(r)?;
                let effort_s: f64 = r.get(7)?;
                let effort_m: f64 = r.get(10)?;
                let o = row.as_object_mut().expect("object");
                o.insert("effort".into(), json!(key));
                o.insert("effort_duration_s".into(), json!(round1(effort_s)));
                o.insert("effort_pace_s_per_km".into(), json!(round1(effort_s / (effort_m / 1000.0))));
                o.insert("effort_start_offset_s".into(), json!(round1(r.get::<_, f64>(8)?)));
                o.insert("effort_end_offset_s".into(), json!(round1(r.get::<_, f64>(9)?)));
                Ok(row)
            })?
            .collect::<duckdb::Result<Vec<_>>>()?;
        let total = conn.query_row(
            &format!("SELECT COUNT(*) FROM activity_best_efforts e JOIN activities a ON a.id = e.activity_id WHERE e.effort_key = ? AND {wh} AND {}", crate::records::PLAUSIBLE_SQL),
            params_from_iter(&params),
            |r| r.get(0),
        )?;
        Ok(ToolOutput { kind: "efforts", rows, total_matches: total })
    })
}

fn rank(db: &Database, i: RankInput) -> Result<ToolOutput> {
    let expr = match i.metric.as_str() {
        "distance" => "a.distance_m",
        "duration" => "a.duration_s",
        "avg_pace" => "CASE WHEN a.distance_m >= 200 THEN a.duration_s / (a.distance_m / 1000.0) END",
        "avg_heart_rate" => "s.avg_heart_rate",
        "elevation_gain" => "s.elevation_gain_m",
        other => bail!("Unknown metric {other:?}; use distance, duration, avg_pace, avg_heart_rate or elevation_gain"),
    };
    let dir = match i.order.as_str() {
        "desc" => "DESC",
        "asc" => "ASC",
        other => bail!("Unknown order {other:?}; use desc or asc"),
    };
    let mut params = Vec::new();
    let wh = format!("{} AND ({expr}) IS NOT NULL", where_clause(&i.filters, &mut params)?);
    let n = limit(i.limit, 10);
    db.with_conn(|conn| {
        let sql = format!("SELECT {ACTIVITY_COLS} {FROM_ACTIVITIES} WHERE {wh} ORDER BY ({expr}) {dir}, a.start_ts_utc ASC LIMIT {n}");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(&params), activity_row)?.collect::<duckdb::Result<Vec<_>>>()?;
        Ok(ToolOutput { kind: "activities", rows, total_matches: count(conn, &wh, &params)? })
    })
}

fn totals(db: &Database, i: TotalsInput) -> Result<ToolOutput> {
    let period = match i.period.as_str() {
        "week" => "strftime(a.start_ts_utc, '%G-W%V')",
        "month" => "strftime(a.start_ts_utc, '%Y-%m')",
        "year" => "strftime(a.start_ts_utc, '%Y')",
        other => bail!("Unknown period {other:?}; use week, month or year"),
    };
    let value = match i.metric.as_str() {
        "distance" => "SUM(a.distance_m) / 1000.0",
        "duration" => "SUM(a.duration_s) / 3600.0",
        "count" => "COUNT(*)",
        other => bail!("Unknown metric {other:?}; use distance, duration or count"),
    };
    let unit = match i.metric.as_str() { "distance" => "km", "duration" => "hours", _ => "activities" };
    let mut params = Vec::new();
    let wh = where_clause(&i.filters, &mut params)?;
    db.with_conn(|conn| {
        let sql = format!(
            "SELECT {period} AS p, CAST({value} AS DOUBLE), COUNT(*) {FROM_ACTIVITIES} WHERE {wh} GROUP BY p ORDER BY p LIMIT 400"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(&params), |r| {
                Ok(json!({
                    "period": r.get::<_, String>(0)?,
                    "value": round2(r.get::<_, f64>(1)?),
                    "unit": unit,
                    "activities": r.get::<_, i64>(2)?,
                }))
            })?
            .collect::<duckdb::Result<Vec<_>>>()?;
        Ok(ToolOutput { kind: "totals", rows, total_matches: count(conn, &wh, &params)? })
    })
}

fn list(db: &Database, i: ListInput) -> Result<ToolOutput> {
    let mut params = Vec::new();
    let wh = where_clause(&i.filters, &mut params)?;
    let n = limit(i.limit, 50);
    db.with_conn(|conn| {
        let sql = format!("SELECT {ACTIVITY_COLS} {FROM_ACTIVITIES} WHERE {wh} ORDER BY a.start_ts_utc DESC LIMIT {n}");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(&params), activity_row)?.collect::<duckdb::Result<Vec<_>>>()?;
        Ok(ToolOutput { kind: "activities", rows, total_matches: count(conn, &wh, &params)? })
    })
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// JSON schemas sent to the model. Strict mode: every field required, optional ones nullable.
pub fn tool_definitions() -> Value {
    let filters = json!({
        "sport": {"type": ["string", "null"], "description": "Sport, e.g. running, walking, hiking. Null for all."},
        "date_from": {"type": ["string", "null"], "description": "First day included, YYYY-MM-DD (UTC)."},
        "date_to": {"type": ["string", "null"], "description": "Last day included, YYYY-MM-DD (UTC)."},
        "min_distance_km": {"type": ["number", "null"]},
        "max_distance_km": {"type": ["number", "null"]}
    });
    let with = |extra: Value| -> Value {
        let mut props = filters.as_object().unwrap().clone();
        props.extend(extra.as_object().unwrap().clone());
        let required: Vec<String> = props.keys().cloned().collect();
        json!({"type": "object", "properties": props, "required": required, "additionalProperties": false})
    };
    json!([
        {
            "name": "best_effort",
            "description": "Fastest stretch of a set distance inside activities (like a watch's personal records). Use for 'fastest 5k', 'best 10k this year'. Returns the stretch time and where it is in the activity.",
            "strict": true,
            "input_schema": with(json!({
                "distance": {"type": "string", "enum": crate::best_efforts::EFFORT_DISTANCES.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
                    "description": "400m, 1k, 1mi (1 mile), 5k, 10k, 15k, 10mi (10 miles), half (marathon), marathon."},
                "limit": {"type": ["integer", "null"], "description": "1-10, default 5."}
            }))
        },
        {
            "name": "rank_activities",
            "description": "Rank whole activities by a metric. avg_pace asc = fastest average pace. Use for 'longest run', 'hilliest run', 'top 5 longest of 2025'.",
            "strict": true,
            "input_schema": with(json!({
                "metric": {"type": "string", "enum": ["distance", "duration", "avg_pace", "avg_heart_rate", "elevation_gain"]},
                "order": {"type": "string", "enum": ["desc", "asc"]},
                "limit": {"type": ["integer", "null"], "description": "1-10, default 5."}
            }))
        },
        {
            "name": "totals_by_period",
            "description": "Totals per week, month or year: distance in km, duration in hours, or activity count.",
            "strict": true,
            "input_schema": with(json!({
                "metric": {"type": "string", "enum": ["distance", "duration", "count"]},
                "period": {"type": "string", "enum": ["week", "month", "year"]}
            }))
        },
        {
            "name": "list_activities",
            "description": "List activities matching filters, newest first, with the total count.",
            "strict": true,
            "input_schema": with(json!({
                "limit": {"type": ["integer", "null"], "description": "1-50, default 5."}
            }))
        }
    ])
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::models::{ParsedActivity, RecordPoint};

    /// A run at constant speed, one reading per second, climbing 1 m every 10 s.
    pub(crate) fn activity(day: &str, sport: &str, speed: f64, seconds: i64) -> ParsedActivity {
        let records = (0..=seconds)
            .map(|s| RecordPoint {
                timestamp_ms: s * 1000,
                latitude: Some(30.5),
                longitude: Some(-97.6),
                altitude_m: Some(200.0 + (s / 10) as f64),
                distance_m: Some(speed * s as f64),
                speed_m_s: Some(speed),
                cadence: None,
                heart_rate: Some(150),
                power: None,
                temperature_c: None,
            })
            .collect();
        ParsedActivity {
            file_name: format!("{day}-{sport}.fit"),
            source_format: "fit".into(),
            activity_name: format!("Secret Town — {sport}"),
            sport: sport.into(),
            device: String::new(),
            start_ts_utc: format!("{day} 12:00:00"),
            end_ts_utc: format!("{day} 13:00:00"),
            duration_s: seconds as f64,
            distance_m: speed * seconds as f64,
            start_latitude: Some(30.5),
            start_longitude: Some(-97.6),
            file_hash: format!("{day}{sport}{speed}"),
            records,
            metadata_json: "{}".into(),
        }
    }

    pub(crate) fn db() -> Database {
        let db = Database::new(":memory:").unwrap();
        db.insert_activity(activity("2026-01-10", "running", 3.0, 2000)).unwrap(); // 6 km, 5k 1666.7 s
        db.insert_activity(activity("2026-02-14", "running", 4.0, 3000)).unwrap(); // 12 km, 5k 1250 s
        db.insert_activity(activity("2025-12-20", "running", 3.5, 4000)).unwrap(); // 14 km, 5k 1428.6 s
        db.insert_activity(activity("2026-02-01", "walking", 1.5, 2000)).unwrap(); // 3 km
        db
    }

    fn ids(out: &ToolOutput) -> Vec<i64> {
        out.rows.iter().map(|r| r["activity_id"].as_i64().unwrap()).collect()
    }

    #[test]
    fn fastest_5k_is_the_fastest_stretch_and_respects_dates() {
        let db = db();
        let out = run_tool(&db, "best_effort", &json!({"distance": "5k", "sport": "running", "limit": null})).unwrap();
        assert_eq!(out.kind, "efforts");
        assert_eq!(ids(&out), vec![2, 3, 1]);
        assert_eq!(out.rows[0]["effort_duration_s"], json!(1250.0));
        assert_eq!(out.rows[0]["effort_pace_s_per_km"], json!(250.0));
        let in_2026 = run_tool(&db, "best_effort", &json!({"distance": "5k", "date_from": "2026-01-01", "date_to": "2026-12-31"})).unwrap();
        assert_eq!(ids(&in_2026), vec![2, 1]);
        assert!(run_tool(&db, "best_effort", &json!({"distance": "half"})).unwrap().rows.is_empty());
    }

    #[test]
    fn rank_by_distance_pace_and_elevation() {
        let db = db();
        let longest = run_tool(&db, "rank_activities", &json!({"metric": "distance", "order": "desc", "limit": 1})).unwrap();
        assert_eq!(ids(&longest), vec![3]);
        assert_eq!(longest.total_matches, 4);
        let fastest = run_tool(&db, "rank_activities", &json!({"metric": "avg_pace", "order": "asc", "sport": "running", "limit": 2})).unwrap();
        assert_eq!(ids(&fastest), vec![2, 3]);
        let hilliest = run_tool(&db, "rank_activities", &json!({"metric": "elevation_gain", "order": "desc", "limit": 1})).unwrap();
        assert_eq!(ids(&hilliest), vec![3]);
        assert!(hilliest.rows[0]["elevation_gain_m"].as_f64().unwrap() > 390.0);
    }

    #[test]
    fn totals_group_by_month_and_year() {
        let db = db();
        let months = run_tool(&db, "totals_by_period", &json!({"metric": "distance", "period": "month", "sport": "running"})).unwrap();
        let periods: Vec<&str> = months.rows.iter().map(|r| r["period"].as_str().unwrap()).collect();
        assert_eq!(periods, vec!["2025-12", "2026-01", "2026-02"]);
        assert_eq!(months.rows[2]["value"], json!(12.0));
        let years = run_tool(&db, "totals_by_period", &json!({"metric": "count", "period": "year"})).unwrap();
        assert_eq!(years.rows[1]["value"], json!(3.0));
    }

    #[test]
    fn list_filters_by_distance_and_reports_total() {
        let db = db();
        let out = run_tool(&db, "list_activities", &json!({"min_distance_km": 10, "limit": 1})).unwrap();
        assert_eq!(out.total_matches, 2);
        assert_eq!(ids(&out), vec![2]);
    }

    #[test]
    fn results_never_contain_names_or_coordinates() {
        let db = db();
        for (name, input) in [
            ("best_effort", json!({"distance": "1k"})),
            ("rank_activities", json!({"metric": "distance", "order": "desc"})),
            ("totals_by_period", json!({"metric": "count", "period": "year"})),
            ("list_activities", json!({})),
        ] {
            let text = serde_json::to_string(&run_tool(&db, name, &input).unwrap()).unwrap();
            assert!(!text.contains("Secret Town"), "{name} leaked a name");
            assert!(!text.contains("30.5") && !text.contains("97.6"), "{name} leaked coordinates");
            assert!(!text.contains(".fit"), "{name} leaked a file name");
        }
    }

    #[test]
    fn bad_arguments_are_reported_not_guessed() {
        let db = db();
        for (name, input) in [
            ("best_effort", json!({"distance": "3k"})),
            ("rank_activities", json!({"metric": "speed", "order": "desc"})),
            ("rank_activities", json!({"metric": "distance", "order": "desc", "date_from": "last week"})),
            ("list_activities", json!({"colour": "red"})),
            ("delete_everything", json!({})),
        ] {
            assert!(run_tool(&db, name, &input).is_err(), "{name} {input} should fail");
        }
    }

    #[test]
    fn stats_are_recomputed_once_when_the_stats_version_changes() {
        let db = db();
        db.set_setting("stats.version", "1").unwrap();
        assert_eq!(db.ensure_activity_stats().unwrap(), 4, "old version: recompute every activity");
        assert_eq!(db.get_setting("stats.version").unwrap().as_deref(), Some(crate::best_efforts::STATS_VERSION));
        assert_eq!(db.ensure_activity_stats().unwrap(), 0, "current version and complete: nothing to do");
        let mile = run_tool(&db, "best_effort", &json!({"distance": "1mi", "limit": 1})).unwrap();
        assert_eq!(mile.rows[0]["effort_duration_s"], json!(402.3));
    }

    #[test]
    fn stats_are_backfilled_identically_and_removed_with_the_activity() {
        let db = db();
        let before = run_tool(&db, "best_effort", &json!({"distance": "5k"})).unwrap();
        db.with_conn(|c| {
            c.execute_batch("DELETE FROM activity_best_efforts; DELETE FROM activity_stats;")?;
            Ok(())
        })
        .unwrap();
        assert_eq!(db.backfill_activity_stats(false).unwrap(), 4);
        assert_eq!(db.backfill_activity_stats(false).unwrap(), 0, "second run has nothing to do");
        assert_eq!(run_tool(&db, "best_effort", &json!({"distance": "5k"})).unwrap(), before);
        db.delete_activity(2).unwrap();
        let left: i64 = db
            .with_conn(|c| Ok(c.query_row("SELECT COUNT(*) FROM activity_best_efforts WHERE activity_id = 2", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn tool_schemas_are_strict_and_match_the_runner() {
        let defs = tool_definitions();
        let names: Vec<&str> = defs.as_array().unwrap().iter().map(|d| d["name"].as_str().unwrap()).collect();
        assert_eq!(names, TOOL_NAMES);
        for d in defs.as_array().unwrap() {
            let schema = &d["input_schema"];
            assert_eq!(schema["additionalProperties"], json!(false));
            assert_eq!(schema["required"].as_array().unwrap().len(), schema["properties"].as_object().unwrap().len());
        }
    }
}
