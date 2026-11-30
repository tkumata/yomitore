use crate::evaluation::SCORE_LABELS;
use crate::models::{DailyStats, WeeklyStats};
use crate::stats::{TrainingStats, required_exp_for_level};
use crate::stats_analysis::get_recent_evaluation_summary;
use jiff::{Span as DateSpan, Timestamp, civil::Date, tz::TimeZone};
use ratatui::{
    prelude::*,
    widgets::{Block, Borders, Paragraph},
};
use std::collections::HashMap;

const DAILY_REPORT_MONTHS: i32 = 12;
const WEEKS_TO_SHOW: usize = 4;
const MAX_BADGES_DISPLAY: usize = 20;
const HEATMAP_CELL: &str = "■";
const HEATMAP_REVIEW_COLOR: Color = Color::Cyan;
const HEATMAP_EMPTY_CELL: &str = "□";
const HEATMAP_LABEL_SUFFIX: &str = " ";
const HEATMAP_LABEL_WIDTH: usize = 3;

const BUDDY_LEVEL_1_A: &str = r"
  ╱|、
(˚ˎ。7
 |、˜〵〜";

const BUDDY_LEVEL_1_B: &str = r"
  ╱|、
(˚ˎ< 7
 |、˜〵∫";

const BUDDY_LEVEL_2_A: &str = r"
 ヘ_ヘ
ミ. . ミ
 |、 〵〜";

const BUDDY_LEVEL_2_B: &str = r"
 ヘ_ヘ
ミ> . ミ
 |、 〵∫";

const BUDDY_LEVEL_3_A: &str = r"
 ヘ_ヘ
ミ. . ミ
 (    )〜";

const BUDDY_LEVEL_3_B: &str = r"
 ヘ_ヘ    ✨
ミ> < ミ
 (    )∫";

fn get_buddy_ascii(level: u32) -> &'static str {
    let frame = (Timestamp::now().as_millisecond() / 500) % 2;

    let art = match (level, frame) {
        (1, 0) => BUDDY_LEVEL_1_A,
        (1, _) => BUDDY_LEVEL_1_B,
        (2, 0) => BUDDY_LEVEL_2_A,
        (2, _) => BUDDY_LEVEL_2_B,
        (_, 0) => BUDDY_LEVEL_3_A,
        (_, _) => BUDDY_LEVEL_3_B,
    };
    art.trim_prefix('\n')
}

fn render_badge_section(stats: &TrainingStats) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let (consecutive_badges, cumulative_badges) = stats.get_badges_by_type();

    if !consecutive_badges.is_empty() {
        let mut badge_line = vec![Span::styled(
            "🔥 連続正解: ",
            Style::default().fg(Color::Yellow).bold(),
        )];
        for badge in consecutive_badges.iter().take(10) {
            badge_line.push(Span::raw(format!(
                "{}{} ",
                badge.get_icon(),
                badge.get_display_text()
            )));
        }
        lines.push(Line::from(badge_line));
    }

    if !cumulative_badges.is_empty() {
        let mut badge_line = vec![Span::styled(
            "✨ 累積正解: ",
            Style::default().fg(Color::Cyan).bold(),
        )];
        for badge in cumulative_badges.iter().take(MAX_BADGES_DISPLAY) {
            badge_line.push(Span::raw(format!(
                "{}{} ",
                badge.get_icon(),
                badge.get_display_text()
            )));
        }
        lines.push(Line::from(badge_line));
    }

    if !consecutive_badges.is_empty() || !cumulative_badges.is_empty() {
        lines.push(Line::from(""));
    }

    lines
}

fn render_evaluation_summary(
    stats: &TrainingStats,
    days: usize,
    today: Date,
    zone: &TimeZone,
) -> Vec<Line<'static>> {
    let reading = get_recent_evaluation_summary(&stats.results, days, today, zone);
    if reading.count == 0 {
        return vec![Line::from("評価スコアなし")];
    }

    let mut lines = vec![
        Line::from(Span::styled(
            format!("採点済みトレーニング・{}回", reading.count),
            Style::default().fg(Color::Cyan).bold(),
        )),
        Line::from("平均 / 中央値"),
    ];
    let labels = SCORE_LABELS
        .into_iter()
        .map(|label| (label, 4))
        .chain([("総合得点", 100)]);
    for ((label, max_score), score) in labels.zip(reading.scores) {
        if let Some(score) = score {
            lines.push(Line::from(format!(
                "{label}（{max_score}点満点） {:.1} / {:.1}",
                score.average, score.median
            )));
        }
    }
    lines
}

