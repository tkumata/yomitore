use crate::app::{
    App, MENU_OPTIONS, OVERLAY_MARGIN, ResetChoice, SettingsError, SettingsFocus, ViewMode,
};
use crate::evaluation::{FEEDBACK_LABELS, JevEvaluation, Judgment, Outcome, SCORE_LABELS};
use crate::help;
use crate::reports;
use ratatui::crossterm::event::KeyCode;
use ratatui::{
    buffer::CellWidth,
    prelude::*,
    style::Modifier,
    text::{Line, Span, Text},
    widgets::{Block, Borders, Clear, Padding, Paragraph, Wrap},
};

const MENU_TITLE_ART: [&str; 6] = [
    "██╗   ██╗ ██████╗ ███╗   ███╗██╗████████╗ ██████╗ ██████╗ ███████╗",
    "╚██╗ ██╔╝██╔═══██╗████╗ ████║██║╚══██╔══╝██╔═══██╗██╔══██╗██╔════╝",
    " ╚████╔╝ ██║   ██║██╔████╔██║██║   ██║   ██║   ██║██████╔╝█████╗  ",
    "  ╚██╔╝  ██║   ██║██║╚██╔╝██║██║   ██║   ██║   ██║██╔══██╗██╔══╝  ",
    "   ██║   ╚██████╔╝██║ ╚═╝ ██║██║   ██║   ╚██████╔╝██║  ██║███████╗",
    "   ╚═╝    ╚═════╝ ╚═╝     ╚═╝╚═╝   ╚═╝    ╚═════╝ ╚═╝  ╚═╝╚══════╝",
];
const MENU_TITLE_COLOR: Color = Color::LightBlue;
const MENU_LOGO_GAP_HEIGHT: u16 = 1;
const MENU_TITLE_BLOCK_GAP_HEIGHT: u16 = 3;
const STATUS_BAR_HEIGHT: u16 = 3;
const REPORT_FOOTER_HEIGHT: u16 = STATUS_BAR_HEIGHT + 2;
const RESET_BUTTON_LABEL: &str = " 成績をリセットする ";
const RESET_YES_LABEL: &str = " Yes ";
const RESET_NO_LABEL: &str = " No ";

const HELP_TITLE: &str = "ヘルプ (↑/↓ or j/k:スクロール | h:閉じる)";
const EVALUATION_TITLE: &str =
    " 読解結果 (e:閉じる | Shift+↑/↓ or Shift+j/k:スクロール | n:次の問題) ";

#[derive(Clone, Copy)]
pub enum Shortcut {
    Menu(usize),
    Key(KeyCode),
    ControlS,
}

#[derive(Default)]
pub struct MouseTargets {
    pub pointer: Option<Position>,
    pub shortcuts: Vec<(Rect, Shortcut)>,
    pub report_panels: [Rect; 2],
}

fn cells(text: &str) -> u16 {
    u16::try_from(Line::raw(text).width()).unwrap_or(u16::MAX)
}

impl MouseTargets {
    fn label(&mut self, row: Rect, text: &str, label: &str, action: Shortcut) {
        if let Some((prefix, _)) = text.split_once(label) {
            let x = row.x.saturating_add(cells(prefix));
            let target = Rect::new(x, row.y, cells(label), 1).intersection(row);
            if !target.is_empty() {
                self.shortcuts.push((target, action));
            }
        }
    }

    fn dialog(&mut self, area: Rect, title: &str, label: &str, code: KeyCode) {
        self.shortcuts.clear();
        // Block titles round the left margin down when the remaining width is odd.
        let x = area.x + area.width.saturating_sub(cells(title)) / 2;
        let row = Rect::new(x, area.y, cells(title), 1).intersection(area);
        self.label(row, title, label, Shortcut::Key(code));
    }
}

fn highlight_hover(app: &App, frame: &mut Frame, pointer: Position) {
    let area = frame.area();
    let mut highlight = |rect: Rect| {
        if rect.contains(pointer) {
            let buffer = frame.buffer_mut();
            let style = if buffer[pointer].modifier.contains(Modifier::REVERSED) {
                Style::new().not_reversed()
            } else {
                Style::new().reversed()
            };
            buffer.set_style(rect, style);
        }
    };
    for &(rect, _) in &app.mouse.shortcuts {
        highlight(rect);
    }
    if app.help_scroll.is_some() || app.feedback_history.is_some() {
        return;
    }
    match app.view_mode {
        ViewMode::Settings => {
            let settings = &app.settings;
            for &rect in &settings.category_buttons {
                highlight(rect);
            }
            for &(_, rect) in &settings.delete_buttons {
                highlight(rect);
            }
            highlight(settings.save_button);
            highlight(settings.cancel_button);
            highlight(settings.add_button);
        }
        ViewMode::Report if app.report_reset_choice.is_some() => {
            let (yes, no) = report_reset_dialog_buttons(area);
            highlight(yes);
            highlight(no);
        }
        ViewMode::Report => {
            highlight(report_reset_button(area));
            for rect in app.report_character_buttons {
                highlight(rect);
            }
            for &(position, _) in &app.heatmap_cells {
                highlight(Rect::new(position.x, position.y, 1, 1));
            }
        }
        _ => {}
    }
}

