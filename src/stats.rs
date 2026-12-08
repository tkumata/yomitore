use crate::evaluation::Outcome;
use crate::models::{
    Badge, BadgeType, Buddy, DailyStats, TrainingResult, WeeklyStats, local_timestamp,
};
use crate::stats_analysis;
use jiff::{SignedDuration, Timestamp, civil::Date, tz::TimeZone};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const STREAK_BADGE_INTERVAL: usize = 5;
pub const CUMULATIVE_BADGE_INTERVAL: usize = 30;
const MAX_CONSECUTIVE_STREAK: usize = 50;
const MAX_CUMULATIVE_MILESTONE: usize = 100;
const BUDDY_EXP_EARLY_LEVELS: u32 = 30;
const BUDDY_EXP_DEFAULT: u32 = 5;
const BUDDY_PENALTY_DELAY: SignedDuration = SignedDuration::from_hours(72);
const BADGE_RESET_DELAY: SignedDuration = SignedDuration::from_hours(168);

pub fn required_exp_for_level(level: u32) -> u32 {
    if level <= 2 {
        BUDDY_EXP_EARLY_LEVELS
    } else {
        BUDDY_EXP_DEFAULT
    }
}

#[derive(Default)]
pub struct BadgeProgress {
    pub streak: usize,
    pub total_correct: usize,
    pub badges: Vec<Badge>,
}

#[derive(Serialize, Deserialize)]
pub struct TrainingStats<R = TrainingResult> {
    pub results: Vec<R>,
    #[serde(default)]
    pub badges: Vec<Badge>,
    #[serde(default)]
    pub current_streak: usize,
    #[serde(default, alias = "pet")]
    pub buddy: Buddy,
    #[serde(default)]
    pub buddy_growth_updated: bool,
    #[serde(default, serialize_with = "local_timestamp::serialize_option")]
    pub last_training_date: Option<Timestamp>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        serialize_with = "local_timestamp::serialize_option"
    )]
    pub badges_reset_at: Option<Timestamp>,
}

impl Default for TrainingStats {
    fn default() -> Self {
        Self {
            results: Vec::new(),
            badges: Vec::new(),
            current_streak: 0,
            buddy: Buddy::default(),
            buddy_growth_updated: true,
            last_training_date: None,
            badges_reset_at: None,
        }
    }
}

impl TrainingStats {
    pub fn badges_expired(&self, now: Timestamp) -> bool {
        Self::badge_results(&self.results, self.badges_reset_at)
            .map(|result| result.timestamp)
            .max()
            .is_some_and(|last| now.duration_since(last) >= BADGE_RESET_DELAY)
    }

    pub fn reset_badges(&mut self, now: Timestamp) {
        self.badges_reset_at = Some(now);
        self.badges.clear();
        self.current_streak = 0;
    }

    fn badge_results(
        results: &[TrainingResult],
        reset_at: Option<Timestamp>,
    ) -> impl DoubleEndedIterator<Item = &TrainingResult> {
        results
            .iter()
            .filter(move |result| reset_at.is_none_or(|reset| result.timestamp > reset))
    }

    pub fn restore_derived_state(&mut self, now: Timestamp) {
        self.restore_buddy(now);
        self.refresh_badges();
    }

    pub fn update_buddy_growth(&mut self) {
        if !self.buddy_growth_updated {
            self.buddy = Buddy::default();
            let passes = self
                .results
                .iter()
                .filter(|result| result.outcome() == Outcome::Pass)
                .count();
            for _ in 0..passes {
                self.add_buddy_exp();
            }
            self.buddy_growth_updated = true;
        }
    }