pub fn render_unified_report(
    frame: &mut Frame,
    area: Rect,
    stats: &TrainingStats,
    scroll: &mut u16,
) {
    let now = Timestamp::now();
    let zone = TimeZone::system();
    let today = zone.to_datetime(now).date();
    let block = Block::default().title("レポート (r: 閉じる)");

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let vertical_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(6), Constraint::Min(0)])
        .split(inner);
    let [top_area, bottom_area] = vertical_layout.as_ref() else {
        return;
    };

    let top_layout = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(80), Constraint::Percentage(20)])
        .split(*top_area);
    let [badge_area, buddy_area] = top_layout.as_ref() else {
        return;
    };

    let badge_block = Block::default().title("バッジ").borders(Borders::ALL);
    let badge_inner = badge_block.inner(*badge_area);
    frame.render_widget(badge_block, *badge_area);
    let badge_content = Text::from(render_badge_section(stats));
    let badge_paragraph = Paragraph::new(badge_content);
    frame.render_widget(badge_paragraph, badge_inner);

    let buddy_block = Block::default()
        .title(format!("バディ Lv.{}", stats.buddy.level))
        .borders(Borders::ALL);
    let buddy_inner = buddy_block.inner(*buddy_area);
    frame.render_widget(buddy_block, *buddy_area);

    let buddy_ascii = get_buddy_ascii(stats.buddy.level);
    let required_exp = required_exp_for_level(stats.buddy.level);
    let buddy_text = format!("{buddy_ascii}\n経験値: {}/{required_exp}", stats.buddy.exp);
    let buddy_paragraph = Paragraph::new(buddy_text);
    frame.render_widget(buddy_paragraph, buddy_inner);

    let horizontal_layout = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(*bottom_area);
    let [monthly_area, weekly_area] = horizontal_layout.as_ref() else {
        return;
    };

    let days = daily_report_days(today);
    let daily_stats = stats.get_daily_stats(days, today, &zone);
    let monthly_block = Block::default()
        .title(format!("日次 (過去{DAILY_REPORT_MONTHS}か月)"))
        .title_bottom(Line::from(" ↑/↓・k/j ").right_aligned())
        .borders(Borders::ALL);
    let monthly_inner = monthly_block.inner(*monthly_area);
    frame.render_widget(monthly_block, *monthly_area);
    let mut lines = render_evaluation_summary(stats, days, today, &zone);
    lines.push(Line::default());
    let heatmap =
        create_heatmap_for_date(&daily_stats, today, days, usize::from(monthly_inner.width));
    lines.extend(heatmap.lines);
    let max_scroll = lines
        .len()
        .saturating_sub(usize::from(monthly_inner.height));
    *scroll = (*scroll).min(u16::try_from(max_scroll).unwrap_or(u16::MAX));
    frame.render_widget(Paragraph::new(lines).scroll((*scroll, 0)), monthly_inner);

    let weekly_stats = stats.get_weekly_stats(WEEKS_TO_SHOW, now);
    let weekly_block = Block::default()
        .title("週次 (過去4週)")
        .borders(Borders::ALL);
    let weekly_inner = weekly_block.inner(*weekly_area);
    frame.render_widget(weekly_block, *weekly_area);
    let chart = create_bar_chart_without_badges(&weekly_stats, usize::from(weekly_inner.width));
    let paragraph = Paragraph::new(chart);
    frame.render_widget(paragraph, weekly_inner);
}

fn daily_report_days(today: Date) -> usize {
    let boundary = today - DateSpan::new().months(DAILY_REPORT_MONTHS);
    (today - boundary).get_days().unsigned_abs() as usize
}