pub fn render(app: &mut App, frame: &mut Frame) {
    app.mouse.shortcuts.clear();
    app.update_terminal_size(frame.area().width, frame.area().height);

    match app.view_mode {
        ViewMode::Menu => render_menu_view(app, frame),
        ViewMode::Report => render_report_view(app, frame),
        ViewMode::Settings => render_settings_view(app, frame),
        ViewMode::Normal | ViewMode::Editing => render_training_view(app, frame),
    }

    let overlay_area = app.calculate_overlay_area();
    if let Some(scroll) = &mut app.help_scroll {
        render_help_overlay(frame, overlay_area, scroll, help::HELP_CONTENT);
        app.mouse
            .dialog(overlay_area, HELP_TITLE, "h:閉じる", KeyCode::Char('h'));
    }
    if let Some(pointer) = app.mouse.pointer.filter(|p| frame.area().contains(*p)) {
        highlight_hover(app, frame, pointer);
    }
}

fn render_training_view(app: &mut App, frame: &mut Frame) {
    let main_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(STATUS_BAR_HEIGHT),
        ])
        .split(frame.area());

    let [header_area, body_area, status_area] = main_layout.as_ref() else {
        return;
    };
    render_header(app, frame, *header_area);

    let content_layout = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(*body_area);
    let [original_area, summary_area] = content_layout.as_ref() else {
        return;
    };

    render_original_text(app, frame, *original_area);
    render_summary_input(app, frame, *summary_area);
    render_status_bar(app, frame, *status_area);

    if app.show_evaluation_overlay {
        render_evaluation_overlay(app, frame);
        let row = app.calculate_overlay_area().inner(Margin::new(1, 0));
        app.mouse.shortcuts.clear();
        app.mouse.label(
            row,
            EVALUATION_TITLE,
            "e:閉じる",
            Shortcut::Key(KeyCode::Char('e')),
        );
        if app.pending_evaluation.is_none() {
            app.mouse.label(
                row,
                EVALUATION_TITLE,
                "n:次の問題",
                Shortcut::Key(KeyCode::Char('n')),
            );
        }
    }
}

fn render_header(app: &App, frame: &mut Frame, area: Rect) {
    let title = if app.diagnosis_mode {
        " yomitore: 診断モード (成績は保存しません) "
    } else {
        " yomitore: 読解力トレーニング "
    };
    let title = Paragraph::new(title)
        .style(Style::new().bold())
        .alignment(Alignment::Center);
    frame.render_widget(title, area);
}

fn render_original_text(app: &mut App, frame: &mut Frame, area: Rect) {
    let block = Block::default()
        .title("原文 (↑/↓ or j/k:スクロール)")
        .borders(Borders::ALL);
    let inner = block.inner(area);
    let text = app
        .original_text
        .as_deref()
        .or(app.generation_error.as_deref())
        .unwrap_or("原文を生成中...");
    let lines = wrap_lines_to_cells(text.lines().map(Line::raw), inner.width);
    let max_scroll = lines.len().saturating_sub(usize::from(inner.height));
    app.original_text_scroll = app
        .original_text_scroll
        .min(u16::try_from(max_scroll).unwrap_or(u16::MAX));
    let paragraph = Paragraph::new(lines)
        .scroll((app.original_text_scroll, 0))
        .block(block);
    frame.render_widget(paragraph, area);
}

fn wrap_lines_to_cells<'a>(
    source_lines: impl IntoIterator<Item = Line<'a>>,
    width: u16,
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    // Ratatui 0.30.2 can wrap a wide grapheme across the pane border.
    for source_line in source_lines {
        let mut spans = Vec::new();
        let mut line_width = 0;
        for span in source_line.spans {
            let mut text = String::new();
            for grapheme in span.styled_graphemes(Style::default()) {
                let grapheme_width = grapheme.symbol.cell_width();
                if grapheme_width > width {
                    continue;
                }
                if grapheme_width > width - line_width {
                    spans.push(Span::styled(std::mem::take(&mut text), span.style));
                    lines.push(Line::from(std::mem::take(&mut spans)));
                    line_width = 0;
                }
                text.push_str(grapheme.symbol);
                line_width += grapheme_width;
            }
            spans.push(Span::styled(text, span.style));
        }
        lines.push(Line::from(spans));
    }
    lines
}

fn render_summary_input(app: &mut App, frame: &mut Frame, area: Rect) {
    let title = "要約 (i:入力 | Esc:戻る | Ctrl+S:送信)";

    let row = area.inner(Margin::new(1, 0));
    if app.view_mode == ViewMode::Editing {
        app.mouse
            .label(row, title, "Esc:戻る", Shortcut::Key(KeyCode::Esc));
        app.mouse
            .label(row, title, "Ctrl+S:送信", Shortcut::ControlS);
    } else if app.original_text.is_some() && app.pending_evaluation.is_none() {
        app.mouse
            .label(row, title, "i:入力", Shortcut::Key(KeyCode::Char('i')));
    }

    let border_style = if app.view_mode == ViewMode::Editing {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default()
    };

    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .border_style(border_style);

    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.is_empty() {
        return;
    }
    frame.render_widget(&app.summary_input, inner);
    if app.view_mode == ViewMode::Editing {
        let cursor = app.summary_input.screen_cursor();
        let (top, left) = app.summary_input.scroll_offset();
        let x = cursor.col.saturating_sub(usize::from(left));
        let y = cursor.row.saturating_sub(usize::from(top));
        if let Ok(y) = u16::try_from(y)
            && y < inner.height
        {
            let x = u16::try_from(x).unwrap_or(u16::MAX).min(inner.width - 1);
            frame.set_cursor_position((inner.x + x, inner.y + y));
        }
    }
}

fn prepare_overlay(frame: &mut Frame, area: Rect) {
    let full_area = frame.area();
    // shortcut: the terminal chooses the dim intensity, until its theme colors are available.
    frame.buffer_mut().set_style(full_area, Style::new().dim());
    frame.render_widget(
        Clear,
        area.outer(Margin::new(OVERLAY_MARGIN, OVERLAY_MARGIN)),
    );
}

