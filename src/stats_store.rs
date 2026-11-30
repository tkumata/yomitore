use crate::{
    models::{EvaluationScores, MigrationResult},
    stats::TrainingStats,
};
use jiff::Timestamp;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    mem::DropGuard,
    path::{Path, PathBuf},
};

fn stats_path() -> io::Result<PathBuf> {
    let directory =
        dirs::config_dir().ok_or_else(|| io::Error::other("設定ディレクトリが見つかりません。"))?;
    Ok(directory.join("yomitore").join("stats.json"))
}

pub fn load() -> io::Result<TrainingStats> {
    load_at(&stats_path()?)
}

fn load_at(path: &Path) -> io::Result<TrainingStats> {
    match load_from(path) {
        Err(error) if error.kind() == io::ErrorKind::InvalidData => migrate_at(path),
        result => result,
    }
}

fn load_from(path: &Path) -> io::Result<TrainingStats> {
    let mut stats = match read_history(path)? {
        Some(contents) => parse_history(&contents)?,
        None => TrainingStats::default(),
    };
    stats.restore_derived_state(Timestamp::now());
    Ok(stats)
}

fn read_history(path: &Path) -> io::Result<Option<Vec<u8>>> {
    // Check the directory entry first, so a concurrent first save cannot look
    // like a dangling symlink after a read reports NotFound.
    match fs::symlink_metadata(path) {
        Ok(_) => fs::read(path).map(Some),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn parse_history<T: serde::de::DeserializeOwned>(contents: &[u8]) -> io::Result<T> {
    serde_json::from_slice(contents)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn migrate_at(path: &Path) -> io::Result<TrainingStats> {
    let target = path.canonicalize()?;
    let _lock = lock_history(&target)?;
    let contents = fs::read(&target)?;
    let TrainingStats {
        results,
        badges,
        current_streak,
        buddy,
        last_training_date,
    } = parse_history::<TrainingStats<MigrationResult>>(&contents)?;
    let needs_migration = results
        .iter()
        .any(|result| !matches!(result, MigrationResult::Current(_)));
    let mut stats = TrainingStats {
        results: results
            .into_iter()
            .map(MigrationResult::into_current)
            .collect(),
        badges,
        current_streak,
        buddy,
        last_training_date,
    };
    if needs_migration {
        let updated = serde_json::to_vec_pretty(&stats)?;
        backup_history(&target.with_added_extension("pre-v3"), &contents)?;
        write_history(&target, &updated, WriteMode::Replace)?;
    }
    stats.restore_derived_state(Timestamp::now());
    Ok(stats)
}

fn backup_history(path: &Path, contents: &[u8]) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            write_history(path, contents, WriteMode::Create)
        }
        Err(error) => Err(error),
        Ok(metadata) if metadata.is_file() && fs::read(path)? == contents => Ok(()),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "成績履歴のバックアップを上書きできません: {}",
                path.display()
            ),
        )),
    }
}

pub fn record(evaluation: &EvaluationScores) -> io::Result<TrainingStats> {
    record_at(&stats_path()?, evaluation)
}

fn record_at(path: &Path, evaluation: &EvaluationScores) -> io::Result<TrainingStats> {
    let target = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_symlink() => Some(path.canonicalize()?),
        Ok(_) => None,
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let path = target.as_deref().unwrap_or(path);
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("成績履歴の保存先が不正です。"))?;
    fs::create_dir_all(parent)?;
    let _lock = lock_history(path)?;

    let mut stats = load_from(path)?;
    stats.add_evaluation(evaluation.clone());
    write_history(
        path,
        &serde_json::to_vec_pretty(&stats)?,
        WriteMode::Replace,
    )?;
    Ok(stats)
}

fn lock_history(path: &Path) -> io::Result<File> {
    // Keep the lock file in place so every writer locks the same file across replacements.
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_added_extension("lock"))?;
    lock.lock()?;
    Ok(lock)
}

#[derive(Clone, Copy)]
enum WriteMode {
    Create,
    Replace,
}