    fn award_badges_for_progress(
        badges: &mut Vec<Badge>,
        current_streak: usize,
        total_correct: usize,
        earned_at: Timestamp,
    ) {
        if current_streak.is_multiple_of(STREAK_BADGE_INTERVAL)
            && current_streak <= MAX_CONSECUTIVE_STREAK
        {
            let badge = Badge {
                badge_type: BadgeType::ConsecutiveStreak(current_streak),
                earned_at,
            };
            if !badges.iter().any(|b| b.badge_type == badge.badge_type) {
                badges.push(badge);
            }
        }

        if total_correct.is_multiple_of(CUMULATIVE_BADGE_INTERVAL)
            && total_correct <= MAX_CUMULATIVE_MILESTONE
        {
            let badge = Badge {
                badge_type: BadgeType::CumulativeMilestone(total_correct),
                earned_at,
            };
            if !badges.iter().any(|b| b.badge_type == badge.badge_type) {
                badges.push(badge);
            }
        }
    }

    fn add_buddy_exp(&mut self) {
        self.buddy.exp += 1;

        let required_exp = required_exp_for_level(self.buddy.level);

        if self.buddy.exp >= required_exp {
            self.buddy.level += 1;
            self.buddy.exp = 0;
        }
    }

    fn check_buddy_penalty(&mut self, now: Timestamp) {
        if let Some(last_date) = self.last_training_date
            && now.duration_since(last_date) >= BUDDY_PENALTY_DELAY
        {
            if self.buddy.level > 1 {
                self.buddy.level -= 1;
            }
            self.buddy.exp = 0;
            self.last_training_date = Some(now);
        }
    }

    pub fn add_result(&mut self, result: TrainingResult, saved_at: Timestamp) {
        self.restore_buddy(saved_at);
        let outcome = result.outcome();
        self.results.push(result);
        self.last_training_date = Some(saved_at);
        if outcome == Outcome::Pass {
            self.add_buddy_exp();
        }
        self.refresh_badges();
    }

    fn restore_buddy(&mut self, now: Timestamp) {
        self.update_buddy_growth();
        self.check_buddy_penalty(now);
    }

    pub(crate) fn refresh_badges(&mut self) {
        let progress = self.badge_progress(None);
        self.current_streak = progress.streak;
        self.badges = progress.badges;
    }

    pub fn badge_progress(&self, character_count: Option<u16>) -> BadgeProgress {
        let mut progress = BadgeProgress::default();

        let scoped_results = Self::badge_results(&self.results, self.badges_reset_at)
            .filter(|result| character_count.is_none_or(|count| result.character_count == count));
        for result in scoped_results {
            match result.outcome() {
                Outcome::Pass => {
                    progress.streak += 1;
                    progress.total_correct += 1;
                    Self::award_badges_for_progress(
                        &mut progress.badges,
                        progress.streak,
                        progress.total_correct,
                        result.timestamp,
                    );
                }
                Outcome::Fail => progress.streak = 0,
                Outcome::Review => {}
            }
        }
        progress
    }

    pub fn get_daily_stats(
        &self,
        days: usize,
        today: Date,
        zone: &TimeZone,
    ) -> HashMap<Date, DailyStats> {
        stats_analysis::calculate_daily_stats(&self.results, days, today, zone)
    }

    pub fn get_weekly_stats(&self, weeks: usize, now: Timestamp) -> Vec<WeeklyStats> {
        stats_analysis::calculate_weekly_stats(&self.results, weeks, now)
    }