pub fn format_evaluation_display(
    parsed: &JevEvaluation,
    total_score: u8,
    judgment: Judgment,
    improvements: &[String; 3],
) -> Text<'static> {
    let score_color = match total_score {
        0..=60 => Color::Red,
        61..=80 => Color::Cyan,
        _ => Color::Green,
    };
    let probability_color = if judgment == Judgment::CriticalError {
        Color::Red
    } else {
        Color::White
    };
    let mut probability = format!("{:.2}%", parsed.critical_error * 100.0);
    if judgment == Judgment::Review {
        // Keep rounding from placing a review on the wrong side of a threshold.
        match probability.as_str() {
            "30.00%" => probability = "30%超".into(),
            "70.00%" => probability = "70%未満".into(),
            _ => {}
        }
    }
    let mut text = Text::from(vec![
        Line::from(vec![
            Span::raw("- 総合得点: "),
            Span::styled(total_score.to_string(), Style::new().fg(score_color)),
            Span::raw("点"),
        ]),
        Line::default(),
        Line::raw(format!("- 評価: {}", judgment.label())),
        Line::from(vec![
            Span::raw("- 重大な読み違いの確率: "),
            Span::styled(probability, Style::new().fg(probability_color)),
        ]),
    ]);
    for (label, (score, maximum)) in SCORE_LABELS.into_iter().zip(parsed.weighted_scores()) {
        text.push_line(format!("- {label}: {score:.2} / {maximum}"));
    }
    let subtotal = parsed.subtotal();
    if total_score < subtotal {
        let deduction = subtotal - total_score;
        text.push_line(format!("- 項目点の合計: {subtotal}点"));
        text.push_line(format!("- 重大な読み違いの確率による調整: -{deduction}点"));
    }
    for (label, improvement) in FEEDBACK_LABELS.into_iter().zip(improvements) {
        text.push_line(Line::default());
        text.push_line(format!("- {label}: {improvement}"));
    }
    text
}

fn render_evaluation_overlay(app: &App, frame: &mut Frame) {
    let overlay_area = app.calculate_overlay_area();
    prepare_overlay(frame, overlay_area);

    let border_color = match app.evaluation_outcome {
        Some(Outcome::Pass) => Color::Green,
        Some(Outcome::Review) => Color::Yellow,
        Some(Outcome::Fail) | None => Color::Red,
    };

    let block = Block::default()
        .title(EVALUATION_TITLE)
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border_color))
        .style(Style::default().bg(Color::Black));

    let inner_area = block.inner(overlay_area);

    frame.render_widget(block, overlay_area);

    let paragraph = Paragraph::new(app.evaluation_text.clone())
        .wrap(Wrap { trim: false })
        .scroll((app.evaluation_overlay_scroll, 0))
        .style(Style::default().bg(Color::Black).fg(Color::White));

    frame.render_widget(paragraph, inner_area);
}

fn render_status_bar(app: &mut App, frame: &mut Frame, area: Rect) {
    let block = Block::default().borders(Borders::TOP);
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let mut right = inner.right().saturating_sub(1);
    let mut link = |label: &str, key| {
        let x = right.saturating_sub(cells(label));
        let target = Rect::new(x, inner.y, right - x, 1).intersection(inner);
        if target.width == cells(label) && target.height > 0 {
            frame.render_widget(label, target);
            app.mouse
                .shortcuts
                .push((target, Shortcut::Key(KeyCode::Char(key))));
        }
        right = x.saturating_sub(3);
        frame.render_widget(
            " | ",
            Rect::new(right, inner.y, x - right, 1).intersection(inner),
        );
    };
    link("q:終了", 'q');
    if app.view_mode != ViewMode::Report {
        link("s:設定", 's');
    }
    link("h:ヘルプ", 'h');
    if app.view_mode == ViewMode::Report {
        link("r:閉じる", 'r');
    } else {
        link("r:レポート", 'r');
    }
    if app.view_mode == ViewMode::Normal {
        if !app.evaluation_text.lines.is_empty() {
            link("e:結果", 'e');
        }
        if app.generation_error.is_some() {
            link("n:再試行", 'n');
        }
    }
    let message = Rect::new(inner.x, inner.y, right.saturating_sub(inner.x), 1).intersection(inner);
    frame.render_widget(
        Line::raw(app.status_message.as_str()).right_aligned(),
        message,
    );

    let warning = if let Some(error) = &app.stats_load_error {
        error.as_str()
    } else if app.pending_evaluation.is_some() {
        "成績は未保存です。Ctrl+S で保存を再試行します。"
    } else {
        return;
    };
    let row = Rect::new(
        inner.right().saturating_sub(cells(warning)),
        inner.y.saturating_add(1),
        cells(warning),
        1,
    )
    .intersection(inner);
    if app.pending_evaluation.is_some()
        && app.stats_load_error.is_none()
        && app.view_mode == ViewMode::Normal
    {
        app.mouse.label(row, warning, "Ctrl+S", Shortcut::ControlS);
    }
    frame.render_widget(warning.yellow(), row);
}

