use crate::app::MENU_OPTIONS;
use crate::evaluation::SCORE_LABELS;
use crate::models::{BadgeType, Buddy, DailyStats, WeeklyStats};
use crate::stats::{
    CUMULATIVE_BADGE_INTERVAL, STREAK_BADGE_INTERVAL, TrainingStats, required_exp_for_level,
};
use crate::stats_analysis::get_recent_evaluation_summary;
use jiff::{Span as DateSpan, Timestamp, civil::Date, tz::TimeZone};
use ratatui::{
    prelude::*,
    widgets::{Block, Borders, Paragraph},
};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const DAILY_REPORT_MONTHS: i32 = 12;
const WEEKS_TO_SHOW: usize = 8;
const BUDDY_EXP_BAR_WIDTH: u32 = 10;
const BUDDY_FRAME_MS: i64 = 500;
const HEATMAP_CELL: &str = "■";
const HEATMAP_REVIEW_COLOR: Color = Color::Cyan;
const HEATMAP_EMPTY_CELL: &str = "□";
const HEATMAP_LABEL_SUFFIX: &str = " ";
const HEATMAP_LABEL_WIDTH: usize = 3;
const HEATMAP_MONTH_LABEL_MAX_WIDTH: usize = 4;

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

pub fn next_buddy_frame() -> Instant {
    let now = Instant::now();
    let elapsed = Timestamp::now().as_millisecond().rem_euclid(BUDDY_FRAME_MS);
    now + Duration::from_millis((BUDDY_FRAME_MS - elapsed).unsigned_abs())
}

fn get_buddy_ascii(level: u32) -> &'static str {
    let frame = (Timestamp::now().as_millisecond() / BUDDY_FRAME_MS) % 2;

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

fn render_badge_section(
    frame: &mut Frame,
    area: Rect,
    stats: &TrainingStats,
    character_count: Option<u16>,
) -> [Rect; MENU_OPTIONS.len()] {
    let progress = stats.badge_progress(character_count);
    let show_badge_counts = character_count.is_some() || stats.results.is_empty();
    let streak = if progress.streak == 0 && !show_badge_counts {
        "連続正解:".to_string()
    } else {
        let icon = if progress.streak > 0 && progress.streak.is_multiple_of(STREAK_BADGE_INTERVAL) {
            " 🔥"
        } else {
            ""
        };
        format!("連続正解: {}{icon}", progress.streak)
    };

    let mut lines = vec![
        Line::default(),
        Line::default(),
        Line::from(streak).yellow(),
    ];
    if show_badge_counts {
        let consecutive = progress
            .badges
            .iter()
            .filter(|badge| matches!(badge.badge_type, BadgeType::ConsecutiveStreak(_)))
            .count();
        let cumulative = progress.badges.len() - consecutive;
        lines.push(Line::from(format!("獲得済み (連続): {consecutive}")));
        lines.push(Line::from(format!("獲得済み (累積): {cumulative}")));
    }
    if progress.total_correct > 0
        && progress
            .total_correct
            .is_multiple_of(CUMULATIVE_BADGE_INTERVAL)
    {
        lines.push(Line::from(format!("累積正解: {} ⭐️", progress.total_correct)).cyan());
    }

    if !show_badge_counts {
        let mut consecutive = vec![Span::raw("獲得済み (連続): ")];
        let mut cumulative = vec![Span::raw("獲得済み (累積): ")];
        for badge in progress.badges {
            let line = match badge.badge_type {
                BadgeType::ConsecutiveStreak(_) => &mut consecutive,
                BadgeType::CumulativeMilestone(_) => &mut cumulative,
            };
            line.push(Span::raw(format!(
                "{}{} ",
                badge.get_icon(),
                badge.get_display_text()
            )));
        }
        for line in [consecutive, cumulative] {
            if line.len() > 1 {
                lines.push(Line::from(line));
            }
        }
    }
    frame.render_widget(Paragraph::new(lines), area);

    let mut buttons = [Rect::ZERO; MENU_OPTIONS.len()];
    let y = area.y.saturating_add(1);
    let mut x = area.x;
    for (target, count) in buttons.iter_mut().zip(MENU_OPTIONS) {
        let label = format!(" {count} ");
        let Ok(width) = u16::try_from(label.len()) else {
            break;
        };
        if y >= area.bottom() || x.saturating_add(width) > area.right() {
            break;
        }
        let button = Rect::new(x, y, width, 1);
        let mut style = Style::default().add_modifier(Modifier::REVERSED);
        if character_count == Some(count) {
            style = style.bold();
        }
        frame.render_widget(Paragraph::new(label).style(style), button);
        *target = button;
        x = button.right().saturating_add(1);
    }
    buttons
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
        Line::default(),
        Line::from("┌────────────┬───────┬───────┬────────┐"),
        Line::from("│ 項目       │  満点 │  平均 │ 中央値 │"),
        Line::from("├────────────┼───────┼───────┼────────┤"),
    ];
    let labels = SCORE_LABELS
        .into_iter()
        .map(|label| (label, 4))
        .chain([("総合得点", 100)]);
    for ((label, max_score), score) in labels.zip(reading.scores) {
        if let Some(score) = score {
            let padding = 10 - Span::raw(label).width();
            lines.push(Line::from(format!(
                "│ {label}{:padding$} │ {max_score:>5} │ {:>5.1} │ {:>6.1} │",
                "", score.average, score.median
            )));
        }
    }
    lines.push(Line::from("└────────────┴───────┴───────┴────────┘"));
    lines
}