    #[cfg(test)]
    fn get_badges_by_type(&self) -> (Vec<&Badge>, Vec<&Badge>) {
        let consecutive: Vec<&Badge> = self
            .badges
            .iter()
            .filter(|b| matches!(b.badge_type, BadgeType::ConsecutiveStreak(_)))
            .collect();

        let cumulative: Vec<&Badge> = self
            .badges
            .iter()
            .filter(|b| matches!(b.badge_type, BadgeType::CumulativeMilestone(_)))
            .collect();

        (consecutive, cumulative)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{EvaluationScores, MigratedOutcome, MigratedRecord, RecordedOutcome};
    const PASS: RecordedOutcome = RecordedOutcome::Migrated(MigratedRecord {
        outcome: MigratedOutcome::Outcome(Outcome::Pass),
    });
    const FAIL: RecordedOutcome = RecordedOutcome::Migrated(MigratedRecord {
        outcome: MigratedOutcome::Outcome(Outcome::Fail),
    });

    fn migrated_result(timestamp: Timestamp, passed: bool) -> TrainingResult {
        TrainingResult::new(timestamp, 0, if passed { PASS } else { FAIL })
    }

    fn add_outcome(stats: &mut TrainingStats, outcome: RecordedOutcome) {
        let now = Timestamp::now();
        stats.add_result(TrainingResult::new(now, 0, outcome), now);
    }

    use crate::stats_analysis::{
        calculate_daily_stats, calculate_median, calculate_score_stats, calculate_weekly_stats,
    };

    #[test]
    fn stats_timestamps_keep_their_instants_and_local_offsets() {
        let history = r#"{
            "results": [{"timestamp": "2026-09-24T12:00:00.123456789+09:00",
                         "evaluation_version": "v3", "outcome": "pass"}],
            "badges": [{"badge_type": {"ConsecutiveStreak": 5},
                        "earned_at": "2026-09-24T03:00:01.120-04:00"}],
            "last_training_date": "2026-09-24T03:00:02.345Z"
        }"#;
        let Ok(stats) = serde_json::from_str::<TrainingStats>(history) else {
            unreachable!("invalid stats fixture");
        };
        let timestamps = [
            (
                "/results/0/timestamp",
                stats.results.first().map(|result| result.timestamp),
                "2026-09-24T03:00:00.123456789Z",
            ),
            (
                "/badges/0/earned_at",
                stats.badges.first().map(|badge| badge.earned_at),
                "2026-09-24T07:00:01.120Z",
            ),
            (
                "/last_training_date",
                stats.last_training_date,
                "2026-09-24T03:00:02.345Z",
            ),
        ];
        let Ok(saved) = serde_json::to_value(&stats) else {
            unreachable!("test stats could not be serialized");
        };
        let zone = TimeZone::system();
        for (path, actual, expected) in timestamps {
            let Ok(expected) = expected.parse::<Timestamp>() else {
                unreachable!("invalid expected timestamp");
            };
            assert_eq!(actual, Some(expected), "{path}");
            let formatted = expected
                .display_with_offset(zone.to_offset(expected))
                .to_string();
            let saved_timestamp = saved.pointer(path).and_then(serde_json::Value::as_str);
            assert_eq!(saved_timestamp, Some(formatted.as_str()));
            assert_eq!(formatted.parse::<Timestamp>().ok(), Some(expected));

            let mut invalid = saved.clone();
            let Some(value) = invalid.pointer_mut(path) else {
                unreachable!("missing timestamp at {path}");
            };
            *value = serde_json::Value::String("invalid timestamp".to_owned());
            assert!(serde_json::from_value::<TrainingStats>(invalid).is_err());
        }

        for legacy in [
            r#"{"results": []}"#,
            r#"{"results": [], "last_training_date": null}"#,
        ] {
            let Ok(stats) = serde_json::from_str::<TrainingStats>(legacy) else {
                unreachable!("invalid legacy stats fixture");
            };
            assert!(stats.last_training_date.is_none());
            assert_eq!(
                serde_json::to_value(stats)
                    .ok()
                    .and_then(|value| value.get("last_training_date").cloned()),
                Some(serde_json::Value::Null)
            );
        }
    }

    #[test]
    fn test_badge_awarding_consecutive() {
        let mut stats = TrainingStats::default();

        for _ in 0..5 {
            add_outcome(&mut stats, PASS);
        }

        let (consecutive, cumulative) = stats.get_badges_by_type();
        assert_eq!(consecutive.len(), 1);
        assert!(cumulative.is_empty());

        for _ in 0..5 {
            add_outcome(&mut stats, PASS);
        }

        let (consecutive, cumulative) = stats.get_badges_by_type();
        assert_eq!(consecutive.len(), 2);
        assert!(cumulative.is_empty());
    }

