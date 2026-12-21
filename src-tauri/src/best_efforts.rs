//! Per-activity statistics used by the Ask panel: best efforts (fastest stretch of a set distance
//! inside an activity) and elevation gain. Pure functions over an activity's readings.

use serde::Serialize;

/// Distances tracked as best efforts, shortest first: (key used by the API and UI, metres).
pub const EFFORT_DISTANCES: [(&str, f64); 9] = [
    ("400m", 400.0),
    ("1k", 1_000.0),
    ("1mi", 1_609.344),
    ("5k", 5_000.0),
    ("10k", 10_000.0),
    ("15k", 15_000.0),
    ("10mi", 16_093.44),
    ("half", 21_097.5),
    ("marathon", 42_195.0),
];

/// Bump when the stored statistics change (new distances, new fields), so every activity is
/// recomputed once at the next startup.
pub const STATS_VERSION: &str = "3";

/// Altitude must move this far from the last turning point before it counts, which filters out
/// barometer and GPS noise on flat ground.
const ELEVATION_NOISE_M: f64 = 2.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BestEffort {
    pub key: &'static str,
    pub distance_m: f64,
    /// Elapsed seconds for the fastest stretch (pauses inside the stretch count, as on a watch).
    pub duration_s: f64,
    /// Seconds from the activity's first reading to where the stretch starts and ends.
    pub start_offset_s: f64,
    pub end_offset_s: f64,
}