pub const REPORT_TITLE: &str = "レポート (r:閉じる)";

pub struct ReportState<'a> {
    pub panels: &'a mut [Rect; 2],
    pub cells: &'a mut Vec<(Position, Date)>,
    pub daily: &'a mut u16,
    pub weekly: &'a mut u16,
}

pub fn render_unified_report(
    frame: &mut Frame,
    area: Rect,
    stats: &TrainingStats,
    view: &mut ReportState<'_>,
    character_count: Option<u16>,
) -> [Rect; MENU_OPTIONS.len()] {
    view.cells.clear();
    *view.panels = [Rect::ZERO; 2];
    let now = Timestamp::now();
    let block = Block::default().title(REPORT_TITLE);

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let vertical_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(6), Constraint::Min(0)])
        .split(inner);
    let [top_area, bottom_area] = vertical_layout.as_ref() else {
        return [Rect::ZERO; MENU_OPTIONS.len()];
    };

    let top_layout = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(80), Constraint::Percentage(20)])
        .split(*top_area);
    let [badge_area, buddy_area] = top_layout.as_ref() else {
        return [Rect::ZERO; MENU_OPTIONS.len()];
    };

    let buttons = render_badge_section(frame, *badge_area, stats, character_count);

    render_buddy_section(frame, *buddy_area, &stats.buddy);

    let horizontal_layout = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
        .split(*bottom_area);
    let [monthly_area, weekly_area] = horizontal_layout.as_ref() else {
        return buttons;
    };

    *view.panels = [*monthly_area, *weekly_area];
    render_daily_section(frame, *monthly_area, stats, now, view);
    render_weekly_section(frame, *weekly_area, stats, now, view.weekly);
    buttons
}

fn render_buddy_section(frame: &mut Frame, area: Rect, buddy: &Buddy) {
    let buddy_block = Block::default()
        .title(format!("バディ Lv.{}", buddy.level))
        .borders(Borders::ALL);
    let buddy_inner = buddy_block.inner(area);
    frame.render_widget(buddy_block, area);

    let buddy_ascii = get_buddy_ascii(buddy.level);
    let required_exp = required_exp_for_level(buddy.level);
    let exp = buddy.exp;
    let filled = exp.min(required_exp) * BUDDY_EXP_BAR_WIDTH / required_exp;
    let progress = "█".repeat(filled as usize);
    let remaining = "░".repeat((BUDDY_EXP_BAR_WIDTH - filled) as usize);
    let exp_text = format!("{exp}/{required_exp}");
    let exp_bar = Line::from(format!("[{progress}{remaining}] {exp_text}"));
    let exp_line = if exp_bar.width() <= usize::from(buddy_inner.width) {
        exp_bar
    } else {
        Line::from(exp_text)
    };
    let mut buddy_text = Text::from(buddy_ascii);
    buddy_text.lines.push(exp_line);
    let buddy_paragraph = Paragraph::new(buddy_text);
    frame.render_widget(buddy_paragraph, buddy_inner);
}