fn render_report_view(app: &mut App, frame: &mut Frame) {
    let layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(REPORT_FOOTER_HEIGHT - STATUS_BAR_HEIGHT),
            Constraint::Length(STATUS_BAR_HEIGHT),
        ])
        .split(frame.area());
    let [header_area, body_area, _, status_area] = layout.as_ref() else {
        return;
    };
    render_header(app, frame, *header_area);
    app.mouse.label(
        *body_area,
        reports::REPORT_TITLE,
        "r:閉じる",
        Shortcut::Key(KeyCode::Char('r')),
    );
    app.report_character_buttons = reports::render_unified_report(
        frame,
        *body_area,
        &app.stats,
        &mut reports::ReportState {
            panels: &mut app.mouse.report_panels,
            cells: &mut app.heatmap_cells,
            daily: &mut app.report_scroll,
            weekly: &mut app.weekly_report_scroll,
        },
        app.report_character_count,
    );
    render_status_bar(app, frame, *status_area);
    render_reset_button(
        frame,
        report_reset_button(frame.area()),
        RESET_BUTTON_LABEL,
        false,
    );

    let area = app.calculate_overlay_area();
    if let Some(history) = &mut app.feedback_history {
        let lines = feedback_lines(&app.stats.results, history.date);
        let title = format!("{} 指摘の履歴 (↑/↓・j/k | Esc:閉じる)", history.date);
        app.mouse.dialog(area, &title, "Esc:閉じる", KeyCode::Esc);
        render_scrollable_overlay(frame, area, &mut history.scroll, &title, lines);
    } else if let Some(choice) = app.report_reset_choice {
        app.mouse.shortcuts.clear();
        render_report_reset_dialog(frame, choice);
    }
}

fn feedback_lines(
    results: &[crate::models::TrainingResult],
    date: jiff::civil::Date,
) -> Vec<Line<'static>> {
    let zone = jiff::tz::TimeZone::system();
    let mut lines = Vec::new();
    for result in crate::stats_analysis::results_on_date(results, date, &zone) {
        let local = zone.to_datetime(result.timestamp);
        let time = local.strftime("%H:%M:%S");
        let heading = if result.character_count == 0 {
            time.to_string()
        } else {
            format!("{time}  {}字", result.character_count)
        };
        lines.push(Line::from(Span::raw(heading).cyan().bold()));
        match &result.outcome {
            crate::models::RecordedOutcome::Evaluated { evaluation } => {
                let display = format_evaluation_display(
                    &evaluation.scores,
                    evaluation.total_score,
                    evaluation.judgment,
                    &evaluation.improvements,
                );
                lines.extend(display.lines);
            }
            crate::models::RecordedOutcome::Migrated(_) => {
                lines.push(Line::raw("この回の指摘は保存されていません。"));
            }
        }
        lines.push(Line::default());
    }
    if lines.is_empty() {
        lines.push(Line::raw("この日の記録はありません。"));
    }
    lines
}

pub fn report_reset_button(area: Rect) -> Rect {
    let width = u16::try_from(Line::from(RESET_BUTTON_LABEL).width()).unwrap_or(u16::MAX);
    let width = width.min(area.width);
    area.intersection(Rect::new(
        area.right() - width,
        area.bottom()
            .saturating_sub(REPORT_FOOTER_HEIGHT)
            .max(area.y),
        width,
        1,
    ))
}

fn report_reset_dialog_area(area: Rect) -> Rect {
    area.centered(Constraint::Length(44), Constraint::Length(6))
}

pub fn report_reset_dialog_buttons(area: Rect) -> (Rect, Rect) {
    let inner = report_reset_dialog_area(area).inner(Margin::new(1, 1));
    let row = Rect::new(inner.x, inner.y.saturating_add(2), inner.width, 1).intersection(inner);
    let buttons = row.centered_horizontally(Constraint::Length(11));
    if buttons.width < 11 || buttons.height == 0 {
        return (Rect::default(), Rect::default());
    }

    (
        Rect::new(buttons.x, buttons.y, 5, 1),
        Rect::new(buttons.x + 7, buttons.y, 4, 1),
    )
}

fn render_report_reset_dialog(frame: &mut Frame, choice: ResetChoice) {
    let area = report_reset_dialog_area(frame.area());
    prepare_overlay(frame, area);
    let dialog = Paragraph::new("成績と履歴を削除しますか？")
        .alignment(Alignment::Center)
        .block(Block::bordered().title(" 成績のリセット "));
    frame.render_widget(dialog, area);

    let (yes, no) = report_reset_dialog_buttons(frame.area());
    render_reset_button(
        frame,
        yes,
        RESET_YES_LABEL,
        matches!(choice, ResetChoice::Yes),
    );
    render_reset_button(frame, no, RESET_NO_LABEL, matches!(choice, ResetChoice::No));
}

fn render_reset_button(frame: &mut Frame, area: Rect, label: &str, focused: bool) {
    let mut style = Style::new().reversed();
    if focused {
        style = style.underlined();
    }
    frame.render_widget(Line::styled(label, style), area);
}

fn render_menu_view(app: &mut App, frame: &mut Frame) {
    let layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(STATUS_BAR_HEIGHT),
        ])
        .split(frame.area());
    let [header_area, body_area, status_area] = layout.as_ref() else {
        return;
    };
    frame.render_widget(Paragraph::new(""), *header_area);

    let body_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(menu_logo_height()),
            Constraint::Length(MENU_LOGO_GAP_HEIGHT),
            Constraint::Length(1),
            Constraint::Length(MENU_TITLE_BLOCK_GAP_HEIGHT),
            Constraint::Length(menu_block_height()),
            Constraint::Min(0),
        ])
        .split(*body_area);
    let [logo_area, _, title_area, _, menu_area, _] = body_layout.as_ref() else {
        return;
    };

    let logo = Paragraph::new(build_menu_title_lines())
        .alignment(Alignment::Center)
        .style(Style::default().fg(MENU_TITLE_COLOR));
    frame.render_widget(logo, *logo_area);

    let title = Paragraph::new(" yomitore: 読解力トレーニング ")
        .style(Style::new().bold())
        .alignment(Alignment::Center);
    frame.render_widget(title, *title_area);

    let menu_area = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(30),
            Constraint::Percentage(40),
            Constraint::Percentage(30),
        ])
        .split(*menu_area);
    let [_, menu_area, _] = menu_area.as_ref() else {
        return;
    };

    let block = Block::default()
        .title(" 文字数選択 ")
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL);

    let menu_lines = build_menu_lines(app.selected_menu_item, app.diagnosis_mode);

    let inner = block.inner(*menu_area);
    for (index, line) in menu_lines
        .iter()
        .skip(1)
        .take(MENU_OPTIONS.len() + 1)
        .enumerate()
    {
        let width = u16::try_from(line.width())
            .unwrap_or(u16::MAX)
            .min(inner.width);
        let x = inner.x + inner.width / 2 - width / 2;
        let y = inner
            .y
            .saturating_add(u16::try_from(index + 1).unwrap_or(u16::MAX));
        let target = Rect::new(x, y, width, 1).intersection(inner);
        app.mouse.shortcuts.push((target, Shortcut::Menu(index)));
    }

    let paragraph = Paragraph::new(menu_lines)
        .block(block)
        .alignment(Alignment::Center)
        .style(Style::default());

    frame.render_widget(paragraph, *menu_area);
    render_status_bar(app, frame, *status_area);
    if let Some(names) = app.missing_keys {
        let area = frame
            .area()
            .centered(Constraint::Length(62), Constraint::Length(6));
        prepare_overlay(frame, area);
        render_key_warning(app, frame, area, names);
    }
}