/// One reading reduced to what the statistics need.
#[derive(Debug, Clone, Copy)]
pub struct Sample {
    pub timestamp_ms: i64,
    pub distance_m: Option<f64>,
    pub altitude_m: Option<f64>,
    pub heart_rate: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ActivityStats {
    pub elevation_gain_m: Option<f64>,
    pub avg_heart_rate: Option<f64>,
    pub max_heart_rate: Option<i64>,
    pub efforts: Vec<BestEffort>,
}

/// Fastest believable speed for a sport. GPS glitches can add tens of metres in one second;
/// any step faster than this adds no distance to best efforts (activity totals are unchanged).
fn max_speed_m_s(sport: &str) -> f64 {
    let s = sport.to_lowercase();
    if s.contains("run") || s.contains("walk") || s.contains("hik") {
        10.0 // faster than 400 m world-record pace
    } else {
        40.0
    }
}

/// Computes statistics assuming a run; tests use this. The database passes the real sport.
#[cfg(test)]
pub fn compute(samples: &[Sample]) -> ActivityStats {
    compute_for_sport(samples, "running")
}

/// Computes every statistic for one activity. `samples` may be in any order.
pub fn compute_for_sport(samples: &[Sample], sport: &str) -> ActivityStats {
    let mut sorted: Vec<Sample> = samples.to_vec();
    sorted.sort_by_key(|s| s.timestamp_ms);

    let track: Vec<(i64, f64)> = monotonic_distance(&sorted, max_speed_m_s(sport));
    let efforts = EFFORT_DISTANCES
        .iter()
        .filter_map(|(key, d)| best_effort(&track, key, *d))
        .collect();

    let hr: Vec<i64> = sorted.iter().filter_map(|s| s.heart_rate).filter(|h| *h > 0).collect();
    ActivityStats {
        elevation_gain_m: elevation_gain(sorted.iter().filter_map(|s| s.altitude_m)),
        avg_heart_rate: (!hr.is_empty()).then(|| hr.iter().sum::<i64>() as f64 / hr.len() as f64),
        max_heart_rate: hr.iter().copied().max(),
        efforts,
    }
}

/// Keeps readings that have a distance and builds a cleaned cumulative distance: it never goes
/// backwards (devices occasionally report a smaller value after a GPS correction), and no step
/// adds more than `max_speed` allows for its time gap (GPS jumps).
fn monotonic_distance(sorted: &[Sample], max_speed: f64) -> Vec<(i64, f64)> {
    let mut out: Vec<(i64, f64)> = Vec::with_capacity(sorted.len());
    let mut raw_max = f64::MIN;
    let mut cleaned = 0.0;
    for s in sorted {
        let Some(d) = s.distance_m.filter(|d| d.is_finite()) else { continue };
        if let Some(&(prev_t, _)) = out.last() {
            let step = (d - raw_max).max(0.0);
            let allowed = max_speed * (s.timestamp_ms - prev_t).max(0) as f64 / 1000.0;
            cleaned += step.min(allowed);
        } else {
            cleaned = d;
        }
        raw_max = raw_max.max(d);
        out.push((s.timestamp_ms, cleaned));
    }
    out
}

/// Fastest stretch covering at least `target_m`, using a two-pointer scan (O(n)). The stretch
/// start is interpolated between readings so the result does not depend on the recording rate.
fn best_effort(track: &[(i64, f64)], key: &'static str, target_m: f64) -> Option<BestEffort> {
    let first = track.first()?;
    if track.last()?.1 - first.1 < target_m {
        return None;
    }
    let mut best: Option<(f64, f64, f64)> = None; // (duration_s, start_ms, end_ms)
    let mut i = 0usize;
    for j in 1..track.len() {
        let (tj, dj) = track[j];
        // Move i forward while the stretch from i+1 still covers the target.
        while i + 1 < j && dj - track[i + 1].1 >= target_m {
            i += 1;
        }
        let (ti, di) = track[i];
        if dj - di < target_m {
            continue;
        }
        // Interpolate the exact point where the stretch starts, between readings i and i+1.
        let start_d = dj - target_m;
        let start_ms = match track.get(i + 1) {
            Some(&(tn, dn)) if dn > di && start_d > di => {
                ti as f64 + (tn - ti) as f64 * ((start_d - di) / (dn - di)).min(1.0)
            }
            _ => ti as f64,
        };
        let duration_s = (tj as f64 - start_ms) / 1000.0;
        if duration_s > 0.0 && best.map_or(true, |(b, _, _)| duration_s < b) {
            best = Some((duration_s, start_ms, tj as f64));
        }
    }
    let t0 = first.0 as f64;
    best.map(|(duration_s, start_ms, end_ms)| BestEffort {
        key,
        distance_m: target_m,
        duration_s,
        start_offset_s: (start_ms - t0) / 1000.0,
        end_offset_s: (end_ms - t0) / 1000.0,
    })
}

/// Total climb with a hysteresis threshold, so small up-and-down jitter adds nothing.
fn elevation_gain(altitudes: impl Iterator<Item = f64>) -> Option<f64> {
    let mut reference: Option<f64> = None;
    let mut gain = 0.0;
    for alt in altitudes.filter(|a| a.is_finite()) {
        match reference {
            None => reference = Some(alt),
            Some(r) if alt - r >= ELEVATION_NOISE_M => {
                gain += alt - r;
                reference = Some(alt);
            }
            Some(r) if r - alt >= ELEVATION_NOISE_M => reference = Some(alt),
            _ => {}
        }
    }
    reference.map(|_| gain)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One reading per second at the given speeds (m/s), one speed per second.
    fn run(speeds: &[f64]) -> Vec<Sample> {
        let mut d = 0.0;
        let mut out = vec![Sample { timestamp_ms: 0, distance_m: Some(0.0), altitude_m: None, heart_rate: None }];
        for (i, v) in speeds.iter().enumerate() {
            d += v;
            out.push(Sample { timestamp_ms: (i as i64 + 1) * 1000, distance_m: Some(d), altitude_m: None, heart_rate: None });
        }
        out
    }

    fn effort<'a>(s: &'a ActivityStats, key: &str) -> Option<&'a BestEffort> {
        s.efforts.iter().find(|e| e.key == key)
    }

    #[test]
    fn constant_pace_gives_exact_times() {
        // 4 m/s for 3,000 s = 12 km.
        let stats = compute(&run(&vec![4.0; 3000]));
        assert!((effort(&stats, "1k").unwrap().duration_s - 250.0).abs() < 1e-6);
        assert!((effort(&stats, "5k").unwrap().duration_s - 1250.0).abs() < 1e-6);
        assert!((effort(&stats, "10k").unwrap().duration_s - 2500.0).abs() < 1e-6);
        assert!(effort(&stats, "half").is_none(), "12 km cannot hold a half marathon");
    }

    #[test]
    fn gps_jumps_do_not_create_impossible_records() {
        // Steady 4 m/s, but at 200 s the GPS jumps 120 m in one second (as seen in real files).
        let mut speeds = vec![4.0; 600];
        speeds[200] = 120.0;
        let stats = compute_for_sport(&run(&speeds), "running");
        let quarter = effort(&stats, "400m").unwrap();
        assert!(quarter.duration_s >= 40.0, "400 m in {} s is impossible; the jump must be capped", quarter.duration_s);
        // A 30 m/s step is believable on a bike but not on foot: kept for cycling, capped for running.
        speeds[200] = 30.0;
        let ride = effort(&compute_for_sport(&run(&speeds), "cycling"), "400m").unwrap().duration_s;
        let jog = effort(&compute_for_sport(&run(&speeds), "running"), "400m").unwrap().duration_s;
        assert!((ride - 93.5).abs() < 1e-6, "cycling keeps the 30 m step, got {ride}");
        assert!((jog - 98.5).abs() < 1e-6, "running caps it at 10 m, got {jog}");
    }

    #[test]
    fn mile_and_ten_mile_distances_use_exact_lengths() {
        // 4 m/s for 5,000 s = 20 km: every distance up to 10 miles fits, the half does not.
        let stats = compute(&run(&vec![4.0; 5000]));
        let keys: Vec<&str> = stats.efforts.iter().map(|e| e.key).collect();
        assert_eq!(keys, vec!["400m", "1k", "1mi", "5k", "10k", "15k", "10mi"]);
        assert!((effort(&stats, "1mi").unwrap().duration_s - 402.336).abs() < 1e-6);
        assert!((effort(&stats, "10mi").unwrap().duration_s - 4023.36).abs() < 1e-6);
        assert!((effort(&stats, "400m").unwrap().duration_s - 100.0).abs() < 1e-6);
    }

    #[test]
    fn start_is_interpolated_between_readings() {
        // At 3 m/s, 1 km takes 333.33 s, which falls between one-second readings.
        let one_k = compute(&run(&vec![3.0; 600])).efforts.into_iter().find(|e| e.key == "1k").unwrap();
        assert!((one_k.duration_s - 1000.0 / 3.0).abs() < 1e-6, "got {}", one_k.duration_s);
    }

    #[test]
    fn negative_split_finds_the_fast_second_half() {
        // 5 km at 3 m/s, then 5 km at 5 m/s: the best 5k is the second half, 1,000 s.
        let mut speeds = vec![3.0; 5000 / 3 + 1];
        speeds.extend(vec![5.0; 1000]);
        let stats = compute(&run(&speeds));
        let five = effort(&stats, "5k").unwrap();
        assert!((five.duration_s - 1000.0).abs() < 1.0, "got {}", five.duration_s);
        assert!(five.start_offset_s > 1600.0, "stretch should start in the second half");
    }

    #[test]
    fn a_pause_inside_the_stretch_counts_as_elapsed_time() {
        // 600 m, stand still 100 s, 600 m, all at 4 m/s when moving.
        let mut speeds = vec![4.0; 150];
        speeds.extend(vec![0.0; 100]);
        speeds.extend(vec![4.0; 150]);
        let one_k = compute(&run(&speeds)).efforts.into_iter().find(|e| e.key == "1k").unwrap();
        assert!((one_k.duration_s - 350.0).abs() < 1e-6, "got {}", one_k.duration_s);
    }

    #[test]
    fn readings_out_of_order_or_missing_distance_are_handled() {
        let mut samples = run(&vec![4.0; 400]);
        samples.reverse();
        samples[10].distance_m = None;
        let stats = compute(&samples);
        assert!((effort(&stats, "1k").unwrap().duration_s - 250.0).abs() < 1e-6);
    }

    #[test]
    fn too_short_or_empty_activities_have_no_efforts() {
        assert!(compute(&run(&vec![4.0; 90])).efforts.is_empty(), "360 m is shorter than every distance");
        assert_eq!(compute(&[]), ActivityStats::default());
    }

    #[test]
    fn elevation_gain_ignores_jitter_and_counts_real_climbs() {
        let alts = [100.0, 101.0, 100.0, 101.5, 100.5, 110.0, 105.0, 120.0];
        // Jitter under 2 m adds nothing; then +10 (to 110), drop to 105, +15 (to 120) = 25 m.
        assert_eq!(elevation_gain(alts.into_iter()), Some(25.0));
        assert_eq!(elevation_gain(std::iter::empty()), None);
    }

    #[test]
    fn heart_rate_average_and_max_skip_zero_readings() {
        let mut samples = run(&[4.0, 4.0, 4.0]);
        for (s, hr) in samples.iter_mut().zip([0, 140, 150, 160]) {
            s.heart_rate = Some(hr);
        }
        let stats = compute(&samples);
        assert_eq!(stats.avg_heart_rate, Some(150.0));
        assert_eq!(stats.max_heart_rate, Some(160));
    }
}