    #[test]
    fn badge_awards_stop_at_fifty_consecutive_and_ninety_cumulative_passes() {
        let mut stats = TrainingStats::default();
        for _ in 0..120 {
            add_outcome(&mut stats, PASS);
        }

        let badge_types: Vec<_> = stats.badges.iter().map(|badge| &badge.badge_type).collect();
        let consecutive = (5..=50).step_by(5).map(BadgeType::ConsecutiveStreak);
        let cumulative = (30..=90).step_by(30).map(BadgeType::CumulativeMilestone);
        let expected: Vec<_> = consecutive.chain(cumulative).collect();

        assert_eq!(badge_types.len(), expected.len());
        for badge in &expected {
            assert!(badge_types.contains(&badge));
        }
    }

    #[test]
    fn test_streak_reset_on_incorrect() {
        let mut stats = TrainingStats::default();

        for _ in 0..5 {
            add_outcome(&mut stats, PASS);
        }

        assert_eq!(stats.current_streak, 5);

        add_outcome(&mut stats, FAIL);

        assert_eq!(stats.current_streak, 0);

        let (consecutive, _) = stats.get_badges_by_type();
        assert_eq!(consecutive.len(), 1);
    }

    #[test]
    fn badge_progress_filters_before_counting_and_respects_the_reset() {
        let mut stats = TrainingStats::default();
        let reset = Timestamp::now();
        stats.badges_reset_at = Some(reset);
        let now = reset + SignedDuration::from_secs(1);
        let review = RecordedOutcome::Migrated(MigratedRecord {
            outcome: MigratedOutcome::Outcome(Outcome::Review),
        });
        stats.results.push(TrainingResult::new(reset, 400, PASS));
        stats.results.push(TrainingResult::new(now, 0, PASS));
        for _ in 0..29 {
            stats.results.push(TrainingResult::new(now, 400, PASS));
        }
        stats.results.push(TrainingResult::new(now, 720, FAIL));
        stats.results.push(TrainingResult::new(now, 400, review));
        let before = stats.badge_progress(Some(400));
        assert_eq!((before.streak, before.total_correct), (29, 29));
        assert_eq!(before.badges.len(), 5);

        stats.results.push(TrainingResult::new(now, 400, PASS));
        let filtered = stats.badge_progress(Some(400));
        assert_eq!((filtered.streak, filtered.total_correct), (30, 30));
        assert_eq!(filtered.badges.len(), 7);
        let all = stats.badge_progress(None);
        assert_eq!((all.streak, all.total_correct), (1, 31));
        let empty = stats.badge_progress(Some(1440));
        assert_eq!((empty.streak, empty.total_correct), (0, 0));
        assert!(empty.badges.is_empty());
    }

    #[test]
    fn test_rebuild_badges_from_history() {
        let mut stats = TrainingStats::default();

        for _ in 0..30 {
            add_outcome(&mut stats, PASS);
        }

        stats.badges.clear();
        stats.current_streak = 0;

        stats.refresh_badges();

        let (consecutive, cumulative) = stats.get_badges_by_type();
        assert_eq!(consecutive.len(), 6);
        assert_eq!(cumulative.len(), 1);
    }

    #[test]
    fn test_calculate_daily_stats() {
        let mut stats = TrainingStats::default();
        let zone = TimeZone::fixed(jiff::tz::offset(9));
        let today = jiff::civil::date(2026, 7, 3);
        let Ok(now) = "2026-07-02T15:30:00Z".parse() else {
            unreachable!("invalid timestamp fixture");
        };

        stats.results.push(migrated_result(now, true));
        stats.results.push(migrated_result(now, false));

        let Ok(yesterday) = "2026-07-02T14:59:59Z".parse() else {
            unreachable!("invalid timestamp fixture");
        };
        stats.results.push(migrated_result(yesterday, true));

        let daily_stats = calculate_daily_stats(&stats.results, 7, today, &zone);

        let today_stats = daily_stats.get(&today).cloned().unwrap_or_default();
        assert_eq!(today_stats.correct, 1);
        assert_eq!(today_stats.incorrect, 1);

        let yesterday_date = jiff::civil::date(2026, 7, 2);
        let yesterday_stats = daily_stats
            .get(&yesterday_date)
            .cloned()
            .unwrap_or_default();
        assert_eq!(yesterday_stats.correct, 1);
        assert_eq!(yesterday_stats.incorrect, 0);
    }

