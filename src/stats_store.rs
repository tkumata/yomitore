use crate::{
    models::{MigrationResult, TrainingResult},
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
    load_at(&stats_path()?, Timestamp::now())
}

fn load_at(path: &Path, now: Timestamp) -> io::Result<TrainingStats> {
    let mut stats = match read_current(path) {
        Ok(stats) if stats.badges_expired(now) => update_at_startup(path, now)?,
        Err(error) if error.kind() == io::ErrorKind::InvalidData => update_at_startup(path, now)?,
        result => result?,
    };
    stats.restore_derived_state(now);
    Ok(stats)
}

fn read_current(path: &Path) -> io::Result<TrainingStats> {
    match read_history(path)? {
        Some(contents) => parse_history(&contents),
        None => Ok(TrainingStats::default()),
    }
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

fn update_at_startup(path: &Path, now: Timestamp) -> io::Result<TrainingStats> {
    let target = path.canonicalize()?;
    let _lock = lock_history(&target)?;
    let contents = fs::read(&target)?;
    let TrainingStats {
        results,
        badges,
        current_streak,
        buddy,
        buddy_growth_updated,
        last_training_date,
        badges_reset_at,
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
        buddy_growth_updated,
        last_training_date,
        badges_reset_at,
    };
    let reset = stats.badges_expired(now);
    if reset {
        stats.reset_badges(now);
    }
    stats.update_buddy_growth();
    if needs_migration || reset {
        stats.refresh_badges();
        let updated = serde_json::to_vec_pretty(&stats)?;
        if needs_migration {
            backup_history(&target.with_added_extension("pre-v3"), &contents)?;
        }
        write_history(&target, &updated, WriteMode::Replace)?;
    }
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

pub fn record(result: &TrainingResult) -> io::Result<TrainingStats> {
    record_at(&stats_path()?, result)
}

pub fn reset() -> io::Result<TrainingStats> {
    reset_at(&stats_path()?)
}

fn linked_history_target(path: &Path) -> io::Result<Option<PathBuf>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_symlink() => path.canonicalize().map(Some),
        Ok(_) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn reset_at(path: &Path) -> io::Result<TrainingStats> {
    let linked_target = linked_history_target(path)?;
    let target = linked_target.as_deref().unwrap_or(path);
    if linked_target.is_some() {
        if !fs::symlink_metadata(target)?.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "成績履歴のリンク先は通常のファイルではありません。",
            ));
        }
        parse_history::<TrainingStats<MigrationResult>>(&fs::read(target)?)?;
    }
    let _lock = prepare_history_write(target)?;
    let stats = TrainingStats::default();
    let empty_history = serde_json::to_vec_pretty(&stats)?;

    remove_history_backup(target)?;
    if linked_target.is_some()
        && !path
            .with_added_extension("pre-v3")
            .canonicalize()
            .is_ok_and(|backup| backup == target)
    {
        remove_history_backup(path)?;
    }
    write_history(target, &empty_history, WriteMode::Replace)?;
    Ok(stats)
}