fn create_heatmap_for_date(
    daily_stats: &HashMap<Date, DailyStats>,
    today: Date,
    days: usize,
    width: usize,
) -> Text<'static> {
    let mut lines = Vec::new();

    let start_offset = i64::try_from(days.saturating_sub(1)).unwrap_or(i64::MAX);
    let start_date = today - DateSpan::new().days(start_offset);
    let leading_days = start_date.weekday().to_sunday_zero_offset();
    let grid_start = start_date - DateSpan::new().days(leading_days);
    let week_count = (days + usize::from(leading_days.unsigned_abs())).div_ceil(7);

    let week_starts: Vec<Date> = (0..week_count)
        .map(|week| {
            let day_offset = i64::try_from(week.saturating_mul(7)).unwrap_or(i64::MAX);
            grid_start + DateSpan::new().days(day_offset)
        })
        .collect();

    let weekdays = ["日", "月", "火", "水", "木", "金", "土"];

    let weeks_per_section = width.saturating_sub(HEATMAP_LABEL_WIDTH).max(1);
    for weeks in week_starts.chunks(weeks_per_section) {
        for (weekday_index, weekday_label) in (0..).zip(weekdays) {
            let mut line_spans = Vec::new();
            line_spans.push(Span::raw(format!("{weekday_label}{HEATMAP_LABEL_SUFFIX}")));

            for week_start in weeks {
                let date = *week_start + DateSpan::new().days(weekday_index);
                if date < start_date || date > today {
                    line_spans.push(Span::raw(HEATMAP_EMPTY_CELL));
                    continue;
                }

                let style = daily_stats.get(&date).map_or_else(
                    || Style::default().fg(Color::DarkGray),
                    get_heatmap_cell_style,
                );
                line_spans.push(Span::styled(HEATMAP_CELL, style));
            }

            lines.push(Line::from(line_spans));
        }
    }

    lines.push(Line::from(vec![
        Span::styled(HEATMAP_CELL, Style::default().fg(Color::DarkGray)),
        Span::raw(" なし  "),
        Span::styled(HEATMAP_CELL, Style::default().fg(Color::Red)),
        Span::raw(" 全不合格  "),
        Span::styled(HEATMAP_CELL, Style::default().fg(Color::Yellow)),
        Span::raw(" 混在"),
    ]));
    lines.push(Line::from(vec![
        Span::styled(HEATMAP_CELL, Style::default().fg(Color::LightGreen)),
        Span::raw(" 良  "),
        Span::styled(HEATMAP_CELL, Style::default().fg(Color::Green)),
        Span::raw(" 優  "),
        Span::styled(
            HEATMAP_CELL,
            Style::default().fg(Color::Rgb(0, 255, 0)).bold(),
        ),
        Span::raw(" 全合格  "),
        Span::styled(HEATMAP_CELL, Style::default().fg(HEATMAP_REVIEW_COLOR)),
        Span::raw(" 要確認"),
    ]));

    Text::from(lines)
}

fn create_bar_chart_without_badges(weekly_stats: &[WeeklyStats], width: usize) -> Text<'static> {
    let mut lines = Vec::new();

    let max_value = weekly_stats
        .iter()
        .map(|week| {
            week.counts
                .correct
                .max(week.counts.incorrect)
                .max(week.counts.review)
        })
        .max()
        .unwrap_or(1);
    let max_bar_width = width.saturating_sub(19);
    for week in weekly_stats {
        let rows = [
            (week.counts.correct, "合格", Color::Green),
            (week.counts.incorrect, "不合格", Color::Red),
            (week.counts.review, "要確認", Color::Yellow),
        ];
        let week_label = format!("第{}週 ", week.week_number);
        for (index, (count, label, color)) in rows.into_iter().enumerate() {
            let prefix = if index == 0 { &week_label } else { "       " };
            let bars = calculate_bar_height(count, max_value, max_bar_width);
            lines.push(Line::from(vec![
                Span::raw(format!("{prefix}{label} {count} ")),
                Span::styled(HEATMAP_CELL.repeat(bars), Style::default().fg(color)),
            ]));
        }
    }
    Text::from(lines)
}

