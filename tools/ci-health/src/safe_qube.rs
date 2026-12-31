//! `ci-health --safe-qube`: load the nightly safe-qube sweep (`/host-data/safe-qube/nightly/<day>/`)
//! into gh-traffic-db for the Grafana "Safe Qube" dashboard.
//! One row per report, plus every critical/high finding (what to fix, not just a number).

use std::path::Path;

use postgres::Client;
use serde_json::Value;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS safe_qube_report (
  day DATE NOT NULL, kind TEXT NOT NULL, name TEXT NOT NULL, version TEXT NOT NULL,
  score DOUBLE PRECISION NOT NULL, passed BOOLEAN NOT NULL,
  critical INT NOT NULL, high INT NOT NULL, medium INT NOT NULL, low INT NOT NULL,
  not_evaluated TEXT NOT NULL, warnings INT NOT NULL,
  PRIMARY KEY (day, kind, name));
CREATE TABLE IF NOT EXISTS safe_qube_finding (
  day DATE NOT NULL, kind TEXT NOT NULL, name TEXT NOT NULL, category TEXT NOT NULL,
  severity TEXT NOT NULL, rule_id TEXT NOT NULL, path TEXT NOT NULL, title TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS safe_qube_finding_day ON safe_qube_finding (day);";

/// `kind-name.json` → (kind, name).
fn split_name(file: &str) -> Option<(&str, &str)> {
    let stem = file.strip_suffix(".json")?;
    let (kind, name) = stem.split_once('-')?;
    matches!(kind, "source" | "image" | "history" | "dast").then_some((kind, name))
}

fn int(v: &Value, k: &str) -> i32 {
    v.get(k)
        .and_then(Value::as_i64)
        .and_then(|x| i32::try_from(x).ok())
        .unwrap_or(0)
}

/// Loads every report in `dir` for `day`; replaces that day's rows (re-runs are idempotent).
///
/// # Errors
///
/// Database errors.
pub fn load(db: &mut Client, dir: &Path, day: &str) -> Res<usize> {
    db.batch_execute(SCHEMA)?;
    let mut tx = db.transaction()?;
    tx.execute(
        "DELETE FROM safe_qube_report WHERE day = $1::text::date",
        &[&day],
    )?;
    tx.execute(
        "DELETE FROM safe_qube_finding WHERE day = $1::text::date",
        &[&day],
    )?;
    let mut n = 0;
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.filter_map(Result::ok).collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for e in entries {
        let file = e.file_name().to_string_lossy().to_string();
        let Some((kind, name)) = split_name(&file) else {
            continue;
        };
        let Ok(r) = serde_json::from_str::<Value>(&std::fs::read_to_string(e.path())?) else {
            eprintln!("safe-qube: {file} is not a report, skipped");
            continue;
        };
        let counts = r.get("counts").cloned().unwrap_or_default();
        let cats = r
            .get("categories")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let not_evaluated: Vec<String> = cats
            .iter()
            .filter(|c| c.get("status").and_then(Value::as_str) == Some("not-evaluated"))
            .filter_map(|c| {
                c.get("category")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .filter(|c| kind != "source" || c != "image")
            .collect();
        let warnings = r
            .get("warnings")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        tx.execute(
            "INSERT INTO safe_qube_report VALUES ($1::text::date,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)",
            &[
                &day,
                &kind,
                &name,
                &r.get("version").and_then(Value::as_str).unwrap_or("?"),
                &r.get("score").and_then(Value::as_f64).unwrap_or(0.0),
                &r.get("passed").and_then(Value::as_bool).unwrap_or(false),
                &int(&counts, "critical"),
                &int(&counts, "high"),
                &int(&counts, "medium"),
                &int(&counts, "low"),
                &not_evaluated.join(","),
                &i32::try_from(warnings).unwrap_or(i32::MAX),
            ],
        )?;
        for c in &cats {
            for f in c
                .get("findings")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let sev = f.get("severity").and_then(Value::as_str).unwrap_or("");
                if !matches!(sev, "critical" | "high") {
                    continue;
                }
                let s = |k: &str| f.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                tx.execute(
                    "INSERT INTO safe_qube_finding VALUES ($1::text::date,$2,$3,$4,$5,$6,$7,$8)",
                    &[
                        &day,
                        &kind,
                        &name,
                        &s("category"),
                        &sev,
                        &s("rule_id"),
                        &s("path"),
                        &s("title"),
                    ],
                )?;
            }
        }
        n += 1;
    }
    tx.commit()?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_file_names() {
        assert_eq!(
            split_name("source-arcana-cloud-rust.json"),
            Some(("source", "arcana-cloud-rust"))
        );
        assert_eq!(
            split_name("dast-arcana-cloud-rust.json"),
            Some(("dast", "arcana-cloud-rust"))
        );
        assert_eq!(
            split_name("history-arcana-ios.json"),
            Some(("history", "arcana-ios"))
        );
        assert_eq!(
            split_name("image-rust-app.json"),
            Some(("image", "rust-app"))
        );
        assert_eq!(split_name("notes.txt"), None);
        assert_eq!(split_name("other-x.json"), None);
    }
}