fn render_key_warning(app: &mut App, frame: &mut Frame, area: Rect, names: &str) {
    app.mouse.shortcuts.clear();
    let label = "Enter / Esc で閉じる";
    let inner = area.inner(Margin::new(1, 1));
    let x = inner.x + (inner.width / 2).saturating_sub(cells(label) / 2);
    let target = Rect::new(x, inner.y.saturating_add(3), cells(label), 1).intersection(inner);
    app.mouse
        .shortcuts
        .push((target, Shortcut::Key(KeyCode::Esc)));
    let message =
        format!("環境変数 {names} が未設定です。\n設定してから再起動してください。\n\n{label}");
    let dialog = Paragraph::new(message)
        .alignment(Alignment::Center)
        .block(Block::bordered().title(" 警告: API キーがありません "));
    frame.render_widget(dialog, area);
}

fn render_settings_view(app: &mut App, frame: &mut Frame) {
    let settings = &mut app.settings;
    settings.save_button = Rect::default();
    settings.cancel_button = Rect::default();
    settings.category_buttons.clear();
    settings.delete_buttons.clear();
    settings.add_button = Rect::default();
    settings.model_input = Rect::default();
    settings.category_input = Rect::default();
    let block = Block::default()
        .title(" 設定 ")
        .borders(Borders::ALL)
        .padding(Padding::new(2, 2, 1, 1));
    let inner = block.inner(frame.area());
    frame.render_widget(block, frame.area());
    if inner.height < 18 || inner.width < 72 {
        frame.render_widget("端末を広げてください。", inner);
        return;
    }

    let row = |y| Rect::new(inner.x, y, inner.width, 1);
    frame.render_widget("モデル ID".yellow(), row(inner.y));
    let field = row(inner.y + 1);
    frame.render_widget("[", field);
    frame.render_widget(Line::raw("]").right_aligned(), field);
    let model_row = field.inner(Margin::new(1, 0));
    settings.model_input = model_row;
    let model = Line::from(settings.input.as_str());
    let width = u16::try_from(model.width()).unwrap_or(u16::MAX);
    let scroll = width.saturating_sub(model_row.width - 1);
    frame.render_widget(Paragraph::new(model).scroll((0, scroll)), model_row);
    if settings.focus == SettingsFocus::Model {
        frame.set_cursor_position((model_row.x + (width - scroll), model_row.y));
    }
    let hint = format!(
        "空欄で保存すると {} に戻ります。",
        crate::config::DEFAULT_MODEL
    );
    frame.render_widget(hint, row(inner.y + 2));
    frame.render_widget(
        "詳細は Groq (https://console.groq.com/playground) を参照。",
        row(inner.y + 3),
    );
    frame.render_widget(
        "カテゴリ (複数選択可) | クリック/Space で選択切替 | Delete で削除".yellow(),
        row(inner.y + 6),
    );
    let list = Rect::new(inner.x, inner.y + 7, inner.width, inner.height - 15);
    let list_bottom = render_categories(settings, frame, list);
    let y = list_bottom + 2;
    frame.render_widget("新しいカテゴリ (20 文字まで)".yellow(), row(y));
    settings.category_input = Rect::new(inner.x + 1, y + 1, 40, 1);
    let name = Line::from(settings.new_category.as_str());
    if settings.focus == SettingsFocus::NewCategory {
        let end = u16::try_from(name.width()).unwrap_or(40).min(40);
        frame.set_cursor_position((settings.category_input.x + end, y + 1));
    }
    frame.render_widget("[                                        ]", row(y + 1));
    frame.render_widget(name, settings.category_input);
    render_settings_buttons(settings, frame, row(inner.bottom() - 4));
    match &settings.error {
        Some(SettingsError::Add(message)) => {
            let mut error_y = settings.add_button.bottom();
            if error_y == settings.save_button.y {
                error_y = settings.save_button.bottom();
            }
            frame.render_widget(message.red(), row(error_y));
        }
        Some(SettingsError::Save(message)) => {
            frame.render_widget(message.red(), row(settings.save_button.bottom()));
        }
        None => {}
    }
    let footer = inner.bottom() - 2;
    frame.render_widget(
        "Tab/Shift+Tab:移動 | Enter:次へ・実行 | Esc:キャンセル",
        row(footer),
    );
}