fn render_daily_section(
    frame: &mut Frame,
    area: Rect,
    stats: &TrainingStats,
    now: Timestamp,
    view: &mut ReportState<'_>,
) {
    let zone = TimeZone::system();
    let today = zone.to_datetime(now).date();
    let days = daily_report_days(today);
    let daily_stats = stats.get_daily_stats(days, today, &zone);
    let monthly_block = Block::default()
        .title(format!("日次 (過去{DAILY_REPORT_MONTHS}か月)"))
        .title_bottom(Line::from(" ↑/↓・k/j ").right_aligned())
        .borders(Borders::ALL);
    let monthly_inner = monthly_block.inner(area);
    frame.render_widget(monthly_block, area);
    let mut lines = render_evaluation_summary(stats, days, today, &zone);
    lines.push(Line::default());
    let header_rows = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let heatmap = create_heatmap_for_date(
        &daily_stats,
        today,
        days,
        usize::from(monthly_inner.width),
        view.cells,
    );
    lines.extend(heatmap.lines);
    let max_scroll = lines
        .len()
        .saturating_sub(usize::from(monthly_inner.height));
    *view.daily = (*view.daily).min(u16::try_from(max_scroll).unwrap_or(u16::MAX));
    view.cells.retain_mut(|(position, _)| {
        let Some(row) = (header_rows + position.y).checked_sub(*view.daily) else {
            return false;
        };
        if row >= monthly_inner.height || position.x >= monthly_inner.width {
            return false;
        }
        position.x += monthly_inner.x;
        position.y = monthly_inner.y + row;
        true
    });
    frame.render_widget(
        Paragraph::new(lines).scroll((*view.daily, 0)),
        monthly_inner,
    );
}

fn render_weekly_section(
    frame: &mut Frame,
    area: Rect,
    stats: &TrainingStats,
    now: Timestamp,
    weekly_scroll: &mut u16,
) {
    let weekly_stats = stats.get_weekly_stats(WEEKS_TO_SHOW, now);
    let mut weekly_block = Block::default()
        .title(format!("週次 (過去{WEEKS_TO_SHOW}週)"))
        .borders(Borders::ALL);
    let weekly_inner = weekly_block.inner(area);
    let chart = create_bar_chart_without_badges(&weekly_stats, usize::from(weekly_inner.width));
    let max_scroll = chart
        .height()
        .saturating_sub(usize::from(weekly_inner.height));
    *weekly_scroll = (*weekly_scroll).min(u16::try_from(max_scroll).unwrap_or(u16::MAX));
    if max_scroll > 0 {
        weekly_block = weekly_block.title_bottom(Line::from(" Shift+↑/↓ ").right_aligned());
    }
    frame.render_widget(weekly_block, area);
    let paragraph = Paragraph::new(chart).scroll((*weekly_scroll, 0));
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
    cells: &mut Vec<(Position, Date)>,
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

    let weeks_per_section = width
        .saturating_sub(HEATMAP_LABEL_WIDTH + HEATMAP_MONTH_LABEL_MAX_WIDTH - 1)
        .max(1);
    for weeks in week_starts.chunks(weeks_per_section) {
        let mut month_labels = String::new();
        let mut label_end = 0;
        for (column, week_start) in weeks.iter().copied().enumerate() {
            let week_end = (week_start + DateSpan::new().days(6)).min(today);
            let month_start = week_end.first_of_month();
            if month_start >= week_start.max(start_date) {
                let label = format!("{}月", month_start.month());
                let label_column = HEATMAP_LABEL_WIDTH + column;
                month_labels.push_str(&" ".repeat(label_column - label_end));
                label_end = label_column + Span::raw(&label).width();
                month_labels.push_str(&label);
            }
        }
        lines.push(Line::raw(month_labels));

        for (weekday_index, weekday_label) in (0..).zip(weekdays) {
            let mut line_spans = Vec::new();
            line_spans.push(Span::raw(format!("{weekday_label}{HEATMAP_LABEL_SUFFIX}")));

            let row = u16::try_from(lines.len()).unwrap_or(u16::MAX);
            for (column, week_start) in (HEATMAP_LABEL_WIDTH..).zip(weeks) {
                let date = *week_start + DateSpan::new().days(weekday_index);
                if date < start_date || date > today {
                    line_spans.push(Span::raw(HEATMAP_EMPTY_CELL));
                    continue;
                }

                let column = u16::try_from(column).unwrap_or(u16::MAX);
                cells.push((Position::new(column, row), date));
                let style = daily_stats.get(&date).map_or_else(
                    || Style::default().fg(Color::DarkGray),
                    get_heatmap_cell_style,
                );
                line_spans.push(Span::styled(HEATMAP_CELL, style));
            }

            lines.push(Line::from(line_spans));
        }
    }

    lines.push(Line::default());
    lines.push(Line::from(vec![
        Span::styled(HEATMAP_CELL, Style::default().fg(Color::DarkGray)),
        Span::raw(" なし  "),
        Span::styled(HEATMAP_CELL, Style::default().fg(Color::Red)),
        Span::raw(" 不合格  "),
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
        Span::raw(" 合格  "),
        Span::styled(HEATMAP_CELL, Style::default().fg(HEATMAP_REVIEW_COLOR)),
        Span::raw(" 要確認"),
    ]));

    Text::from(lines)
}