fn remove_history_backup(path: &Path) -> io::Result<()> {
    match fs::remove_file(path.with_added_extension("pre-v3")) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn record_at(path: &Path, result: &TrainingResult) -> io::Result<TrainingStats> {
    let target = linked_history_target(path)?;
    let path = target.as_deref().unwrap_or(path);
    let _lock = prepare_history_write(path)?;

    let mut stats = read_current(path)?;
    let now = Timestamp::now();
    stats.add_result(result.clone(), now);
    write_history(
        path,
        &serde_json::to_vec_pretty(&stats)?,
        WriteMode::Replace,
    )?;
    Ok(stats)
}

fn prepare_history_write(path: &Path) -> io::Result<File> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("成績履歴の保存先が不正です。"))?;
    fs::create_dir_all(parent)?;
    lock_history(path)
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
    use crate::models::{EvaluationScores, RecordedOutcome};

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

    fn evaluated_at(timestamp: Timestamp) -> TrainingResult {
        TrainingResult::new(
            timestamp,
            400,
            RecordedOutcome::Evaluated {
                evaluation: scores(),
            },
        )
    }

    fn load_now(path: &Path) -> io::Result<TrainingStats> {
        load_at(path, Timestamp::now())
    }

    fn record_score(path: &Path) -> io::Result<TrainingStats> {
        record_at(path, &evaluated_at(Timestamp::now()))
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn reset_clears_saved_results_and_backup_and_allows_recording_again() -> io::Result<()> {
        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        let backup = path.with_added_extension("pre-v3");
        let config = dir.join("config.toml");
        fs::write(&config, b"settings")?;
        for _ in 0..5 {
            record_score(&path)?;
        }
        fs::copy(&path, &backup)?;
        let before = load_now(&path)?;
        assert_eq!(before.results.len(), 5);
        assert!(!before.badges.is_empty());
        assert_eq!((before.buddy.level, before.buddy.exp), (1, 5));

        let empty = reset_at(&path)?;
        assert!(empty.results.is_empty());
        let reloaded = load_now(&path)?;
        assert_reset_stats(&reloaded);
        assert!(!backup.exists());
        assert_eq!(fs::read(&config)?, b"settings");
        reset_at(&path)?;
        assert_eq!(record_score(&path)?.results.len(), 1);
        Ok(())
    }

    fn assert_reset_stats(reloaded: &TrainingStats) {
        assert!(reloaded.results.is_empty());
        assert!(reloaded.badges.is_empty());
        assert_eq!(reloaded.current_streak, 0);
        assert_eq!((reloaded.buddy.level, reloaded.buddy.exp), (1, 0));
        assert_eq!(reloaded.last_training_date, None);
        assert_eq!(reloaded.badges_reset_at, None);
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn reset_keeps_current_history_when_backup_removal_fails() -> io::Result<()> {
        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        let backup = path.with_added_extension("pre-v3");
        record_score(&path)?;
        let before = fs::read(&path)?;
        fs::create_dir(&backup)?;
        assert!(reset_at(&path).is_err());
        assert_eq!(fs::read(&path)?, before);
        assert!(backup.is_dir());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn reset_only_follows_links_to_recognized_history() -> io::Result<()> {
        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        let config = dir.join("config.toml");
        fs::write(&config, b"settings")?;
        std::os::unix::fs::symlink(&config, &path)?;
        assert!(reset_at(&path).is_err_and(|error| error.kind() == io::ErrorKind::InvalidData));
        assert_eq!(fs::read(&config)?, b"settings");
        assert!(!config.with_added_extension("lock").exists());

        fs::remove_file(&path)?;
        let target = dir.join("linked-history.json");
        record_score(&target)?;
        fs::copy(&target, target.with_added_extension("pre-v3"))?;
        std::os::unix::fs::symlink(&target, &path)?;
        reset_at(&path)?;
        assert!(fs::symlink_metadata(&path)?.is_symlink());
        assert!(load_now(&path)?.results.is_empty());
        assert!(!target.with_added_extension("pre-v3").exists());
        Ok(())
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn resets_badges_at_168_hours_and_earns_them_again_after_restart()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::evaluation::Outcome;
        use crate::models::{MigratedOutcome, MigratedRecord};
        use jiff::SignedDuration;

        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        let last: Timestamp = "2026-03-04T11:00:00-05:00".parse()?;
        let reset_at: Timestamp = "2026-03-11T12:00:00-04:00".parse()?;
        let before = reset_at - SignedDuration::from_nanos(1);
        let after = reset_at + SignedDuration::from_nanos(1);
        let earlier = last - SignedDuration::from_hours(1);
        for (outcome, startup) in [(Outcome::Fail, reset_at), (Outcome::Review, after)] {
            let mut original = TrainingStats::default();
            for _ in 0..5 {
                original.add_result(evaluated_at(earlier), earlier);
            }
            original.results.insert(
                0,
                TrainingResult::new(
                    last,
                    0,
                    RecordedOutcome::Migrated(MigratedRecord {
                        outcome: MigratedOutcome::Outcome(outcome),
                    }),
                ),
            );
            original.last_training_date = Some(reset_at);
            let contents = serde_json::to_vec(&original)?;
            fs::write(&path, &contents)?;

            assert_eq!(load_at(&path, before)?.badges.len(), 1);
            assert_eq!(fs::read(&path)?, contents);
            let reset = load_at(&path, startup)?;
            assert!(reset.badges.is_empty());
            assert_eq!(reset.current_streak, 0);
            assert_eq!(reset.badges_reset_at, Some(startup));
            let persisted = fs::read(&path)?;
            let restart = load_at(&path, startup + SignedDuration::from_hours(1))?;
            assert!(restart.badges.is_empty());
            assert_eq!(fs::read(&path)?, persisted);
            assert_eq!(
                serde_json::to_value(&restart.results)?,
                serde_json::to_value(&original.results)?
            );

            assert_badges_can_be_earned_again(&path, earlier, startup);
        }
        Ok(())
    }

    fn assert_badges_can_be_earned_again(path: &Path, earlier: Timestamp, startup: Timestamp) {
        use crate::models::BadgeType;
        use jiff::SignedDuration;

        let delayed = record_at(path, &evaluated_at(earlier)).expect("record delayed evaluation");
        assert_eq!(delayed.current_streak, 0);
        let new_evaluation = evaluated_at(startup + SignedDuration::from_hours(1));
        for streak in 1..5 {
            let saved = record_at(path, &new_evaluation).expect("record new evaluation");
            assert_eq!(saved.current_streak, streak);
            assert!(saved.badges.is_empty());
        }
        record_at(path, &new_evaluation).expect("record new evaluation");
        let earned = load_at(path, new_evaluation.timestamp).expect("load newly earned badge");
        assert_eq!(earned.current_streak, 5);
        let badge_types: Vec<_> = earned
            .badges
            .iter()
            .map(|badge| &badge.badge_type)
            .collect();
        assert_eq!(badge_types, [&BadgeType::ConsecutiveStreak(5)]);
        assert_eq!(earned.results.len(), 12);
        let next_reset = new_evaluation.timestamp + SignedDuration::from_hours(168);
        let next = load_at(path, next_reset).expect("load stats at the next reset");
        assert!(next.badges.is_empty());
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn failed_reset_preserves_history_for_the_next_startup() -> io::Result<()> {
        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        let now = Timestamp::now();
        let mut stats = TrainingStats::default();
        let expired = now - jiff::SignedDuration::from_hours(168);
        stats.add_result(evaluated_at(expired), expired);
        let original = serde_json::to_vec(&stats)?;
        fs::write(&path, &original)?;
        let lock = path.with_added_extension("lock");
        fs::create_dir(&lock)?;

        assert!(load_at(&path, now).is_err());
        assert_eq!(fs::read(&path)?, original);

        fs::remove_dir(lock)?;
        assert_eq!(load_at(&path, now)?.badges_reset_at, Some(now));
        Ok(())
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
        use serde_json::Value;

        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        let backup = path.with_added_extension("pre-v3");
        let now = Timestamp::now();
        let original = mixed_history(now)?;
        fs::write(&path, &original)?;

        assert!(record_score(&path).is_err());
        assert_eq!(fs::read(&path)?, original);
        let migrated = load_now(&path)?;
        assert_eq!(fs::read(&backup)?, original);

        let updated = fs::read(&path)?;
        let saved: Value = serde_json::from_slice(&updated)?;
        assert_migrated_history_json(&saved, migrated.results.len());
        assert!(
            migrated
                .results
                .iter()
                .all(|result| result.timestamp == now && result.character_count == 0)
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
        assert_eq!(load_now(&path)?.results.len(), 5);
        assert_eq!(fs::read(&path)?, updated);

        record_score(&path)?;
        let loaded = load_now(&path)?;
        assert_eq!(loaded.results.len(), 6);
        assert_eq!(loaded.current_streak, 3);
        assert_eq!(loaded.buddy.exp, 4);
        assert_eq!(
            loaded.results.last().map(|result| result.character_count),
            Some(400)
        );
        assert_eq!(fs::read(backup)?, original);

        assert_migrated_history_counts(&migrated, &loaded, now);
        Ok(())
    }

    fn assert_migrated_history_json(saved: &serde_json::Value, result_count: usize) {
        use serde_json::json;

        for index in 0..result_count {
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
        assert_eq!(saved.get("buddy"), Some(&json!({"level": 1, "exp": 3})));
        assert_eq!(saved.get("buddy_growth_updated"), Some(&json!(true)));
        assert_eq!(saved.get("badges"), Some(&json!([])));
    }

    fn assert_migrated_history_counts(
        migrated: &TrainingStats,
        loaded: &TrainingStats,
        now: Timestamp,
    ) {
        use crate::stats_analysis::get_recent_evaluation_summary;
        use jiff::tz::TimeZone;

        let zone = TimeZone::UTC;
        let day = zone.to_datetime(now).date();
        let today = zone.to_datetime(Timestamp::now()).date();
        let score_count = |stats: &TrainingStats| {
            get_recent_evaluation_summary(&stats.results, 2, today, &zone).count
        };
        assert_eq!(score_count(migrated), 1);
        assert_eq!(score_count(loaded), 2);
        let daily = migrated.get_daily_stats(2, today, &zone);
        assert_eq!(
            daily
                .get(&day)
                .map(|counts| (counts.correct, counts.incorrect, counts.review)),
            Some((3, 1, 1))
        );
        let weekly = loaded.get_weekly_stats(1, Timestamp::now());
        assert_eq!(
            weekly.first().map(|week| (
                week.counts.correct,
                week.counts.incorrect,
                week.counts.review
            )),
            Some((4, 1, 1))
        );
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
        assert!(load_now(&path)?.results.is_empty());
        assert_eq!(fs::read_dir(&*dir)?.count(), 0);

        fs::write(&path, original)?;
        fs::create_dir(&backup)?;
        assert!(load_now(&path).is_err());
        assert_eq!(fs::read(&path)?, original);
        fs::remove_dir(&backup)?;
        fs::write(&backup, b"different backup")?;
        assert!(load_now(&path).is_err());
        assert_eq!(fs::read(&path)?, original);
        assert_eq!(fs::read(&backup)?, b"different backup");

        fs::write(&backup, original)?;
        assert_eq!(load_now(&path)?.results.len(), 1);
        assert_eq!(load_now(&path)?.results.len(), 1);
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
        assert_eq!(load_now(&path)?.results.len(), 1);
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

        assert!(
            matches!(load_now(&path), Err(error) if error.kind() == io::ErrorKind::InvalidData)
        );
        assert_eq!(fs::read(&path)?, invalid);
        assert!(!path.with_added_extension("pre-v3").exists());
        Ok(())
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn migrated_v3_buddy_keeps_the_penalty_after_save_and_reload() -> io::Result<()> {
        use jiff::SignedDuration;
        use serde_json::json;

        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        let now = Timestamp::now();
        let previous_session = now - SignedDuration::from_hours(73);
        let record = json!({
            "timestamp": previous_session,
            "evaluation_version": "v3",
            "outcome": "pass"
        });
        let original = serde_json::to_vec(&json!({
            "results": vec![record; 60],
            "buddy": {"level": 7, "exp": 2},
            "last_training_date": previous_session,
        }))?;
        fs::write(&path, &original)?;

        let initial = load_at(&path, now)?;
        assert_eq!((initial.buddy.level, initial.buddy.exp), (2, 0));
        assert_eq!(fs::read(&path)?, original);

        record_at(&path, &evaluated_at(now))?;
        let reloaded = load_now(&path)?;
        assert_eq!((reloaded.buddy.level, reloaded.buddy.exp), (2, 1));
        assert!(reloaded.buddy_growth_updated);
        assert_eq!(reloaded.results.len(), 61);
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
        record_score(&path)?;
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
                matches!(record_score(&path), Err(error) if error.kind() == io::ErrorKind::InvalidData)
            );
            assert!(
                matches!(load_now(&path), Err(error) if error.kind() == io::ErrorKind::InvalidData)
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

        assert!(
            matches!(load_now(&path), Err(error) if error.kind() == io::ErrorKind::InvalidData)
        );
        assert!(
            matches!(record_score(&path), Err(error) if error.kind() == io::ErrorKind::InvalidData)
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

        match load_now(&path) {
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
    fn concurrent_startups_migrate_and_reset_once_and_keep_both_new_results() -> io::Result<()> {
        let dir = temp_dir()?;
        let path = dir.join("stats.json");
        let now = Timestamp::now();
        let expired = now - jiff::SignedDuration::from_hours(168);
        fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({
                "results": [{"timestamp": expired, "passed": true}],
                "badges": [{"badge_type": {"ConsecutiveStreak": 5}, "earned_at": expired}],
            }))?,
        )?;
        let start = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            let record = || {
                start.wait();
                load_at(&path, now)?;
                let evaluated = evaluated_at(now + jiff::SignedDuration::from_nanos(1));
                record_at(&path, &evaluated).map(|_| ())
            };
            let first = scope.spawn(record);
            record()?;
            first
                .join()
                .map_err(|_| io::Error::other("成績の保存スレッドが異常終了しました。"))?
        })?;

        let stats = load_now(&path)?;
        assert_eq!(stats.results.len(), 3);
        assert_eq!(
            stats.results.first().map(|result| result.timestamp),
            Some(expired)
        );
        assert_eq!(stats.badges_reset_at, Some(now));
        assert!(stats.badges.is_empty());
        assert_eq!(stats.current_streak, 2);
        assert_eq!(stats.buddy.exp, 3);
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
        let completed_at = Timestamp::now() - jiff::SignedDuration::from_hours(1);
        let pending = evaluated_at(completed_at);

        assert!(write_history(&path, b"new", WriteMode::Replace).is_err());
        assert_eq!(fs::read(&witness)?, b"existing");
        assert_eq!(fs::read_dir(&*dir)?.count(), 1);
        assert!(record_at(&path, &pending).is_err());

        fs::remove_file(witness)?;
        fs::remove_dir(&path)?;
        let stats = record_at(&path, &pending)?;
        assert_eq!(stats.results.len(), 1);
        let loaded = load_now(&path)?;
        assert_eq!(
            loaded.results.first().map(|result| result.timestamp),
            Some(completed_at)
        );
        assert_eq!(loaded.results.len(), 1);
        Ok(())
    }
}