fn get_heatmap_cell_style(stats: &DailyStats) -> Style {
    if stats.review > 0 {
        return Style::default().fg(HEATMAP_REVIEW_COLOR);
    }
    let correct = stats.correct;
    let total = correct + stats.incorrect;
    if total == 0 {
        return Style::default().fg(Color::DarkGray);
    }

    if correct == 0 {
        return Style::default().fg(Color::Red);
    }

    if correct == total {
        return Style::default().fg(Color::Rgb(0, 255, 0)).bold();
    }

    let color = if correct.saturating_mul(10) >= total.saturating_mul(8) {
        Color::Green
    } else if correct.saturating_mul(10) >= total.saturating_mul(5) {
        Color::LightGreen
    } else {
        Color::Yellow
    };

    Style::default().fg(color)
}

fn calculate_bar_height(value: usize, max_value: usize, max_len: usize) -> usize {
    if max_value == 0 {
        return 0;
    }
    value.saturating_mul(max_len) / max_value
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, buffer::Cell};

    #[test]
    fn weekly_chart_uses_colored_squares_for_nonzero_counts() {
        let weeks = [
            WeeklyStats {
                week_number: 1,
                counts: DailyStats {
                    correct: 3,
                    incorrect: 2,
                    review: 1,
                },
            },
            WeeklyStats {
                week_number: 2,
                counts: DailyStats::default(),
            },
        ];
        let chart = create_bar_chart_without_badges(&weeks, 22);
        let bars: Vec<_> = chart
            .lines
            .iter()
            .filter_map(|line| line.spans.get(1))
            .map(|span| (span.content.as_ref(), span.style.fg))
            .collect();

        assert_eq!(
            bars,
            [
                ("■■■", Some(Color::Green)),
                ("■■", Some(Color::Red)),
                ("■", Some(Color::Yellow)),
                ("", Some(Color::Green)),
                ("", Some(Color::Red)),
                ("", Some(Color::Yellow)),
            ]
        );
    }

    fn date(year: i16, month: i8, day: i8) -> Result<Date, String> {
        Date::new(year, month, day).map_err(|error| error.to_string())
    }

    fn text_content(text: Text<'static>) -> Vec<String> {
        text.lines
            .into_iter()
            .map(|line| {
                line.spans
                    .into_iter()
                    .map(|span| span.content.into_owned())
                    .collect::<String>()
            })
            .collect()
    }

    fn cyan_heatmap_cells(buffer: &ratatui::buffer::Buffer) -> usize {
        buffer
            .content()
            .iter()
            .filter(|cell| cell.symbol() == "■" && cell.fg == Color::Cyan)
            .count()
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn report_displays_scores_on_separate_rows_and_scrolls()
    -> Result<(), Box<dyn std::error::Error>> {
        let now = Timestamp::now();
        let mut stats: TrainingStats = serde_json::from_value(serde_json::json!({
            "results": [{
                "timestamp": now - jiff::SignedDuration::from_hours(12),
                "evaluation_version": "v3",
                "outcome": "pass"
            }]
        }))?;
        let mut scores =
            crate::evaluation::parse_jev_response(&crate::evaluation::tests::response())
                .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
        scores.critical_error = 0.5;
        let evaluation = crate::models::EvaluationScores {
            total_score: scores.total_score(),
            scores,
            judgment: crate::evaluation::Judgment::Review,
            improvements: ["a".into(), "b".into(), "c".into()],
        };
        for age_days in [390, 330, 0] {
            stats.results.push(crate::models::TrainingResult::new(
                now - jiff::SignedDuration::from_hours(age_days * 24),
                crate::models::RecordedOutcome::Evaluated {
                    evaluation: evaluation.clone(),
                },
            ));
        }
        let mut terminal = Terminal::new(TestBackend::new(100, 30))?;
        let rendered_text = |buffer: &ratatui::buffer::Buffer| -> String {
            buffer
                .content()
                .chunks(usize::from(buffer.area.width))
                .map(|row| {
                    row.iter()
                        .map(Cell::symbol)
                        .collect::<String>()
                        .replace(' ', "")
                        + "\n"
                })
                .collect()
        };
        let mut scroll = 0;
        let completed = terminal
            .draw(|frame| render_unified_report(frame, frame.area(), &stats, &mut scroll))?;
        assert_eq!(
            cyan_heatmap_cells(completed.buffer),
            3,
            "the heatmap should include the two in-range records and the legend"
        );
        let rendered = rendered_text(completed.buffer);
        for expected in [
            "日次(過去12か月)",
            "週次(過去4週)",
            "↑/↓・k/j",
            "要確認1",
            "第4週",
        ] {
            assert!(
                rendered.contains(expected),
                "missing {expected}\n{rendered}"
            );
        }
        let monthly_rows: Vec<_> = rendered
            .lines()
            .filter_map(|line| line.split('│').nth(1))
            .collect();
        assert!(
            monthly_rows.windows(8).any(|rows| matches!(rows, [
            "採点済みトレーニング・2回",
            "平均/中央値",
            "明示情報（4点満点）3.5/3.5",
            "全体の意味（4点満点）4.0/4.0",
            "関係・推論（4点満点）4.0/4.0",
            "総合得点（100点満点）96.0/96.0",
            "",
            heatmap_row,
        ] if heatmap_row.starts_with('日'))),
            "{rendered}"
        );
        assert_eq!(rendered.matches("要確認0").count(), 3);
        let mut terminal = Terminal::new(TestBackend::new(80, 17))?;
        scroll = u16::MAX;
        let completed = terminal
            .draw(|frame| render_unified_report(frame, frame.area(), &stats, &mut scroll))?;
        assert!(scroll > 0 && scroll < u16::MAX);
        assert_eq!(
            cyan_heatmap_cells(completed.buffer),
            2,
            "the wrapped heatmap should show today's record and the legend at the bottom"
        );
        let rendered = rendered_text(completed.buffer);
        assert!(rendered.contains("■要確認"), "{rendered}");
        assert!(rendered.contains("バディLv.1"), "{rendered}");
        assert!(rendered.contains("経験値:0/5"), "{rendered}");
        Ok(())
    }

    #[test]
    fn heatmap_uses_weekdays_as_rows_from_sunday_to_saturday() -> Result<(), String> {
        let today = date(2026, 7, 2)?;
        let sunday = date(2026, 6, 28)?;
        let daily_stats = HashMap::from([
            (
                sunday,
                DailyStats {
                    correct: 0,
                    incorrect: 1,
                    review: 0,
                },
            ),
            (
                today,
                DailyStats {
                    correct: 1,
                    incorrect: 0,
                    review: 0,
                },
            ),
        ]);
        let heatmap = create_heatmap_for_date(&daily_stats, today, daily_report_days(today), 80);
        let last_cell_color = |row: usize| {
            heatmap
                .lines
                .get(row)
                .and_then(|line| line.spans.last())
                .and_then(|span| span.style.fg)
        };
        if last_cell_color(0) != Some(Color::Red)
            || last_cell_color(4) != Some(Color::Rgb(0, 255, 0))
        {
            return Err("Sunday and Thursday data should stay on their corresponding rows".into());
        }
        let lines = text_content(heatmap);

        let weekday_rows = lines
            .get(0..7)
            .ok_or_else(|| "heatmap did not render all weekday rows".to_string())?;
        let weekday_labels = weekday_rows
            .iter()
            .map(|line| {
                line.chars()
                    .next()
                    .ok_or_else(|| "weekday row was empty".to_string())
            })
            .collect::<Result<String, String>>()?;

        if weekday_labels != "日月火水木金土" {
            return Err(format!("unexpected weekday labels: {weekday_labels}"));
        }
        Ok(())
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn heatmap_displays_review_cells_and_legend_as_cyan_squares() -> Result<(), String> {
        let today = date(2026, 7, 2)?;
        let yesterday = date(2026, 7, 1)?;
        let daily_stats = HashMap::from([
            (
                today,
                DailyStats {
                    correct: 1,
                    incorrect: 1,
                    review: 1,
                },
            ),
            (
                yesterday,
                DailyStats {
                    review: 1,
                    ..DailyStats::default()
                },
            ),
        ]);
        let heatmap = create_heatmap_for_date(&daily_stats, today, daily_report_days(today), 80);
        let cyan_squares = heatmap.lines.iter().filter_map(|line| {
            line.spans
                .iter()
                .find(|span| span.style.fg == Some(Color::Cyan))
        });
        assert_eq!(
            cyan_squares
                .map(|span| span.content.as_ref())
                .collect::<Vec<_>>(),
            ["■"; 3]
        );
        Ok(())
    }

    #[test]
    fn heatmap_uses_unicode_blocks_without_ascii_cell_fallbacks() -> Result<(), String> {
        let today = date(2026, 7, 2)?;
        let mut daily_stats = HashMap::new();
        daily_stats.insert(
            today,
            DailyStats {
                correct: 1,
                incorrect: 0,
                review: 0,
            },
        );

        let rendered = text_content(create_heatmap_for_date(
            &daily_stats,
            today,
            daily_report_days(today),
            80,
        ))
        .join("\n");

        if !rendered.contains(HEATMAP_CELL) {
            return Err("heatmap did not contain unicode block cells".to_string());
        }
        if rendered.contains("##") {
            return Err("heatmap contained deprecated ## cells".to_string());
        }
        if rendered.contains("--") {
            return Err("heatmap contained deprecated -- cells".to_string());
        }
        Ok(())
    }

    #[test]
    fn heatmap_uses_compact_week_columns_without_header() -> Result<(), String> {
        let today = date(2025, 12, 31)?;
        let expected_cell_count = 53;
        let heatmap = create_heatmap_for_date(&HashMap::new(), today, daily_report_days(today), 80);
        if heatmap
            .lines
            .iter()
            .take(7)
            .any(|row| row.width() != expected_cell_count + 3)
        {
            return Err("weekday rows should fit 53 single-column cells and the label".into());
        }
        let lines = text_content(heatmap);
        let first_line = lines
            .first()
            .ok_or_else(|| "heatmap did not render any rows".to_string())?;

        if first_line.starts_with(' ') || first_line.contains("06/03") {
            return Err(format!(
                "heatmap rendered an unexpected header: {first_line}"
            ));
        }

        let weekday_rows = lines
            .get(0..7)
            .ok_or_else(|| "heatmap did not render all weekday rows".to_string())?;
        for row in weekday_rows {
            let cells = row
                .get("日 ".len()..)
                .ok_or_else(|| format!("row was too short: {row}"))?;
            let cell_count = cells.chars().count();
            if cell_count != expected_cell_count {
                return Err(format!(
                    "expected {expected_cell_count} week columns, got {cell_count}"
                ));
            }
            if cells.contains(' ') {
                return Err(format!("heatmap cells were not compact: {row}"));
            }
        }
        Ok(())
    }

    #[test]
    fn daily_report_twelve_month_period_handles_leap_years() -> Result<(), String> {
        for (year, expected_days) in [(2024, 366), (2025, 365)] {
            let today = date(year, 12, 31)?;
            let first_day = date(year, 1, 1)?;
            let days = daily_report_days(today);
            let start =
                today - DateSpan::new().days(i64::try_from(days - 1).map_err(|e| e.to_string())?);
            if start != first_day || days != expected_days {
                return Err(format!(
                    "expected {expected_days} days from {first_day} to {today}, got {days} days from {start}"
                ));
            }
        }
        Ok(())
    }

    #[test]
    fn heatmap_marks_out_of_range_cells_as_empty() -> Result<(), String> {
        let today = date(2026, 7, 2)?;
        let lines = text_content(create_heatmap_for_date(
            &HashMap::new(),
            today,
            daily_report_days(today),
            80,
        ));
        let saturday_row = lines
            .get(6)
            .ok_or_else(|| "heatmap did not render saturday row".to_string())?;
        let friday_row = lines
            .get(5)
            .ok_or_else(|| "heatmap did not render friday row".to_string())?;

        if !saturday_row.ends_with('□') {
            return Err(format!(
                "last saturday cell should be out of range: {saturday_row}"
            ));
        }
        if !friday_row.ends_with('□') {
            return Err(format!(
                "last friday cell should be out of range: {friday_row}"
            ));
        }
        Ok(())
    }
}