fn create_bar_chart_without_badges(weekly_stats: &[WeeklyStats], width: usize) -> Text<'static> {
    let mut chart_rows = Vec::new();
    for week in weekly_stats {
        let rows = [
            (week.counts.correct, "合格", Color::Green),
            (week.counts.incorrect, "不合格", Color::Red),
            (week.counts.review, "要確認", Color::Yellow),
        ];
        let week_label = format!("第{}週", week.week_number);
        for (index, (count, label, color)) in rows.into_iter().enumerate() {
            let prefix = if index == 0 { week_label.as_str() } else { "" };
            let label_padding = 6 - Span::raw(label).width();
            let prefix_width = Span::raw(&week_label).width() - Span::raw(prefix).width();
            let caption = Span::raw(format!(
                "{prefix}{:prefix_width$} {label}{:label_padding$} {count} ",
                "", ""
            ));
            chart_rows.push((caption, count, color));
        }
    }
    let caption_width = chart_rows
        .iter()
        .map(|(label, _, _)| label.width())
        .max()
        .unwrap_or(0);
    let max_count = chart_rows
        .iter()
        .map(|(_, count, _)| *count)
        .max()
        .unwrap_or(0);
    let max_bar_width = width.saturating_sub(caption_width);
    Text::from_iter(chart_rows.into_iter().map(|(mut caption, count, color)| {
        let padding = caption_width - caption.width();
        caption.content.to_mut().push_str(&" ".repeat(padding));
        let bars = calculate_bar_width(count, max_count, max_bar_width);
        Line::from(vec![
            caption,
            Span::styled(HEATMAP_CELL.repeat(bars), Style::default().fg(color)),
        ])
    }))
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