    #[test]
    fn test_calculate_weekly_stats() {
        let mut stats = TrainingStats::default();
        let now = Timestamp::now();

        stats.results.push(migrated_result(now, true));

        let last_week = now - SignedDuration::from_hours(168);
        stats.results.push(migrated_result(last_week, false));
        stats.results.push(migrated_result(last_week, false));

        let oldest_week = now - SignedDuration::from_hours(8 * 168);
        stats.results.push(migrated_result(oldest_week, true));

        let weekly_stats = calculate_weekly_stats(&stats.results, 8, now);

        let counts: Vec<_> = weekly_stats
            .iter()
            .map(|week| (week.week_number, week.counts.correct, week.counts.incorrect))
            .collect();
        assert_eq!(
            counts,
            [
                (1, 1, 0),
                (2, 0, 0),
                (3, 0, 0),
                (4, 0, 0),
                (5, 0, 0),
                (6, 0, 0),
                (7, 0, 0),
                (8, 1, 2)
            ]
        );
    }

    #[test]
    fn weekly_stats_for_zero_weeks_are_empty() {
        let now = Timestamp::now();
        let results = [migrated_result(now, true)];
        assert!(calculate_weekly_stats(&results, 0, now).is_empty());
    }

    #[test]
    fn weekly_stats_cover_past_weeks_across_daylight_saving() {
        let (Ok(now), Ok(boundary), Ok(start)) = (
            "2026-03-11T12:00:00-04:00".parse::<Timestamp>(),
            "2026-03-04T11:00:00-05:00".parse::<Timestamp>(),
            "2026-02-25T11:00:00-05:00".parse::<Timestamp>(),
        ) else {
            unreachable!("invalid timestamp fixtures");
        };
        let results = [
            (start - SignedDuration::from_nanos(1), false),
            (start, true),
            (boundary - SignedDuration::from_nanos(1), false),
            (boundary, true),
            (now - SignedDuration::from_nanos(1), false),
            (now, false),
            (now + SignedDuration::from_nanos(1), true),
        ]
        .map(|(timestamp, passed)| migrated_result(timestamp, passed));

        let counts: Vec<_> = calculate_weekly_stats(&results, 2, now)
            .iter()
            .map(|week| (week.week_number, week.counts.correct, week.counts.incorrect))
            .collect();
        assert_eq!(counts, [(1, 1, 1), (2, 1, 2)]);
    }

    #[test]
    fn test_recent_evaluation_summary() {
        let mut stats = TrainingStats::default();
        let zone = TimeZone::fixed(jiff::tz::offset(9));
        let today = jiff::civil::date(2026, 7, 3);
        let (Ok(now), Ok(earlier)) = (
            "2026-07-02T15:30:00Z".parse(),
            "2026-07-02T14:59:59Z".parse(),
        ) else {
            unreachable!("invalid timestamp fixtures");
        };

        stats.results.push(migrated_result(now, true));
        let evaluation = |score, total_score| RecordedOutcome::Evaluated {
            evaluation: EvaluationScores {
                scores: crate::evaluation::JevEvaluation {
                    explicit_information: score,
                    overall_meaning: 4.0,
                    relationships: 4.0,
                    critical_error: 0.0,
                },
                total_score,
                judgment: crate::evaluation::Judgment::Good,
                improvements: ["a".into(), "b".into(), "c".into()],
            },
        };
        for (timestamp, outcome) in [
            (now, evaluation(2.0, 83)),
            (now, evaluation(4.0, 100)),
            (earlier, evaluation(0.0, 65)),
            (now + SignedDuration::from_hours(24), evaluation(0.0, 65)),
        ] {
            stats
                .results
                .push(TrainingResult::new(timestamp, 0, outcome));
        }
        let summary =
            stats_analysis::get_recent_evaluation_summary(&stats.results, 1, today, &zone);
        assert_eq!(summary.count, 2);
        for (stats, expected) in summary.scores.iter().zip([3.0, 4.0, 4.0, 91.5]) {
            assert!(stats.as_ref().is_some_and(|stats| {
                (stats.average - expected).abs() < f64::EPSILON
                    && (stats.median - expected).abs() < f64::EPSILON
            }));
        }
    }