fn write_history(path: &Path, contents: &[u8], mode: WriteMode) -> io::Result<()> {
    let temporary = path.with_added_extension(format!("{}.tmp", rand::random::<u64>()));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&temporary)?;
    let cleanup = DropGuard::new(&temporary, |path| {
        if let Err(error) = fs::remove_file(path) {
            let _ = writeln!(
                io::stderr(),
                "成績履歴の一時ファイルを削除できませんでした: {error}"
            );
        }
    });
    {
        let mut file = file;
        file.write_all(contents)?;
        file.sync_all()?;
    }
    match mode {
        // Publish a complete backup without overwriting a file created outside the lock.
        WriteMode::Create => fs::hard_link(&temporary, path)?,
        WriteMode::Replace => {
            fs::rename(&temporary, path)?;
            DropGuard::dismiss(cleanup);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> io::Result<DropGuard<PathBuf, impl FnOnce(PathBuf)>> {
        let path = std::env::temp_dir().join(format!("yomitore-stats-{}", rand::random::<u64>()));
        fs::create_dir(&path)?;
        Ok(DropGuard::new(path, |path| {
            let _ = fs::remove_dir_all(path);
        }))
    }

    fn scores() -> EvaluationScores {
        use crate::evaluation::{JevEvaluation, Judgment};

        EvaluationScores {
            scores: JevEvaluation {
                explicit_information: 4.0,
                overall_meaning: 4.0,
                relationships: 4.0,
                critical_error: 0.0,
            },
            total_score: 100,
            judgment: Judgment::Excellent,
            improvements: ["改善1".into(), "改善2".into(), "改善3".into()],
        }
    }

    fn mixed_history(now: Timestamp) -> io::Result<Vec<u8>> {
        use serde_json::json;

        let legacy = json!({
            "appropriate": true, "importance": 4, "conciseness": 5, "accuracy": 3,
            "improvement1": "a", "improvement2": "b", "improvement3": "c",
            "overall_passed": true
        });
        let summary = json!({
            "scores": {
                "faithfulness": 4.0, "coverage": 4.0, "relevance": 4.0,
                "conciseness": 3.0, "clarity": 4.0, "critical_error": 0.5
            },
            "total_score": 82, "judgment": "review", "improvements": ["a", "b", "c"]
        });
        let mut good_summary = summary.clone();
        *good_summary
            .get_mut("judgment")
            .ok_or_else(|| io::Error::other("missing judgment fixture"))? = json!("good");
        Ok(serde_json::to_vec(&json!({
            "results": [
                {"timestamp": now, "passed": true},
                {"timestamp": now, "passed": false, "evaluation": legacy},
                {"timestamp": now, "evaluation_version": "v2", "evaluation": summary},
                {"timestamp": now, "evaluation_version": "v2",
                 "evaluation": good_summary},
                {"timestamp": now, "evaluation_version": "v3", "evaluation": scores()},
            ],
            "pet": {"level": 2, "exp": 1},
            "badges": [{"badge_type": {"ConsecutiveStreak": 5}, "earned_at": now}],
            "last_training_date": now,
        }))?)
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn mixed_history_migrates_once_and_preserves_original_and_counts() -> io::Result<()> {
        use crate::evaluation::Outcome;
        use crate::stats_analysis::get_recent_evaluation_summary;
        use jiff::tz::TimeZone;
        use serde_json::{Value, json};

        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        let backup = path.with_added_extension("pre-v3");
        let now = Timestamp::now();
        let original = mixed_history(now)?;
        fs::write(&path, &original)?;

        assert!(record_at(&path, &scores()).is_err());
        assert_eq!(fs::read(&path)?, original);
        let migrated = load_at(&path)?;
        assert_eq!(fs::read(&backup)?, original);

        let updated = fs::read(&path)?;
        let saved: Value = serde_json::from_slice(&updated)?;
        for index in 0..migrated.results.len() {
            assert_eq!(
                saved.pointer(&format!("/results/{index}/evaluation_version")),
                Some(&json!("v3"))
            );
        }
        for (index, outcome) in ["pass", "fail", "review", "good"].into_iter().enumerate() {
            assert_eq!(
                saved.pointer(&format!("/results/{index}/outcome")),
                Some(&json!(outcome))
            );
            assert!(
                saved
                    .pointer(&format!("/results/{index}/evaluation"))
                    .is_none()
            );
        }
        assert_eq!(
            saved.pointer("/results/4/evaluation"),
            Some(&json!(scores()))
        );
        assert_eq!(saved.get("buddy"), Some(&json!({"level": 2, "exp": 1})));
        assert_eq!(
            saved.pointer("/badges/0/badge_type"),
            Some(&json!({"ConsecutiveStreak": 5}))
        );
        assert!(
            migrated
                .results
                .iter()
                .all(|result| result.timestamp == now)
        );
        let outcomes: Vec<_> = migrated
            .results
            .iter()
            .map(crate::models::TrainingResult::outcome)
            .collect();
        assert_eq!(
            outcomes,
            [
                Outcome::Pass,
                Outcome::Fail,
                Outcome::Review,
                Outcome::Pass,
                Outcome::Pass
            ]
        );
        assert_eq!(load_at(&path)?.results.len(), 5);
        assert_eq!(fs::read(&path)?, updated);

        record_at(&path, &scores())?;
        let loaded = load_from(&path)?;
        assert_eq!(loaded.results.len(), 6);
        assert_eq!(loaded.current_streak, 3);
        assert_eq!(loaded.buddy.exp, 2);
        assert_eq!(fs::read(backup)?, original);

        let zone = TimeZone::UTC;
        let day = zone.to_datetime(now).date();
        let today = zone.to_datetime(Timestamp::now()).date();
        let score_count = |stats: &TrainingStats| {
            get_recent_evaluation_summary(&stats.results, 2, today, &zone).count
        };
        assert_eq!(score_count(&migrated), 1);
        assert_eq!(score_count(&loaded), 2);
        let daily = migrated.get_daily_stats(2, today, &zone);
        assert_eq!(
            daily
                .get(&day)
                .map(|counts| (counts.correct, counts.incorrect, counts.review)),
            Some((3, 1, 1))
        );
        let weekly = loaded.get_weekly_stats(1, now);
        assert_eq!(
            weekly.first().map(|week| (
                week.counts.correct,
                week.counts.incorrect,
                week.counts.review
            )),
            Some((4, 1, 1))
        );
        Ok(())
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn migration_rejects_backup_conflicts_and_reuses_identical_backup() -> io::Result<()> {
        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        let backup = path.with_added_extension("pre-v3");
        let original = br#"{"results":[{"timestamp":"2026-11-30T00:00:00Z","passed":true}]}"#;
        assert!(load_at(&path)?.results.is_empty());
        assert_eq!(fs::read_dir(&*dir)?.count(), 0);

        fs::write(&path, original)?;
        fs::create_dir(&backup)?;
        assert!(load_at(&path).is_err());
        assert_eq!(fs::read(&path)?, original);
        fs::remove_dir(&backup)?;
        fs::write(&backup, b"different backup")?;
        assert!(load_at(&path).is_err());
        assert_eq!(fs::read(&path)?, original);
        assert_eq!(fs::read(&backup)?, b"different backup");

        fs::write(&backup, original)?;
        assert_eq!(load_at(&path)?.results.len(), 1);
        assert_eq!(load_from(&path)?.results.len(), 1);
        assert_eq!(fs::read(backup)?, original);
        Ok(())
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn publishing_a_backup_cannot_replace_an_existing_file() -> io::Result<()> {
        let dir = temp_dir()?;
        let backup = dir.join("stats.json.pre-v3");
        fs::write(&backup, b"existing")?;

        assert!(matches!(
            write_history(&backup, b"original", WriteMode::Create),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists
        ));
        assert_eq!(fs::read(backup)?, b"existing");
        assert_eq!(fs::read_dir(&*dir)?.count(), 1);
        Ok(())
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn reads_existing_v3_metadata_without_accepting_a_corrupt_evaluation() -> io::Result<()> {
        use serde_json::json;

        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        let mut history = json!({"results": [{
            "timestamp": Timestamp::now(),
            "evaluation_version": "v3",
            "metadata": "existing metadata",
            "evaluation": scores(),
        }]});
        let original = serde_json::to_vec(&history)?;
        fs::write(&path, &original)?;
        assert_eq!(load_at(&path)?.results.len(), 1);
        assert_eq!(fs::read(&path)?, original);

        let record = history
            .pointer_mut("/results/0")
            .and_then(serde_json::Value::as_object_mut)
            .ok_or_else(|| io::Error::other("missing v3 fixture record"))?;
        record.remove("metadata");
        record.insert("outcome".into(), json!("pass"));
        record.insert("evaluation".into(), json!(null));
        let invalid = serde_json::to_vec(&history)?;
        fs::write(&path, &invalid)?;

        assert!(matches!(load_at(&path), Err(error) if error.kind() == io::ErrorKind::InvalidData));
        assert_eq!(fs::read(&path)?, invalid);
        assert!(!path.with_added_extension("pre-v3").exists());
        Ok(())
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn invalid_weighted_history_cannot_be_overwritten() -> io::Result<()> {
        use serde_json::json;

        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        record_at(&path, &scores())?;
        let saved: serde_json::Value = serde_json::from_slice(&fs::read(&path)?)?;
        for (field, invalid) in [
            ("/results/0/evaluation_version", json!("v4")),
            ("/results/0/evaluation_version", json!("v2")),
            ("/results/0/evaluation/scores/overall_meaning", json!(4.1)),
            ("/results/0/evaluation/scores/critical_error", json!(-0.1)),
            ("/results/0/evaluation/judgment", json!(false)),
        ] {
            let mut malformed = saved.clone();
            *malformed
                .pointer_mut(field)
                .ok_or_else(|| io::Error::other("missing v3 fixture field"))? = invalid;
            let contents = serde_json::to_vec(&malformed)?;
            fs::write(&path, &contents)?;
            assert!(
                matches!(record_at(&path, &scores()), Err(error) if error.kind() == io::ErrorKind::InvalidData)
            );
            assert!(
                matches!(load_at(&path), Err(error) if error.kind() == io::ErrorKind::InvalidData)
            );
            assert_eq!(fs::read(&path)?, contents);
            assert!(!path.with_added_extension("pre-v3").exists());
        }
        Ok(())
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn preserves_corrupted_history_at_load_and_record() -> io::Result<()> {
        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        fs::write(&path, b"{")?;

        assert!(matches!(load_at(&path), Err(error) if error.kind() == io::ErrorKind::InvalidData));
        assert!(
            matches!(record_at(&path, &scores()), Err(error) if error.kind() == io::ErrorKind::InvalidData)
        );
        assert_eq!(fs::read(&path)?, b"{");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn dangling_history_symlink_returns_a_load_error() -> io::Result<()> {
        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        std::os::unix::fs::symlink(dir.join("missing.json"), &path)?;

        match load_at(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
            Ok(_) => Err(io::Error::other(
                "リンク切れの履歴が新規履歴として扱われました。",
            )),
        }
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn concurrent_startups_migrate_once_and_keep_both_new_results() -> io::Result<()> {
        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        let now = Timestamp::now();
        fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({
                "results": [{"timestamp": now, "passed": true}]
            }))?,
        )?;
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let record = || {
                start.wait();
                load_at(&path)?;
                record_at(&path, &scores()).map(|_| ())
            };
            let first = scope.spawn(record);
            record()?;
            first
                .join()
                .map_err(|_| io::Error::other("成績の保存スレッドが異常終了しました。"))?
        })?;

        let stats = load_from(&path)?;
        assert_eq!(stats.results.len(), 3);
        assert_eq!(stats.current_streak, 3);
        assert_eq!(stats.buddy.exp, 2);
        Ok(())
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn failed_replacement_cleans_temporary_file_and_retry_records_once() -> io::Result<()> {
        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        fs::create_dir(&path)?;
        let witness = path.join("keep");
        fs::write(&witness, b"existing")?;

        assert!(write_history(&path, b"new", WriteMode::Replace).is_err());
        assert_eq!(fs::read(&witness)?, b"existing");
        assert_eq!(fs::read_dir(&*dir)?.count(), 1);

        fs::remove_file(witness)?;
        fs::remove_dir(&path)?;
        let stats = record_at(&path, &scores())?;
        assert_eq!(stats.results.len(), 1);
        assert_eq!(load_from(&path)?.results.len(), 1);
        Ok(())
    }
}