fn render_settings_buttons(settings: &mut crate::app::SettingsState, frame: &mut Frame, row: Rect) {
    let mut button = |label: &'static str, x, y, focus| {
        let mut span = label.reversed();
        if settings.focus == focus {
            span = span.bold().underlined();
        }
        let area = Rect::new(x, y, u16::try_from(span.width()).unwrap_or(row.width), 1);
        frame.render_widget(span, area);
        area
    };
    settings.add_button = button(
        " 追加 ",
        settings.category_input.right() + 2,
        settings.category_input.y,
        SettingsFocus::Add,
    );
    settings.save_button = button(" Save ", row.x, row.y, SettingsFocus::Save);
    settings.cancel_button = button(
        " Cancel ",
        settings.save_button.right() + 1,
        row.y,
        SettingsFocus::Cancel,
    );
}

fn render_categories(
    settings: &mut crate::app::SettingsState,
    frame: &mut Frame,
    area: Rect,
) -> u16 {
    let mut bottom = area.y;
    let builtins = crate::category::ALL.len();
    let rows = builtins.div_ceil(4);
    let capacity = usize::from(area.height) - rows;
    let target = match settings.focus {
        SettingsFocus::Category(index) => (index + 1).saturating_sub(builtins),
        _ => settings.draft.custom.len(),
    };
    let skip = target.saturating_sub(capacity);
    for (index, name) in settings.draft.names().enumerate() {
        let (column, row) = if index < builtins {
            (index % 4, index / 4)
        } else if index < builtins + skip {
            settings.category_buttons.push(Rect::default());
            continue;
        } else {
            (0, rows + index - builtins - skip)
        };
        if row >= usize::from(area.height) {
            break;
        }
        let mark = if settings.draft.selected.iter().any(|item| item == name) {
            "[x]"
        } else {
            "[ ]"
        };
        let mut label = Line::from(format!("{mark} {name}"));
        if settings.focus == SettingsFocus::Category(index) {
            label = label.reversed();
        }
        let x = area.x + u16::try_from(column * 18).unwrap_or_default();
        let y = area.y + u16::try_from(row).unwrap_or_default();
        let width = u16::try_from(label.width()).unwrap_or(area.width);
        let button = Rect::new(x, y, width, 1).intersection(area);
        bottom = button.bottom();
        settings.category_buttons.push(button);
        if index >= builtins {
            let delete = Rect::new(button.right() + 2, y, 6, 1);
            settings.delete_buttons.push((index, delete));
            frame.render_widget("[削除]".reversed(), delete);
        }
        frame.render_widget(label, button);
    }
    bottom
}

fn render_help_overlay(frame: &mut Frame, area: Rect, scroll: &mut u16, help_content: &str) {
    render_scrollable_overlay(
        frame,
        area,
        scroll,
        HELP_TITLE,
        help::styled_lines(help_content),
    );
}

fn render_scrollable_overlay<'a>(
    frame: &mut Frame,
    area: Rect,
    scroll: &mut u16,
    title: &str,
    source: impl IntoIterator<Item = Line<'a>>,
) {
    prepare_overlay(frame, area);
    let block = Block::default()
        .title(title)
        .title_alignment(Alignment::Center)
        .borders(Borders::ALL);

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let lines = wrap_lines_to_cells(source, inner.width);
    let max_scroll = lines.len().saturating_sub(usize::from(inner.height));
    *scroll = (*scroll).min(u16::try_from(max_scroll).unwrap_or(u16::MAX));
    frame.render_widget(Paragraph::new(lines).scroll((*scroll, 0)), inner);
}

fn build_menu_lines(selected_menu_item: usize, diagnosis_mode: bool) -> Vec<Line<'static>> {
    let mut lines = Vec::with_capacity(MENU_OPTIONS.len().saturating_add(3));
    lines.push(Line::default());
    for (index, &count) in MENU_OPTIONS.iter().enumerate() {
        lines.push(build_menu_option_line(
            format!("{count:>4} 文字"),
            index == selected_menu_item,
        ));
    }
    let state = if diagnosis_mode { "ON" } else { "OFF" };
    lines.push(build_menu_option_line(
        format!("診断モード: {state} (スペースで切替)"),
        selected_menu_item == MENU_OPTIONS.len(),
    ));
    lines.push(Line::default());

    lines
}

fn build_menu_title_lines() -> Vec<Line<'static>> {
    MENU_TITLE_ART
        .into_iter()
        .map(|art| Line::from(Span::styled(art, Style::default().fg(MENU_TITLE_COLOR))))
        .collect()
}

fn menu_logo_height() -> u16 {
    u16::try_from(MENU_TITLE_ART.len()).unwrap_or(u16::MAX)
}

fn menu_options_height() -> u16 {
    u16::try_from(MENU_OPTIONS.len().saturating_add(1)).unwrap_or(u16::MAX)
}

fn menu_block_height() -> u16 {
    menu_options_height().saturating_add(4)
}