    #[test]
    fn test_calculate_median_edge_cases() {
        assert!((calculate_median(&mut [5.0]) - 5.0).abs() < f64::EPSILON);
        assert!((calculate_median(&mut [1.0, 5.0]) - 3.0).abs() < f64::EPSILON);
        assert!((calculate_median(&mut [10.0, 2.0, 5.0]) - 5.0).abs() < f64::EPSILON);
        assert!((calculate_median(&mut [1.0, 2.0, 3.0, 4.0]) - 2.5).abs() < f64::EPSILON);
    }

    #[test]
    fn test_calculate_score_stats_handles_empty() {
        assert!(calculate_score_stats(Vec::new()).is_none());
    }

    #[test]
    fn average_keeps_large_sums_and_counts() {
        for count in [13_108, 65_536] {
            let Some(stats) = calculate_score_stats(vec![5.0; count]) else {
                unreachable!("fixture contains scores");
            };
            assert!((stats.average - 5.0).abs() < f64::EPSILON);
        }
    }

    #[test]
    fn test_recalculate_streak_variations() {
        let mut stats = TrainingStats::default();

        stats.refresh_badges();
        assert_eq!(stats.current_streak, 0);

        for _ in 0..3 {
            stats.results.push(migrated_result(Timestamp::now(), true));
        }
        stats.refresh_badges();
        assert_eq!(stats.current_streak, 3);

        stats.results.push(migrated_result(Timestamp::now(), false));
        stats.results.push(migrated_result(Timestamp::now(), true));
        stats.refresh_badges();
        assert_eq!(stats.current_streak, 1);
    }

    #[test]
    fn test_badge_display_text_japanese() {
        let now = Timestamp::now();
        let b1 = Badge {
            badge_type: BadgeType::ConsecutiveStreak(5),
            earned_at: now,
        };
        let b2 = Badge {
            badge_type: BadgeType::CumulativeMilestone(10),
            earned_at: now,
        };
        assert_eq!(b1.get_display_text(), "5連");
        assert_eq!(b2.get_display_text(), "累積10");
    }

    #[test]
    fn test_buddy_growth() {
        let mut stats = TrainingStats::default();
        assert_eq!((stats.buddy.level, stats.buddy.exp), (1, 0));

        for level in 1..=2 {
            for _ in 0..29 {
                add_outcome(&mut stats, PASS);
            }
            assert_eq!((stats.buddy.level, stats.buddy.exp), (level, 29));
            add_outcome(&mut stats, PASS);
            assert_eq!((stats.buddy.level, stats.buddy.exp), (level + 1, 0));
        }

        for _ in 0..4 {
            add_outcome(&mut stats, PASS);
        }
        assert_eq!((stats.buddy.level, stats.buddy.exp), (3, 4));

        add_outcome(&mut stats, FAIL);
        assert_eq!(stats.buddy.exp, 4);
    }

    #[test]
    fn test_buddy_penalty_at_72_hours() {
        let (Ok(last), Ok(now)) = (
            "2026-03-06T12:00:00-05:00".parse::<Timestamp>(),
            "2026-03-09T13:00:00-04:00".parse::<Timestamp>(),
        ) else {
            unreachable!("invalid timestamp fixtures");
        };
        let mut stats = TrainingStats::default();
        stats.buddy.level = 2;
        stats.buddy.exp = 3;
        stats.last_training_date = Some(last);

        stats.check_buddy_penalty(now - SignedDuration::from_nanos(1));
        assert_eq!(stats.buddy.level, 2);
        assert_eq!(stats.buddy.exp, 3);
        assert_eq!(stats.last_training_date, Some(last));

        stats.check_buddy_penalty(now);
        assert_eq!(stats.buddy.level, 1);
        assert_eq!(stats.buddy.exp, 0);
        assert_eq!(stats.last_training_date, Some(now));
    }
}