fn calculate_bar_width(value: usize, max_value: usize, max_len: usize) -> usize {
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
                    correct: 12,
                    incorrect: 8,
                    review: 4,
                },
            },
            WeeklyStats {
                week_number: 2,
                counts: DailyStats::default(),
            },
        ];
        for (width, scale) in [(19, 1), (22, 2)] {
            let chart = create_bar_chart_without_badges(&weeks, width);
            let bars: Vec<_> = chart
                .lines
                .iter()
                .filter_map(|line| line.spans.get(1))
                .map(|span| (span.content.as_ref(), span.style.fg))
                .collect();

            assert_eq!(chart.lines.first().map(Line::width), Some(width));
            let filled = ["■■■".repeat(scale), "■■".repeat(scale), "■".repeat(scale)];
            assert_eq!(
                bars,
                [
                    (filled[0].as_str(), Some(Color::Green)),
                    (filled[1].as_str(), Some(Color::Red)),
                    (filled[2].as_str(), Some(Color::Yellow)),
                    ("", Some(Color::Green)),
                    ("", Some(Color::Red)),
                    ("", Some(Color::Yellow)),
                ]
            );
        }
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

    fn rendered_text(buffer: &ratatui::buffer::Buffer, width: usize) -> String {
        buffer
            .content()
            .chunks(usize::from(buffer.area.width))
            .map(|row| {
                row.iter()
                    .take(width)
                    .map(Cell::symbol)
                    .collect::<String>()
                    .replace(' ', "")
                    + "\n"
            })
            .collect()
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn empty_report_displays_zero_streak_and_badge_counts() -> Result<(), Box<dyn std::error::Error>>
    {
        let mut app = crate::app::App::default();
        app.enter_report_view();
        let mut terminal = Terminal::new(TestBackend::new(80, 24))?;
        let report = terminal.draw(|frame| crate::ui::render(&mut app, frame))?;

        let mut expected = ratatui::buffer::Buffer::empty(Rect::new(0, 0, 64, 3));
        let first_row = app.report_character_buttons[0].y + 1;
        let labels = ["連続正解: 0", "獲得済み (連続): 0", "獲得済み (累積): 0"];
        for (row, label) in (0..3).zip(labels) {
            expected.set_string(0, row, label, Style::default());
            let actual = (0..64).map(|column| report.buffer[(column, first_row + row)].symbol());
            let expected_row = (0..64).map(|column| expected[(column, row)].symbol());
            assert!(actual.eq(expected_row), "badge row must match {label}");
        }
        Ok(())
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn report_displays_scores_on_separate_rows_and_scrolls()
    -> Result<(), Box<dyn std::error::Error>> {
        let stats = report_score_history()?;
        let mut terminal = Terminal::new(TestBackend::new(120, 45))?;
        let mut scroll = 0;
        let mut weekly_scroll = u16::MAX;
        let render = |frame: &mut Frame, scroll: &mut u16, weekly: &mut u16| {
            render_unified_report(
                frame,
                frame.area(),
                &stats,
                &mut ReportState {
                    panels: &mut [Rect::ZERO; 2],
                    cells: &mut Vec::new(),
                    daily: scroll,
                    weekly,
                },
                None,
            );
        };
        let completed = terminal.draw(|frame| render(frame, &mut scroll, &mut weekly_scroll))?;
        assert_eq!(
            cyan_heatmap_cells(completed.buffer),
            3,
            "the heatmap should include the two in-range records and the legend"
        );
        let rendered = rendered_text(completed.buffer, 120);
        for expected in [
            "日次(過去12か月)",
            "週次(過去8週)",
            "↑/↓・k/j",
            "要確認1",
            "第4週",
            "[░░░░░░░░░░]0/30",
        ] {
            assert!(
                rendered.contains(expected),
                "missing {expected}\n{rendered}"
            );
        }
        let monthly = rendered_text(completed.buffer, 72);
        let monthly_rows: Vec<_> = monthly
            .lines()
            .filter_map(|line| line.strip_prefix('│')?.strip_suffix('│'))
            .collect();
        assert!(
            monthly_rows.windows(13).any(|rows| matches!(rows, [
            "採点済みトレーニング・2回",
            "",
            "┌────────────┬───────┬───────┬────────┐",
            "│項目│満点│平均│中央値│",
            "├────────────┼───────┼───────┼────────┤",
            "│明示情報│4│3.5│3.5│",
            "│全体の意味│4│4.0│4.0│",
            "│関係・推論│4│4.0│4.0│",
            "│総合得点│100│76.0│76.0│",
            "└────────────┴───────┴───────┴────────┘",
            "",
            month_labels,
            heatmap_row,
        ] if month_labels.contains('月') && heatmap_row.starts_with('日'))),
            "{rendered}"
        );
        assert!(monthly_rows.windows(3).any(|rows| matches!(rows, [
            saturday, "", legend
        ] if saturday.starts_with('土') && legend.starts_with("■なし"))));
        // Leave room for all seven weekdays, the blank row, and the two legend rows.
        let mut terminal = Terminal::new(TestBackend::new(80, 19))?;
        scroll = u16::MAX;
        let completed = terminal.draw(|frame| render(frame, &mut scroll, &mut weekly_scroll))?;
        assert!(scroll > 0 && scroll < u16::MAX);
        let rendered = rendered_text(completed.buffer, 80);
        assert_eq!(
            cyan_heatmap_cells(completed.buffer),
            2,
            "the wrapped heatmap should show today's record and the legend at the bottom\n{rendered}"
        );
        assert!(rendered.contains("■要確認"), "{rendered}");
        assert!(rendered.contains("バディLv.1"), "{rendered}");
        assert!(rendered.contains("│0/30│"), "{rendered}");
        Ok(())
    }

    fn report_score_history() -> Result<TrainingStats, Box<dyn std::error::Error>> {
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
                0,
                crate::models::RecordedOutcome::Evaluated {
                    evaluation: evaluation.clone(),
                },
            ));
        }
        Ok(stats)
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn report_scrolls_weekly_history_independently_in_a_short_viewport()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::evaluation::Outcome;
        use crate::models::{MigratedOutcome, MigratedRecord, RecordedOutcome, TrainingResult};

        let mut app = crate::app::App::default();
        app.stats.buddy.level = 2;
        app.stats.buddy.exp = 15;
        let passed = RecordedOutcome::Migrated(MigratedRecord {
            outcome: MigratedOutcome::Outcome(Outcome::Pass),
        });
        app.stats.results = vec![TrainingResult::new(Timestamp::now(), 400, passed); 30];
        app.enter_report_view();

        let mut terminal = Terminal::new(TestBackend::new(100, 30))?;
        let first = terminal
            .draw(|frame| crate::ui::render(&mut app, frame))?
            .buffer
            .clone();
        let initial = rendered_text(&first, 100);
        for expected in [
            "[█████░░░░░]15/30",
            "連続正解:",
            "累積正解:30⭐️",
            "評価スコアなし",
            "第1週",
            "Shift+↑/↓",
        ] {
            assert!(initial.contains(expected), "missing {expected}");
        }
        assert!(!initial.contains("バッジ"));
        assert!(!initial.contains("第8週"));
        assert!(
            first
                .content()
                .chunks(100)
                .skip(2)
                .take(6)
                .flat_map(|row| row.iter().take(80))
                .all(|cell| !["┌", "┐", "└", "┘", "─", "│"].contains(&cell.symbol()))
        );

        app.weekly_report_scroll = u16::MAX;
        let last = terminal
            .draw(|frame| crate::ui::render(&mut app, frame))?
            .buffer;
        assert!(rendered_text(last, 100).contains("第8週"));
        assert!(app.weekly_report_scroll > 0 && app.weekly_report_scroll < u16::MAX);
        for (before, after) in first.content().chunks(100).zip(last.content().chunks(100)) {
            assert_eq!(before.get(..60), after.get(..60));
        }

        let mut tall = Terminal::new(TestBackend::new(100, 40))?;
        let full = rendered_text(
            tall.draw(|frame| crate::ui::render(&mut app, frame))?
                .buffer,
            100,
        );
        assert!(full.contains("第1週") && full.contains("第8週"));
        assert_eq!(app.weekly_report_scroll, 0);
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
        let heatmap = create_heatmap_for_date(
            &daily_stats,
            today,
            daily_report_days(today),
            80,
            &mut Vec::new(),
        );
        let last_cell_color = |row: usize| {
            heatmap
                .lines
                .get(row)
                .and_then(|line| line.spans.last())
                .and_then(|span| span.style.fg)
        };
        if last_cell_color(1) != Some(Color::Red)
            || last_cell_color(5) != Some(Color::Rgb(0, 255, 0))
        {
            return Err("Sunday and Thursday data should stay on their corresponding rows".into());
        }
        let lines = text_content(heatmap);

        let weekday_rows = lines
            .get(1..8)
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
        let heatmap = create_heatmap_for_date(
            &daily_stats,
            today,
            daily_report_days(today),
            80,
            &mut Vec::new(),
        );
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
        for (color, label) in [(Color::Red, "不合格"), (Color::Rgb(0, 255, 0), "合格")] {
            assert!(heatmap.lines.iter().any(|line| {
                line.spans.windows(2).any(|spans| {
                    matches!(spans, [cell, text] if cell.style.fg == Some(color) && text.content.trim() == label)
                })
            }));
        }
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
            &mut Vec::new(),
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
    fn heatmap_uses_compact_week_columns_below_month_labels() -> Result<(), String> {
        let today = date(2025, 12, 31)?;
        let expected_cell_count = 53;
        let heatmap = create_heatmap_for_date(
            &HashMap::new(),
            today,
            daily_report_days(today),
            80,
            &mut Vec::new(),
        );
        if heatmap
            .lines
            .iter()
            .skip(1)
            .take(7)
            .any(|row| row.width() != expected_cell_count + 3)
        {
            return Err("weekday rows should fit 53 single-column cells and the label".into());
        }
        let lines = text_content(heatmap);
        let first_line = lines
            .first()
            .ok_or_else(|| "heatmap did not render any rows".to_string())?;

        if first_line != "   1月 2月 3月  4月 5月  6月 7月 8月  9月 10月11月 12月" {
            return Err(format!(
                "heatmap rendered an unexpected header: {first_line}"
            ));
        }

        let weekday_rows = lines
            .get(1..8)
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
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn heatmap_aligns_month_starts_in_wrapped_weeks() -> Result<(), String> {
        let today = date(2026, 11, 2)?;
        let rendered = create_heatmap_for_date(&HashMap::new(), today, 32, 10, &mut Vec::new());
        let lines = text_content(rendered);
        assert_eq!(lines.first().map(String::as_str), Some(""));
        assert_eq!(lines.get(8).map(String::as_str), Some("    11月"));

        let rendered = create_heatmap_for_date(&HashMap::new(), today, 33, 12, &mut Vec::new());
        let lines = text_content(rendered);
        assert_eq!(lines.first().map(String::as_str), Some("   10月 11月"));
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
            &mut Vec::new(),
        ));
        let saturday_row = lines
            .get(7)
            .ok_or_else(|| "heatmap did not render saturday row".to_string())?;
        let friday_row = lines
            .get(6)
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