fn build_menu_option_line(label: String, is_selected: bool) -> Line<'static> {
    let style = if is_selected {
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
    };

    Line::from(Span::styled(label, style))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, buffer::Buffer};

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn evaluation_overlay_colors_only_the_requested_numbers_and_separates_sections()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut scores =
            crate::evaluation::parse_jev_response(&crate::evaluation::tests::response())
                .map_err(|error| std::io::Error::other(format!("{error:?}")))?;
        let improvements = ["改善1".into(), "改善2".into(), "改善3".into()];
        let mut app = App::default();
        let mut terminal = Terminal::new(TestBackend::new(120, 45))?;
        app.update_terminal_size(120, 45);
        let inner = app.calculate_overlay_area().inner(Margin::new(1, 1));
        let score_x = inner.x + u16::try_from(Line::raw("- 総合得点: ").width())?;
        let probability_x = inner.x + u16::try_from(Line::raw("- 重大な読み違いの確率: ").width())?;
        let critical = "不合格（重大な読み違い";
        for (total, score_color, probability, expected, border_color) in [
            (0, Color::Red, 0.30, "不合格", Color::Red),
            (60, Color::Red, 0.69, "要確認", Color::Yellow),
            (61, Color::Cyan, 0.7, critical, Color::Red),
            (80, Color::Cyan, 0.71, critical, Color::Red),
            (81, Color::Green, 0.30, "良好・合格", Color::Green),
            (100, Color::Green, 0.30, "優秀・合格", Color::Green),
        ] {
            let level = f64::from(total) / 25.0;
            scores.explicit_information = level;
            scores.overall_meaning = level;
            scores.relationships = level;
            scores.critical_error = probability;
            let judgment = Judgment::from_scores(total, probability);
            let display = format_evaluation_display(&scores, total, judgment, &improvements);
            let plain = display.to_string();
            assert!(!plain.contains("確率による調整"));
            assert!(plain.contains("\n\n- 読み違い・確認できなかった点:"));
            assert!(plain.contains("\n\n- 原文の根拠・読み返す箇所:"));
            app.finish_evaluation(display, judgment.outcome());
            let completed = terminal.draw(|frame| render_evaluation_overlay(&app, frame))?;
            let buffer = completed.buffer;
            let rendered = buffer
                .content()
                .iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect::<String>()
                .replace(' ', "");
            assert!(rendered.contains(expected));
            assert!(rendered.contains("確認できた理解"));
            assert_eq!(buffer[(inner.x - 1, inner.y)].fg, border_color);
            assert_eq!(buffer[(inner.x + 2, inner.y)].fg, Color::White);
            assert_eq!(buffer[(inner.x + 2, inner.y + 3)].fg, Color::White);
            let score = total.to_string();
            let probability_color = if probability >= 0.70 {
                Color::Red
            } else {
                Color::White
            };
            for (value, x, y, color) in [
                (score.as_str(), score_x, inner.y, score_color),
                (
                    &format!("{:.2}%", probability * 100.0),
                    probability_x,
                    inner.y + 3,
                    probability_color,
                ),
            ] {
                assert_digit_colors(buffer, (x, y), value, color);
            }
            let score_unit = &buffer[(score_x + u16::try_from(score.len())?, inner.y)];
            assert_eq!(score_unit.symbol(), "点");
            assert_eq!(score_unit.fg, Color::White);
            for row in [inner.y + 1, inner.y + 7] {
                assert!(
                    (inner.x..inner.right()).all(|column| buffer[(column, row)].symbol() == " ")
                );
            }
        }
        Ok(())
    }

    fn assert_digit_colors(buffer: &Buffer, (x, y): (u16, u16), value: &str, color: Color) {
        for (offset, digit) in (0..).zip(value.chars()) {
            let cell = &buffer[(x + offset, y)];
            assert_eq!(cell.symbol(), digit.to_string());
            assert_eq!(cell.fg, color);
        }
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn help_keeps_wide_characters_inside_the_right_border() -> Result<(), Box<dyn std::error::Error>>
    {
        for width in [120, 146] {
            let mut terminal = Terminal::new(TestBackend::new(width, 45))?;
            let area = App::calculate_overlay_area_for_size(width, 45);
            let fixture = format!(
                "  \x1b[1m{}\x1b[22;4mを\x1b[24m\n末尾",
                "a".repeat(usize::from(area.width - 5))
            );
            for (text, scroll) in [
                (help::HELP_CONTENT, 0),
                (help::HELP_CONTENT, 8),
                (&fixture, 0),
            ] {
                let mut visible_scroll = scroll;
                let buffer = terminal
                    .draw(|frame| render_help_overlay(frame, area, &mut visible_scroll, text))?
                    .buffer;
                let edge = area.right() - 1;
                for row in area.y + 1..area.bottom() - 1 {
                    assert_eq!(buffer[(edge, row)].symbol(), "│");
                    assert!(buffer[(edge - 1, row)].symbol().cell_width() <= 1);
                }
                if text == fixture {
                    assert_wrapped_help_styles(buffer, area);
                } else if scroll == 0 {
                    assert!(buffer.content().iter().any(|cell| {
                        cell.symbol() == "概" && cell.modifier.contains(Modifier::BOLD)
                    }));
                }
            }
        }
        Ok(())
    }

    fn assert_wrapped_help_styles(buffer: &Buffer, area: Rect) {
        let bold = &buffer[(area.x + 3, area.y + 1)];
        assert_eq!(bold.symbol(), "a");
        assert!(bold.modifier.contains(Modifier::BOLD));
        assert_eq!(buffer[(area.x + 1, area.y + 1)].symbol(), " ");
        let underlined = &buffer[(area.x + 1, area.y + 2)];
        assert_eq!(underlined.symbol(), "を");
        assert!(underlined.modifier.contains(Modifier::UNDERLINED));
        assert!(!underlined.modifier.contains(Modifier::BOLD));
        assert_eq!(buffer[(area.x + 1, area.y + 3)].symbol(), "末");
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn report_places_reset_below_the_panels_and_aligns_the_quit_hint()
    -> Result<(), Box<dyn std::error::Error>> {
        for (width, height) in [(120, 45), (146, 50)] {
            let mut app = App::default();
            let mut terminal = Terminal::new(TestBackend::new(width, height))?;
            let quit = (
                width - u16::try_from(Line::raw("q:終了 ").width())?,
                height - 2,
            );
            let menu = terminal.draw(|frame| render(&mut app, frame))?;
            assert_eq!(menu.buffer[quit].symbol(), "q");
            let menu_hint = (quit.0..width)
                .map(|column| menu.buffer[(column, quit.1)].symbol())
                .collect::<String>();

            app.enter_report_view();
            let report = terminal.draw(|frame| render(&mut app, frame))?;
            assert_eq!(
                menu_hint,
                (quit.0..width)
                    .map(|column| report.buffer[(column, quit.1)].symbol())
                    .collect::<String>()
            );
            let area = Rect::new(0, 0, width, height);
            let reset = report_reset_button(area);
            assert_eq!(reset.y, height - 5);
            assert_eq!(reset.right(), width);
            assert_eq!(report.buffer[(0, reset.y - 1)].symbol(), "└");
            assert_eq!(report.buffer[(width - 1, reset.y - 1)].symbol(), "┘");
            assert_eq!(report.buffer[(reset.x + 1, reset.y)].symbol(), "成");
            assert!(
                report.buffer[(reset.x + 1, reset.y)]
                    .modifier
                    .contains(Modifier::REVERSED)
            );
        }
        Ok(())
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn dialogs_dim_the_background_and_restore_it_when_closed()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut app = App::default();
        let mut terminal = Terminal::new(TestBackend::new(100, 30))?;
        let mut draw = |app: &mut App| {
            terminal
                .draw(|frame| render(app, frame))
                .map(|frame| frame.buffer.clone())
        };
        let dim = Modifier::DIM;

        for mode in [ViewMode::Menu, ViewMode::Normal] {
            app.view_mode = mode;
            let base = draw(&mut app)?;
            let overlay = app.calculate_overlay_area();
            let status = (0, 27);

            app.show_evaluation_overlay = mode == ViewMode::Normal;
            let evaluation = draw(&mut app)?;
            if app.show_evaluation_overlay {
                assert!(evaluation[status].modifier.contains(dim));
                assert_eq!(evaluation[status].symbol(), base[status].symbol());
                assert!(!evaluation[(overlay.x, overlay.y)].modifier.contains(dim));
            }

            app.help_scroll = Some(0);
            let help = draw(&mut app)?;
            assert!(help[status].modifier.contains(dim));
            assert_eq!(help[status].symbol(), base[status].symbol());
            assert!(!help[(overlay.x, overlay.y)].modifier.contains(dim));
            assert_ne!(help, evaluation);

            app.help_scroll = None;
            assert_eq!(draw(&mut app)?, evaluation);
            app.show_evaluation_overlay = false;
            assert_eq!(draw(&mut app)?, base);
        }
        Ok(())
    }

    #[test]
    fn test_calculate_overlay_area_standard() {
        let full_area = Rect::new(0, 0, 100, 40);
        let overlay = App::calculate_overlay_area_for_size(full_area.width, full_area.height);

        assert_eq!(overlay.width, 75);
        assert_eq!(overlay.height, 30);
        assert_eq!(overlay.x, 12);
        assert_eq!(overlay.y, 5);
    }

    #[test]
    fn test_calculate_overlay_area_min_size_constraint() {
        let full_area = Rect::new(0, 0, 40, 10);
        let overlay = App::calculate_overlay_area_for_size(full_area.width, full_area.height);

        assert_eq!(overlay.width, 36);
        assert_eq!(overlay.height, 6);
    }

    #[test]
    fn test_calculate_overlay_area_margins_preserved() {
        let full_area = Rect::new(0, 0, 100, 40);
        let overlay = App::calculate_overlay_area_for_size(full_area.width, full_area.height);

        assert!(overlay.x >= OVERLAY_MARGIN);
        assert!(overlay.y >= OVERLAY_MARGIN);
        assert!(overlay.x + overlay.width <= full_area.width - OVERLAY_MARGIN);
        assert!(overlay.y + overlay.height <= full_area.height - OVERLAY_MARGIN);
    }

    #[test]
    fn test_build_menu_lines_center_selected_without_widening() {
        let lines = build_menu_lines(1, false);

        assert_eq!(lines.len(), MENU_OPTIONS.len().saturating_add(3));
        assert_eq!(lines.first().map(|line| line.spans.len()), Some(0));
        assert_eq!(lines.last().map(|line| line.spans.len()), Some(0));

        let selected_line = lines.iter().find(|line| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
                == " 720 文字"
        });
        assert!(selected_line.is_some(), "selected menu line should exist");
        let Some(selected_line) = selected_line else {
            return;
        };

        let selected_text: String = selected_line
            .spans
            .iter()
            .map(|span| span.content.as_ref())
            .collect();
        assert_eq!(selected_text, " 720 文字");
        assert!(
            !selected_line.spans.is_empty(),
            "selected menu line should contain a span"
        );
        let Some(selected_span) = selected_line.spans.first() else {
            return;
        };
        assert_eq!(selected_span.style.fg, Some(Color::Cyan));
        assert!(selected_span.style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn test_build_menu_title_lines() {
        let lines = build_menu_title_lines();

        assert_eq!(lines.len(), MENU_TITLE_ART.len());
        let Some(first_line) = lines.first() else {
            return;
        };
        assert!(
            first_line
                .spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
                .starts_with("██╗")
        );
        let Some(first_span) = first_line.spans.first() else {
            return;
        };
        assert_eq!(first_span.style.fg, Some(MENU_TITLE_COLOR));
    }

    #[test]
    fn test_menu_layout_heights() {
        assert_eq!(menu_logo_height(), 6);
        assert_eq!(MENU_LOGO_GAP_HEIGHT, 1);
        assert_eq!(MENU_TITLE_BLOCK_GAP_HEIGHT, 3);
        assert_eq!(menu_options_height(), 5);
        assert_eq!(menu_block_height(), 9);
    }
}
