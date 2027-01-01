use crate::app::{App, MENU_OPTIONS, ResetChoice, SettingsError, SettingsFocus, ViewMode};
use crate::error::AppError;
use crate::ui;
use ratatui::{
    crossterm::event::{
        self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
    },
    layout::{Position, Rect},
    text::Text,
    widgets::{Paragraph, Wrap},
};
use ratatui_textarea::{CursorMove, DataCursor, TextArea};
use std::time::Instant;

pub enum AppAction {
    Evaluate,
    NextTraining,
    StartTraining,
    SaveSettings,
    RetrySave,
    ResetStats,
}

pub fn handle_events(
    app: &mut App,
    redraw_at: Option<Instant>,
) -> Result<Option<AppAction>, AppError> {
    if let Some(deadline) = redraw_at
        && !event::poll(deadline.saturating_duration_since(Instant::now()))?
    {
        return Ok(None);
    }
    Ok(match event::read()? {
        Event::Key(key) if key.kind == KeyEventKind::Press => handle_key_event(app, key),
        Event::Mouse(mouse) => handle_mouse_event(app, mouse),
        _ => None,
    })
}

fn handle_key_event(app: &mut App, key: event::KeyEvent) -> Option<AppAction> {
    if app.missing_keys.is_some() {
        if matches!(key.code, KeyCode::Enter | KeyCode::Esc) {
            app.missing_keys = None;
        }
        return None;
    }
    if let Some(scroll) = app.help_scroll {
        handle_help_events(app, key, scroll);
        return None;
    }

    match app.view_mode {
        ViewMode::Menu => handle_menu_events(app, key),
        ViewMode::Report => handle_report_events(app, key),
        ViewMode::Settings => handle_settings_events(app, key),
        ViewMode::Editing => handle_editing_events(app, key),
        ViewMode::Normal => handle_normal_mode_events(app, key),
    }
}

fn handle_settings_click(app: &mut App, position: Position) -> Option<AppAction> {
    if app.settings.save_button.contains(position) {
        return Some(AppAction::SaveSettings);
    }
    if app.settings.cancel_button.contains(position) {
        app.return_from_settings();
    } else if app.settings.model_input.contains(position) {
        app.settings.focus = SettingsFocus::Model;
    } else if app.settings.category_input.contains(position) {
        app.settings.focus = SettingsFocus::NewCategory;
    } else if app.settings.add_button.contains(position) {
        app.add_category();
    } else if let Some(&(index, _)) = app
        .settings
        .delete_buttons
        .iter()
        .find(|(_, button)| button.contains(position))
    {
        app.delete_category(index);
    } else if let Some(index) = app
        .settings
        .category_buttons
        .iter()
        .position(|button| button.contains(position))
    {
        app.toggle_category(index);
    }
    None
}

fn handle_mouse_event(app: &mut App, mouse: MouseEvent) -> Option<AppAction> {
    let position = Position::new(mouse.column, mouse.row);
    app.mouse.pointer = Some(position);
    match mouse.kind {
        MouseEventKind::ScrollDown => return scroll_mouse(app, mouse, KeyCode::Down),
        MouseEventKind::ScrollUp => return scroll_mouse(app, mouse, KeyCode::Up),
        MouseEventKind::Down(MouseButton::Left) => {}
        _ => return None,
    }
    if let Some(&(_, shortcut)) = app
        .mouse
        .shortcuts
        .iter()
        .find(|(rect, _)| rect.contains(position))
    {
        app.mouse.shortcuts.clear();
        return activate_shortcut(app, shortcut);
    }
    if app.help_scroll.is_some() || app.feedback_history.is_some() || app.missing_keys.is_some() {
        return None;
    }
    match app.view_mode {
        ViewMode::Settings => handle_settings_click(app, position),
        ViewMode::Report => handle_report_click(app, position),
        _ => None,
    }
}

fn activate_shortcut(app: &mut App, shortcut: ui::Shortcut) -> Option<AppAction> {
    let key = match shortcut {
        ui::Shortcut::Menu(index) => {
            app.selected_menu_item = index;
            let code = if index == MENU_OPTIONS.len() {
                KeyCode::Char(' ')
            } else {
                KeyCode::Enter
            };
            event::KeyEvent::new(code, KeyModifiers::NONE)
        }
        ui::Shortcut::Key(code) => {
            if app.view_mode == ViewMode::Editing && matches!(code, KeyCode::Char(_)) {
                app.stop_editing();
            }
            event::KeyEvent::new(code, KeyModifiers::NONE)
        }
        ui::Shortcut::ControlS => event::KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL),
    };
    handle_key_event(app, key)
}

fn scroll_mouse(app: &mut App, mouse: MouseEvent, code: KeyCode) -> Option<AppAction> {
    let mut modifiers = KeyModifiers::NONE;
    if app.help_scroll.is_none() && app.feedback_history.is_none() {
        match app.view_mode {
            ViewMode::Report => {
                let [daily, weekly] = app.mouse.report_panels;
                let position = Position::new(mouse.column, mouse.row);
                if weekly.contains(position) {
                    modifiers.insert(KeyModifiers::SHIFT);
                } else if !daily.contains(position) {
                    return None;
                }
            }
            ViewMode::Normal if app.show_evaluation_overlay => {
                modifiers.insert(KeyModifiers::SHIFT);
            }
            ViewMode::Editing => {
                return handle_normal_mode_events(
                    app,
                    event::KeyEvent::new(code, KeyModifiers::NONE),
                );
            }
            ViewMode::Normal => {}
            ViewMode::Settings => {
                scroll_categories(&mut app.settings, code);
                return None;
            }
            ViewMode::Menu => return None,
        }
    }
    handle_key_event(app, event::KeyEvent::new(code, modifiers))
}

fn scroll_categories(settings: &mut crate::app::SettingsState, code: KeyCode) {
    let visible = &settings.delete_buttons;
    let (Some(&(first, _)), Some(&(last, _))) = (visible.first(), visible.last()) else {
        return;
    };
    // The focused custom category determines the last visible row.
    let builtins = crate::category::ALL.len();
    if code == KeyCode::Up && first > builtins {
        settings.focus = SettingsFocus::Category(last - 1);
    } else if code == KeyCode::Down && last + 1 < builtins + settings.draft.custom.len() {
        settings.focus = SettingsFocus::Category(last + 1);
    }
}

fn handle_report_click(app: &mut App, position: Position) -> Option<AppAction> {
    let area = Rect::new(0, 0, app.terminal_width, app.terminal_height);
    if app.report_reset_choice.is_some() {
        let (yes, no) = ui::report_reset_dialog_buttons(area);
        if yes.contains(position) {
            app.report_reset_choice = None;
            return Some(AppAction::ResetStats);
        }
        if no.contains(position) {
            app.report_reset_choice = None;
        }
    } else if let Some(&(_, date)) = app.heatmap_cells.iter().find(|(cell, _)| *cell == position) {
        app.feedback_history = Some(crate::app::FeedbackHistory { date, scroll: 0 });
    } else if ui::report_reset_button(area).contains(position) {
        app.report_reset_choice = Some(ResetChoice::No);
    } else if let Some((_, character_count)) = app
        .report_character_buttons
        .iter()
        .zip(MENU_OPTIONS)
        .find(|(button, _)| button.contains(position))
    {
        app.report_character_count =
            (app.report_character_count != Some(character_count)).then_some(character_count);
    }
    None
}

fn handle_menu_events(app: &mut App, key: event::KeyEvent) -> Option<AppAction> {
    match key.code {
        KeyCode::Up | KeyCode::Down | KeyCode::Char('k' | 'j') => {
            let item_count = MENU_OPTIONS.len() + 1;
            let offset = if matches!(key.code, KeyCode::Up | KeyCode::Char('k')) {
                item_count - 1
            } else {
                1
            };
            app.selected_menu_item = (app.selected_menu_item + offset) % item_count;
            if let Some(&count) = MENU_OPTIONS.get(app.selected_menu_item) {
                app.character_count = count;
            }
        }
        KeyCode::Enter => {
            if let Some(&count) = MENU_OPTIONS.get(app.selected_menu_item) {
                app.character_count = count;
                return Some(AppAction::StartTraining);
            }
        }
        KeyCode::Char(' ') if app.selected_menu_item == MENU_OPTIONS.len() => {
            app.diagnosis_mode = !app.diagnosis_mode;
        }
        KeyCode::Char('r') => {
            app.enter_report_view();
        }
        KeyCode::Char('h') => {
            app.help_scroll = Some(0);
        }
        KeyCode::Char('s') => app.enter_settings_view(),
        KeyCode::Char('q') => {
            app.should_quit = true;
        }
        _ => {}
    }
    None
}

fn handle_settings_events(app: &mut App, key: event::KeyEvent) -> Option<AppAction> {
    use SettingsFocus::{Add, Cancel, Category, Model, NewCategory, Save};

    let focus = app.settings.focus;
    match key.code {
        KeyCode::Esc => app.return_from_settings(),
        KeyCode::Char(' ') if let Category(index) = focus => app.toggle_category(index),
        KeyCode::Delete if let Category(index) = focus => app.delete_category(index),
        KeyCode::Enter if focus == Add => app.add_category(),
        KeyCode::Enter if focus == Save => return Some(AppAction::SaveSettings),
        KeyCode::Enter if focus == Cancel => app.return_from_settings(),
        KeyCode::Enter | KeyCode::Tab | KeyCode::BackTab => {
            let backwards = key.code == KeyCode::BackTab
                || (key.code == KeyCode::Tab && key.modifiers.contains(KeyModifiers::SHIFT));
            let last = crate::category::ALL.len() + app.settings.draft.custom.len() - 1;
            app.settings.focus = match (focus, backwards) {
                (Model, false) => Category(0),
                (Category(index), false) if index < last => Category(index + 1),
                (Category(_), false) | (Add, true) => NewCategory,
                (NewCategory, false) | (Save, true) => Add,
                (Add, false) | (Cancel, true) => Save,
                (Save, false) | (Model, true) => Cancel,
                (Cancel, false) | (Category(0), true) => Model,
                (Category(index), true) => Category(index - 1),
                (NewCategory, true) => Category(last),
            };
        }
        _ => {
            let input = match focus {
                Model => &mut app.settings.input,
                NewCategory => &mut app.settings.new_category,
                _ => return None,
            };
            match key.code {
                KeyCode::Backspace => {
                    input.pop();
                    app.settings.error = None;
                }
                KeyCode::Char(ch)
                    if crate::category::valid_name_char(ch)
                        && !key.modifiers.contains(KeyModifiers::CONTROL) =>
                {
                    if focus == NewCategory && input.chars().count() >= crate::category::NAME_LIMIT
                    {
                        app.settings.error =
                            Some(SettingsError::Add("カテゴリ名は 20 文字までです。"));
                        return None;
                    }
                    input.push(ch);
                    app.settings.error = None;
                }
                _ => {}
            }
        }
    }
    None
}

fn handle_editing_events(app: &mut App, key: event::KeyEvent) -> Option<AppAction> {
    if key.code == KeyCode::Char('s') && key.modifiers.contains(KeyModifiers::CONTROL) {
        if app.original_text.is_some()
            && app
                .summary_input
                .lines()
                .iter()
                .any(|line| !line.trim().is_empty())
        {
            app.stop_editing();
            return Some(AppAction::Evaluate);
        }
    } else if key.code == KeyCode::Esc {
        app.stop_editing();
    } else {
        handle_summary_key(&mut app.summary_input, key);
    }
    None
}

fn handle_summary_key(input: &mut TextArea<'_>, key: event::KeyEvent) {
    let control = KeyModifiers::CONTROL;
    let shift = KeyModifiers::SHIFT;
    match (key.code, key.modifiers) {
        (KeyCode::Home | KeyCode::End, modifiers)
            if modifiers.difference(control | shift).is_empty() =>
        {
            move_summary_to_end(input, key);
        }
        (KeyCode::Char(ch), KeyModifiers::CONTROL) => handle_summary_control(input, ch),
        (KeyCode::Char('Z' | 'z'), modifiers) if modifiers == control | shift => {
            input.redo();
        }
        (KeyCode::Backspace, modifiers)
            if modifiers == control || modifiers == KeyModifiers::ALT =>
        {
            input.delete_word();
        }
        (KeyCode::Delete, modifiers) if modifiers == control || modifiers == KeyModifiers::ALT => {
            input.delete_next_word();
        }
        (KeyCode::Enter, modifiers) if modifiers.difference(shift).is_empty() => {
            insert_summary_newline(input);
        }
        (KeyCode::Tab | KeyCode::BackTab, modifiers) if modifiers.difference(shift).is_empty() => {
            indent_summary_selection(input, key.code == KeyCode::BackTab);
        }
        (KeyCode::Char(ch), modifiers) if modifiers == control | KeyModifiers::ALT => {
            input.insert_char(ch);
        }
        (KeyCode::Left | KeyCode::Right, modifiers)
            if modifiers.difference(control | shift).is_empty() =>
        {
            input.input(key);
        }
        (
            KeyCode::Char(_)
            | KeyCode::Backspace
            | KeyCode::Delete
            | KeyCode::Up
            | KeyCode::Down
            | KeyCode::PageUp
            | KeyCode::PageDown,
            modifiers,
        ) if modifiers.difference(shift).is_empty() => {
            input.input(key);
        }
        _ => {}
    }
}

fn move_summary_to_end(input: &mut TextArea<'_>, key: event::KeyEvent) {
    let home = key.code == KeyCode::Home;
    let target = if key.modifiers.contains(KeyModifiers::CONTROL) {
        if home {
            CursorMove::Top
        } else {
            CursorMove::Bottom
        }
    } else {
        summary_row_end(input, home)
    };
    if !key.modifiers.contains(KeyModifiers::SHIFT) {
        input.cancel_selection();
    } else if !input.is_selecting() {
        input.start_selection();
    }
    input.move_cursor(target);
}

fn handle_summary_control(input: &mut TextArea<'_>, ch: char) {
    match ch {
        'a' => input.select_all(),
        'c' => {
            let selected = input
                .selection_range()
                .map_or_else(String::new, |(start, end)| {
                    selected_summary_text(input, start, end)
                });
            input.set_yank_text(selected);
        }
        'x' => {
            if !input.cut() {
                input.set_yank_text(String::new());
            }
        }
        'v' => {
            input.paste();
        }
        'd' => {
            duplicate_summary_text(input);
        }
        'y' => {
            let row = input.cursor().0;
            if let Some(line) = input.lines().get(row) {
                let line_len = line.chars().count() + usize::from(row + 1 < input.lines().len());
                input.cancel_selection();
                input.move_cursor(CursorMove::Head);
                input.delete_str(line_len);
            }
        }
        'z' => {
            input.undo();
        }
        _ => {}
    }
}

fn insert_summary_newline(input: &mut TextArea<'_>) {
    let DataCursor(row, col) = input
        .selection_range()
        .map_or_else(|| input.cursor(), |(start, _)| start.into());
    let mut newline = String::from("\n");
    if let Some(line) = input.lines().get(row) {
        newline.extend(
            line.chars()
                .take(col)
                .take_while(|ch| matches!(ch, ' ' | '\t')),
        );
    }
    input.insert_str(newline);
}

fn indent_summary_selection(input: &mut TextArea<'_>, dedent: bool) {
    let Some((start, end)) = input.selection_range().filter(|(start, end)| start != end) else {
        if !dedent {
            input.insert_tab();
        }
        return;
    };
    let (Ok(first), Ok(last)) = (u16::try_from(start.0), u16::try_from(end.0)) else {
        return;
    };
    let backwards = input.cursor() == DataCursor::from(start);
    let width = usize::from(input.tab_length());
    let indent = " ".repeat(width);
    let mut start_col = start.1;
    let mut end_col = end.1;
    input.cancel_selection();
    for row in first..=last {
        input.move_cursor(CursorMove::Jump(row, 0));
        let (removed, added) = if dedent {
            let removed = input.lines().get(usize::from(row)).map_or(0, |line| {
                line.bytes()
                    .take(width)
                    .take_while(|byte| matches!(byte, b' ' | b'\t'))
                    .count()
            });
            input.delete_str(removed);
            (removed, 0)
        } else {
            input.insert_str(&indent);
            (0, width)
        };
        if row == first {
            start_col = start_col.saturating_sub(removed) + added;
        }
        if row == last {
            end_col = end_col.saturating_sub(removed) + added;
        }
    }
    let (Ok(start_col), Ok(end_col)) = (u16::try_from(start_col), u16::try_from(end_col)) else {
        return;
    };
    let (start, end) = (
        CursorMove::Jump(first, start_col),
        CursorMove::Jump(last, end_col),
    );
    let (anchor, cursor) = if backwards {
        (end, start)
    } else {
        (start, end)
    };
    input.move_cursor(anchor);
    input.start_selection();
    input.move_cursor(cursor);
}

fn selected_summary_text(
    input: &TextArea<'_>,
    (first_row, first_col): (usize, usize),
    (last_row, last_col): (usize, usize),
) -> String {
    input
        .lines()
        .iter()
        .enumerate()
        .skip(first_row)
        .take(last_row - first_row + 1)
        .map(|(row, line)| {
            let start = if row == first_row { first_col } else { 0 };
            let end = if row == last_row {
                last_col
            } else {
                usize::MAX
            };
            line.chars()
                .skip(start)
                .take(end - start)
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn duplicate_summary_text(input: &mut TextArea<'_>) {
    if let Some((start, end)) = input.selection_range()
        && start != end
    {
        let (Ok(row), Ok(col)) = (u16::try_from(end.0), u16::try_from(end.1)) else {
            return;
        };
        let duplicate = selected_summary_text(input, start, end);
        input.cancel_selection();
        input.move_cursor(CursorMove::Jump(row, col));
        input.insert_str(duplicate);
    } else {
        let DataCursor(row, col) = input.cursor();
        if let Some(line) = input.lines().get(row) {
            let duplicate = if row + 1 < input.lines().len() {
                format!("{line}\n")
            } else {
                line.clone()
            };
            input.cancel_selection();
            input.move_cursor(CursorMove::Head);
            input.insert_str(duplicate);
            let cursor = input.cursor();
            if let (Ok(row), Ok(col)) = (u16::try_from(cursor.0), u16::try_from(cursor.1 + col)) {
                input.move_cursor(CursorMove::Jump(row, col));
            }
        }
    }
}

fn summary_row_end(input: &TextArea<'_>, home: bool) -> CursorMove {
    let row = input.screen_cursor().row;
    let start = input.screen_to_data(row, 0);
    let end = input.screen_to_data(row, usize::MAX);
    let col = if home {
        let indent = input.lines().get(start.0).map_or(0, |line| {
            line.chars()
                .skip(start.1)
                .take(end.1 - start.1)
                .take_while(|ch| matches!(ch, ' ' | '\t'))
                .count()
        });
        let after_indent = start.1 + indent;
        if after_indent == input.cursor().1 {
            start.1
        } else {
            after_indent
        }
    } else if end != start && end == input.screen_to_data(row + 1, 0) {
        end.1 - 1
    } else {
        end.1
    };

    match (u16::try_from(start.0), u16::try_from(col)) {
        (Ok(row), Ok(col)) => CursorMove::Jump(row, col),
        _ if home => CursorMove::Head,
        _ => CursorMove::End,
    }
}

fn handle_report_events(app: &mut App, key: event::KeyEvent) -> Option<AppAction> {
    if let Some(history) = &mut app.feedback_history {
        match key.code {
            KeyCode::Esc => app.feedback_history = None,
            KeyCode::Down | KeyCode::Char('j') => history.scroll = history.scroll.saturating_add(1),
            KeyCode::Up | KeyCode::Char('k') => history.scroll = history.scroll.saturating_sub(1),
            _ => {}
        }
        return None;
    }
    if let Some(choice) = app.report_reset_choice {
        return match key.code {
            KeyCode::Enter => {
                app.report_reset_choice = None;
                matches!(choice, ResetChoice::Yes).then_some(AppAction::ResetStats)
            }
            KeyCode::Esc => {
                app.report_reset_choice = None;
                None
            }
            KeyCode::Tab | KeyCode::BackTab => {
                app.report_reset_choice = Some(match choice {
                    ResetChoice::Yes => ResetChoice::No,
                    ResetChoice::No => ResetChoice::Yes,
                });
                None
            }
            _ => None,
        };
    }
    match key.code {
        KeyCode::Delete => app.report_reset_choice = Some(ResetChoice::No),
        KeyCode::Down if key.modifiers.contains(KeyModifiers::SHIFT) => {
            app.weekly_report_scroll = app.weekly_report_scroll.saturating_add(1);
        }
        KeyCode::Up if key.modifiers.contains(KeyModifiers::SHIFT) => {
            app.weekly_report_scroll = app.weekly_report_scroll.saturating_sub(1);
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.report_scroll = app.report_scroll.saturating_add(1);
        }
        KeyCode::Up | KeyCode::Char('k') => app.report_scroll = app.report_scroll.saturating_sub(1),
        KeyCode::Char('h') => app.help_scroll = Some(0),
        KeyCode::Char('r') => {
            app.return_from_aux_view();
        }
        KeyCode::Char('q') => {
            app.should_quit = true;
        }
        _ => {}
    }
    None
}

fn handle_help_events(app: &mut App, key: event::KeyEvent, scroll: u16) {
    match key.code {
        KeyCode::Char('h') => {
            app.help_scroll = None;
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.help_scroll = Some(scroll.saturating_add(1));
        }
        KeyCode::Up | KeyCode::Char('k') => {
            app.help_scroll = Some(scroll.saturating_sub(1));
        }
        KeyCode::Char('q') => {
            app.should_quit = true;
        }
        _ => {}
    }
}

fn handle_normal_mode_events(app: &mut App, key: event::KeyEvent) -> Option<AppAction> {
    match key.code {
        KeyCode::Char('i') | KeyCode::Enter => {
            if app.original_text.is_some()
                && app.pending_evaluation.is_none()
                && !app.show_evaluation_overlay
            {
                app.begin_editing();
            }
        }
        KeyCode::Char('e') => {
            if !app.evaluation_text.lines.is_empty() {
                app.show_evaluation_overlay.toggle();
                if app.show_evaluation_overlay {
                    app.evaluation_overlay_scroll = 0;
                }
            }
        }
        KeyCode::Char('n') => {
            if app.pending_evaluation.is_none()
                && (app.show_evaluation_overlay || app.generation_error.is_some())
            {
                app.show_evaluation_overlay = false;
                return Some(AppAction::NextTraining);
            }
        }
        KeyCode::Char('r') => {
            app.enter_report_view();
        }
        KeyCode::Char('s') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if app.pending_evaluation.is_some() {
                return Some(AppAction::RetrySave);
            }
        }
        KeyCode::Char('s') => app.enter_settings_view(),
        KeyCode::Char('h') => {
            app.help_scroll = Some(0);
        }
        KeyCode::Char('q') => {
            app.should_quit = true;
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if app.show_evaluation_overlay && key.modifiers.contains(KeyModifiers::SHIFT) {
                let (visible_height, visible_width) = app.evaluation_viewport_size();
                let max_scroll =
                    calculate_max_scroll(&app.evaluation_text, visible_height, visible_width);
                app.evaluation_overlay_scroll = app
                    .evaluation_overlay_scroll
                    .saturating_add(1)
                    .min(max_scroll);
            } else {
                app.original_text_scroll = app.original_text_scroll.saturating_add(1);
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            if app.show_evaluation_overlay && key.modifiers.contains(KeyModifiers::SHIFT) {
                app.evaluation_overlay_scroll = app.evaluation_overlay_scroll.saturating_sub(1);
            } else {
                app.original_text_scroll = app.original_text_scroll.saturating_sub(1);
            }
        }
        _ => {}
    }
    None
}

fn calculate_max_scroll(text: &Text<'_>, visible_height: u16, visible_width: u16) -> u16 {
    if visible_width == 0 || visible_height == 0 {
        return 0;
    }
    let paragraph = Paragraph::new(text.clone()).wrap(Wrap { trim: false });
    let total_lines = u16::try_from(paragraph.line_count(visible_width)).unwrap_or(u16::MAX);
    total_lines.saturating_sub(visible_height)
}

#[cfg(test)]
mod tests {
    use super::{
        App, AppAction, KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind, Rect,
        SettingsFocus, ViewMode, calculate_max_scroll, handle_editing_events, handle_key_event,
        handle_menu_events, handle_mouse_event, handle_normal_mode_events, handle_report_events,
        handle_settings_events, handle_summary_key, ui,
    };
    use crate::app::{SUMMARY_LINE_ENDING, SettingsError};
    use ratatui::{
        Terminal,
        backend::{Backend, TestBackend},
        buffer::Buffer,
        crossterm::event::KeyEvent,
        style::{Color, Modifier},
        text::Text,
    };
    use ratatui_textarea::TextArea;

    fn click_label(
        app: &mut App,
        terminal: &mut Terminal<TestBackend>,
        label: &str,
    ) -> Option<AppAction> {
        let frame = terminal.draw(|frame| ui::render(app, frame)).unwrap();
        let buffer = frame.buffer;
        let text = label.replace(' ', "");
        let position = buffer
            .area
            .positions()
            .find(|position| {
                let symbols = (position.x..buffer.area.right())
                    .map(|x| buffer[(x, position.y)].symbol())
                    .flat_map(str::chars)
                    .filter(|ch| *ch != ' ');
                buffer[*position].symbol() != " "
                    && symbols.take(text.chars().count()).eq(text.chars())
            })
            .unwrap_or_else(|| panic!("missing label: {label}"));
        let mut mouse = MouseEvent {
            column: position.x,
            row: position.y,
            kind: MouseEventKind::Moved,
            modifiers: KeyModifiers::NONE,
        };
        handle_mouse_event(app, mouse);
        let hovered = terminal.draw(|frame| ui::render(app, frame)).unwrap();
        assert!(
            hovered.buffer[position]
                .modifier
                .contains(Modifier::REVERSED),
            "{label}"
        );
        handle_mouse_event(
            app,
            MouseEvent {
                column: 0,
                row: 0,
                ..mouse
            },
        );
        let left = terminal.draw(|frame| ui::render(app, frame)).unwrap();
        assert!(!left.buffer[position].modifier.contains(Modifier::REVERSED));
        mouse.kind = MouseEventKind::Down(MouseButton::Left);
        let action = handle_mouse_event(app, mouse);
        terminal.draw(|frame| ui::render(app, frame)).unwrap();
        action
    }

    #[test]
    fn mouse_menu_and_dialog_labels_follow_the_rendered_cells() {
        let mut app = App::default();
        for (width, height) in [(120, 45), (147, 50)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            let mut click = |app: &mut App, label: &str| click_label(app, &mut terminal, label);
            for count in crate::app::MENU_OPTIONS {
                let action = click(&mut app, &format!("{count} 文字"));
                assert!(matches!(action, Some(AppAction::StartTraining)));
                assert_eq!(app.character_count, count);
            }
            let before = app.diagnosis_mode;
            click(&mut app, "診断モード");
            assert_ne!(app.diagnosis_mode, before);
            click(&mut app, "s:設定");
            assert!(app.view_mode == ViewMode::Settings);
            app.return_from_settings();
            click(&mut app, "h:ヘルプ");
            assert_eq!(app.help_scroll, Some(0));
            handle_mouse_event(
                &mut app,
                MouseEvent {
                    kind: MouseEventKind::Down(MouseButton::Left),
                    column: width - 7,
                    row: height - 2,
                    modifiers: KeyModifiers::NONE,
                },
            );
            assert!(!app.should_quit);
            click(&mut app, "h:閉じる");
            assert!(app.help_scroll.is_none());
            click(&mut app, "r:レポート");
            assert!(app.view_mode == ViewMode::Report);
            click(&mut app, "h:ヘルプ");
            click(&mut app, "h:閉じる");
            click(&mut app, "r:閉じる");
            assert!(app.view_mode == ViewMode::Menu);
            app.missing_keys = Some("GROQ_API_KEY");
            click(&mut app, "Enter / Esc");
            assert!(app.missing_keys.is_none());
            click(&mut app, "q:終了");
            assert!(app.should_quit);
            app.should_quit = false;
        }
    }

    #[test]
    fn mouse_training_respects_submission_and_overlay_state() {
        let mut app = App::default();
        let mut terminal = Terminal::new(TestBackend::new(120, 45)).unwrap();
        let mut click = |app: &mut App, label: &str| click_label(app, &mut terminal, label);
        app.begin_training_generation(false);
        app.apply_generated_text("原文".into());
        click(&mut app, "i:入力");
        assert!(app.view_mode == ViewMode::Editing);
        assert!(click(&mut app, "Ctrl+S:送信").is_none());
        click(&mut app, "Esc:戻る");
        assert!(app.view_mode == ViewMode::Normal);
        click(&mut app, "i:入力");
        app.summary_input.insert_str("要約");
        assert!(matches!(
            click(&mut app, "Ctrl+S:送信"),
            Some(AppAction::Evaluate)
        ));
        app.fail_evaluation_format();
        click(&mut app, "e:閉じる");
        assert!(!app.show_evaluation_overlay);
        click(&mut app, "e:結果");
        assert!(app.show_evaluation_overlay);
        assert!(matches!(
            click(&mut app, "n:次の問題"),
            Some(AppAction::NextTraining)
        ));
        app.begin_training_generation(true);
        app.apply_generation_error(&"test");
        assert!(matches!(
            click(&mut app, "n:再試行"),
            Some(AppAction::NextTraining)
        ));
    }

    fn feedback_report(now: jiff::Timestamp) -> App {
        use crate::evaluation::{self, Judgment, Outcome};
        use crate::models::{
            EvaluationScores, MigratedOutcome, MigratedRecord, RecordedOutcome, TrainingResult,
        };
        use jiff::SignedDuration;

        let mut app = App::default();
        app.enter_report_view();
        let scores = evaluation::parse_jev_response(&evaluation::tests::response()).unwrap();
        let record = |timestamp, comment: &str| {
            let evaluation = EvaluationScores {
                scores: scores.clone(),
                judgment: Judgment::Review,
                total_score: scores.total_score(),
                improvements: ["理解".into(), comment.into(), "根拠".into()],
            };
            TrainingResult::new(timestamp, 400, RecordedOutcome::Evaluated { evaluation })
        };
        let old = RecordedOutcome::Migrated(MigratedRecord {
            outcome: MigratedOutcome::Outcome(Outcome::Pass),
        });
        app.stats.results = vec![
            record(now - SignedDuration::from_hours(72), "別の日"),
            record(now, "一回目"),
            TrainingResult::new(now, 720, old),
            record(now, &format!("{}二回目", "長い指摘".repeat(40))),
        ];
        app
    }

    #[test]
    fn scrolled_heatmap_opens_only_the_selected_days_feedback() {
        let now = jiff::Timestamp::now();
        let today = jiff::tz::TimeZone::system().to_datetime(now).date();
        let mut app = feedback_report(now);
        let mut terminal = Terminal::new(TestBackend::new(120, 45)).unwrap();
        terminal.draw(|frame| ui::render(&mut app, frame)).unwrap();
        terminal.backend_mut().resize(80, 32);
        app.report_scroll = u16::MAX;
        let frame = terminal.draw(|frame| ui::render(&mut app, frame)).unwrap();
        let initial = app.report_scroll;
        assert!(initial > 0);
        assert!(
            app.heatmap_cells
                .iter()
                .all(|(position, _)| frame.buffer[*position].symbol() == "■")
        );
        let click = |date| {
            let &(cell, _) = app
                .heatmap_cells
                .iter()
                .find(|(_, day)| *day == date)
                .unwrap();
            assert_eq!(frame.buffer[cell].symbol(), "■");
            MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: cell.x,
                row: cell.y,
                modifiers: KeyModifiers::NONE,
            }
        };
        let selected = click(today);
        let position = (selected.column, selected.row);
        assert_eq!(frame.buffer[position].fg, ratatui::style::Color::Cyan);
        let empty = click(today.yesterday().unwrap());
        handle_mouse_event(&mut app, selected);
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        handle_key_event(&mut app, key(KeyCode::Delete));
        assert!(app.report_reset_choice.is_none());
        let mut draw = |app: &mut App| {
            let frame = terminal.draw(|frame| ui::render(app, frame)).unwrap();
            frame
                .buffer
                .content()
                .iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect::<String>()
                .replace(' ', "")
        };
        let first = draw(&mut app);
        assert!(first.contains("一回目") && !first.contains("別の日"));
        assert!(first.contains("この回の指摘は保存されていません"));
        let wheel = MouseEvent {
            kind: MouseEventKind::ScrollDown,
            ..selected
        };
        handle_mouse_event(&mut app, wheel);
        assert_eq!(app.feedback_history.as_ref().unwrap().scroll, 1);
        for _ in 0..40 {
            handle_key_event(&mut app, key(KeyCode::Char('j')));
        }
        assert!(draw(&mut app).contains("二回目"));
        handle_key_event(&mut app, key(KeyCode::Esc));
        assert!(app.feedback_history.is_none());
        assert_eq!(app.report_scroll, initial);
        handle_mouse_event(&mut app, empty);
        assert!(draw(&mut app).contains("この日の記録はありません"));
        click_label(&mut app, &mut terminal, "Esc:閉じる");
        assert!(app.feedback_history.is_none());
    }

    #[test]
    fn help_handles_keys_without_changing_the_evaluation_behind_it() {
        let mut app = App::default();
        app.begin_training_generation(false);
        app.apply_generated_text("原文".to_owned());
        app.finish_evaluation(Text::raw("評価結果"), crate::evaluation::Outcome::Pass);
        app.evaluation_overlay_scroll = 2;
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);

        assert!(handle_key_event(&mut app, key(KeyCode::Char('h'))).is_none());
        assert!(handle_key_event(&mut app, key(KeyCode::Down)).is_none());
        assert_eq!(app.help_scroll, Some(1));
        assert!(handle_key_event(&mut app, key(KeyCode::Char('e'))).is_none());
        assert!(handle_key_event(&mut app, key(KeyCode::Char('n'))).is_none());
        assert!(handle_key_event(&mut app, key(KeyCode::Char('h'))).is_none());

        assert_eq!(app.help_scroll, None);
        assert_eq!(app.original_text_scroll, 0);
        assert_eq!(app.evaluation_overlay_scroll, 2);
        assert!(app.show_evaluation_overlay);
        assert!(matches!(app.view_mode, ViewMode::Normal));
    }

    #[test]
    fn report_wheel_follows_the_rendered_panel_boundary() {
        let mut app = App::default();
        app.enter_report_view();
        let mut terminal = Terminal::new(TestBackend::new(147, 45)).unwrap();
        let frame = terminal.draw(|frame| ui::render(&mut app, frame)).unwrap();
        assert_eq!(frame.buffer[(88, 8)].symbol(), "┌");
        let wheel = |column, row| MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        };
        handle_mouse_event(&mut app, wheel(88, 8));
        assert_eq!(app.weekly_report_scroll, 1);
        handle_mouse_event(&mut app, wheel(87, 8));
        handle_mouse_event(&mut app, wheel(87, 0));
        assert_eq!(app.report_scroll, 1);
    }

    #[test]
    fn report_scroll_keys_work_and_reopening_resets_the_position() {
        let mut app = App::default();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        handle_menu_events(&mut app, key(KeyCode::Char('r')));
        handle_report_events(&mut app, key(KeyCode::Up));
        assert_eq!(app.report_scroll, 0);
        handle_report_events(&mut app, key(KeyCode::Char('j')));
        handle_report_events(&mut app, key(KeyCode::Down));
        handle_report_events(&mut app, key(KeyCode::Char('k')));
        assert_eq!(app.report_scroll, 1);
        assert_eq!(app.weekly_report_scroll, 0);
        let shifted = |code| KeyEvent::new(code, KeyModifiers::SHIFT);
        handle_report_events(&mut app, shifted(KeyCode::Down));
        handle_report_events(&mut app, shifted(KeyCode::Down));
        handle_report_events(&mut app, shifted(KeyCode::Up));
        assert_eq!(app.weekly_report_scroll, 1);
        assert_eq!(app.report_scroll, 1);
        handle_report_events(&mut app, key(KeyCode::Char('r')));
        handle_menu_events(&mut app, key(KeyCode::Char('r')));
        assert!(matches!(app.view_mode, ViewMode::Report));
        assert_eq!(app.report_scroll, 0);
        assert_eq!(app.weekly_report_scroll, 0);
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn report_help_opens_and_returns_to_the_report() -> Result<(), Box<dyn std::error::Error>> {
        let mut app = App::default();
        app.enter_report_view();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let help = key(KeyCode::Char('h'));
        let mut terminal = Terminal::new(TestBackend::new(120, 45))?;

        handle_key_event(&mut app, key(KeyCode::Delete));
        handle_key_event(&mut app, help);
        assert!(app.help_scroll.is_none());
        handle_key_event(&mut app, key(KeyCode::Esc));

        handle_key_event(&mut app, help);
        assert_eq!(app.help_scroll, Some(0));
        assert_report_help_mouse_scroll(&mut app, &mut terminal);
        handle_key_event(&mut app, key(KeyCode::Down));
        assert_eq!(app.help_scroll, Some(1));
        handle_key_event(&mut app, key(KeyCode::Up));
        assert_eq!(app.help_scroll, Some(0));
        assert_eq!(app.report_scroll, 0);

        app.help_scroll = Some(u16::MAX);
        terminal.draw(|frame| ui::render(&mut app, frame))?;
        assert!(matches!(app.help_scroll, Some(scroll) if scroll > 0 && scroll < u16::MAX));

        handle_key_event(&mut app, help);
        assert!(app.help_scroll.is_none());
        assert!(app.view_mode == ViewMode::Report);
        let report = terminal.draw(|frame| ui::render(&mut app, frame))?;
        assert!(!report.buffer[(0, 0)].modifier.contains(Modifier::DIM));
        Ok(())
    }

    fn assert_report_help_mouse_scroll(app: &mut App, terminal: &mut Terminal<TestBackend>) {
        let overlay = terminal
            .draw(|frame| ui::render(app, frame))
            .expect("draw report help");
        assert!(overlay.buffer[(0, 0)].modifier.contains(Modifier::DIM));
        let initial = overlay.buffer.clone();
        let area = app.calculate_overlay_area();
        let scroll = |kind| MouseEvent {
            kind,
            column: area.x + 1,
            row: area.y + 1,
            modifiers: KeyModifiers::NONE,
        };
        handle_mouse_event(app, scroll(MouseEventKind::ScrollDown));
        assert_eq!(app.help_scroll, Some(1));
        let shifted = terminal
            .draw(|frame| ui::render(app, frame))
            .expect("draw scrolled report help");
        assert_ne!(shifted.buffer, &initial);
        for column in area.x + 1..area.right() - 1 {
            assert_eq!(
                shifted.buffer[(column, area.y + 1)],
                initial[(column, area.y + 2)]
            );
        }
        handle_mouse_event(app, scroll(MouseEventKind::ScrollUp));
        assert_eq!(app.help_scroll, Some(0));
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn report_character_buttons_switch_badges_without_changing_daily_or_weekly_view()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::evaluation::Outcome;
        use crate::models::{MigratedOutcome, MigratedRecord, RecordedOutcome, TrainingResult};

        let mut app = App::default();
        app.enter_report_view();
        let now = jiff::Timestamp::now();
        let passed = RecordedOutcome::Migrated(MigratedRecord {
            outcome: MigratedOutcome::Outcome(Outcome::Pass),
        });
        app.stats.results = vec![TrainingResult::new(now, 400, passed.clone()); 5];
        app.stats
            .results
            .push(TrainingResult::new(now, 720, passed.clone()));
        let mut terminal = Terminal::new(TestBackend::new(120, 45))?;
        let initial = terminal
            .draw(|frame| ui::render(&mut app, frame))?
            .buffer
            .clone();
        let buttons = app.report_character_buttons;
        let button_row = buttons[0].y;
        assert_report_character_button_layout(&initial, buttons);
        let cell = |buffer: &Buffer, glyph: &str| {
            (0..80).any(|column| buffer[(column, button_row + 1)].symbol() == glyph)
        };
        assert!(cell(&initial, "6"));
        assert!(!cell(&initial, "🔥"));
        let click = |column| MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row: button_row,
            modifiers: KeyModifiers::NONE,
        };
        handle_mouse_event(&mut app, click(buttons[0].right()));
        assert_eq!(app.report_character_count, None);

        handle_mouse_event(&mut app, click(buttons[0].x));
        assert_eq!(app.report_character_count, Some(400));
        let filtered = terminal.draw(|frame| ui::render(&mut app, frame))?;
        assert!(cell(filtered.buffer, "5"));
        assert!(cell(filtered.buffer, "🔥"));
        let body_start = usize::from(button_row + 5) * 120;
        assert_eq!(
            initial.content().get(body_start..),
            filtered.buffer.content().get(body_start..)
        );
        handle_mouse_event(&mut app, click(buttons[0].x));
        assert_eq!(app.report_character_count, None);

        handle_mouse_event(&mut app, click(buttons[2].x));
        let empty = terminal.draw(|frame| ui::render(&mut app, frame))?;
        assert_badge_rows(
            empty.buffer,
            button_row,
            ["連続正解: 0", "獲得済み (連続): 0", "獲得済み (累積): 0"],
        );

        let failed = RecordedOutcome::Migrated(MigratedRecord {
            outcome: MigratedOutcome::Outcome(Outcome::Fail),
        });
        app.stats.results.clear();
        for wins in [15, 12, 3] {
            if !app.stats.results.is_empty() {
                app.stats
                    .results
                    .push(TrainingResult::new(now, 400, failed.clone()));
            }
            app.stats
                .results
                .extend(vec![TrainingResult::new(now, 400, passed.clone()); wins]);
        }
        handle_mouse_event(&mut app, click(buttons[0].x));
        let populated = terminal.draw(|frame| ui::render(&mut app, frame))?;
        assert_badge_rows(
            populated.buffer,
            button_row,
            ["連続正解: 3", "獲得済み (連続): 3", "獲得済み (累積): 1"],
        );
        Ok(())
    }

    fn assert_report_character_button_layout(
        initial: &Buffer,
        buttons: [Rect; crate::app::MENU_OPTIONS.len()],
    ) {
        let button_row = buttons[0].y;
        let symbol = |column, row| initial[(column, row)].symbol();
        for (button, count) in buttons.into_iter().zip(crate::app::MENU_OPTIONS) {
            let label: String = (button.x..button.right())
                .map(|column| symbol(column, button_row))
                .collect();
            assert_eq!(label, format!(" {count} "));
            for column in button.x..button.right() {
                assert!(
                    initial[(column, button_row)]
                        .modifier
                        .contains(Modifier::REVERSED)
                );
            }
        }
        assert_eq!(buttons[0].right() + 1, buttons[1].x);
        assert_eq!(symbol(buttons[0].right(), button_row), " ");
        assert_eq!(symbol(0, button_row + 1), "連");
    }

    fn assert_badge_rows(buffer: &Buffer, button_row: u16, labels: [&str; 3]) {
        let mut expected = Buffer::empty(Rect::new(0, 0, 80, 3));
        for (row, label) in (0..3).zip(labels) {
            expected.set_string(0, row, label, ratatui::style::Style::default());
            let actual_row = (0..80).map(|column| buffer[(column, button_row + 1 + row)].symbol());
            let expected_row = (0..80).map(|column| expected[(column, row)].symbol());
            assert!(actual_row.eq(expected_row), "badge row must match {label}");
        }
    }

    #[test]
    #[expect(
        clippy::panic_in_result_fn,
        reason = "Test assertions report the failed invariant"
    )]
    fn report_reset_requires_confirmation_and_buttons_match_click_targets()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut app = App::default();
        app.enter_report_view();
        let area = Rect::new(0, 0, 120, 45);
        let reset = ui::report_reset_button(area);
        let (yes, no) = ui::report_reset_dialog_buttons(area);
        let mouse = |target: Rect, kind| MouseEvent {
            kind,
            column: target.x,
            row: target.y,
            modifiers: KeyModifiers::NONE,
        };
        let click = |target| mouse(target, MouseEventKind::Down(MouseButton::Left));
        let mut terminal = Terminal::new(TestBackend::new(area.width, area.height))?;

        let report = terminal.draw(|frame| ui::render(&mut app, frame))?;
        assert_report_reset_button(report.buffer, reset, area);
        assert!(handle_mouse_event(&mut app, click(yes)).is_none());
        let previous_reset = Rect::new(reset.x, area.bottom() - 1, reset.width, 1);
        assert!(handle_mouse_event(&mut app, click(previous_reset)).is_none());
        assert!(app.report_reset_choice.is_none());

        assert!(handle_mouse_event(&mut app, click(reset)).is_none());
        let dialog = terminal.draw(|frame| ui::render(&mut app, frame))?;
        assert_report_reset_dialog_buttons(dialog.buffer, yes, no);
        let right_click = mouse(yes, MouseEventKind::Down(MouseButton::Right));
        assert!(handle_mouse_event(&mut app, right_click).is_none());
        assert!(app.report_reset_choice.is_some());
        assert!(handle_mouse_event(&mut app, click(no)).is_none());
        assert!(app.report_reset_choice.is_none());
        assert!(app.view_mode == ViewMode::Report);

        assert!(handle_mouse_event(&mut app, click(reset)).is_none());
        assert!(matches!(
            handle_mouse_event(&mut app, click(yes)),
            Some(AppAction::ResetStats)
        ));
        assert!(app.report_reset_choice.is_none());
        Ok(())
    }

    fn assert_report_reset_button(buffer: &Buffer, reset: Rect, area: Rect) {
        assert_eq!(reset.right(), area.right());
        assert_eq!(reset.y, area.bottom() - 5);
        assert!(
            buffer[(reset.x, reset.y)]
                .modifier
                .contains(Modifier::REVERSED)
        );
    }

    fn assert_report_reset_dialog_buttons(buffer: &Buffer, yes: Rect, no: Rect) {
        assert_eq!(buffer[(yes.x + 1, yes.y)].symbol(), "Y");
        assert_eq!(buffer[(no.x + 1, no.y)].symbol(), "N");
        assert!(
            buffer[(yes.x + 1, yes.y)]
                .modifier
                .contains(Modifier::REVERSED)
        );
        assert!(
            buffer[(no.x + 1, no.y)]
                .modifier
                .contains(Modifier::REVERSED | Modifier::UNDERLINED)
        );
    }

    #[test]
    fn report_reset_defaults_to_cancel_and_requires_keyboard_confirmation() {
        let mut app = App::default();
        app.enter_report_view();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert!(handle_key_event(&mut app, key(KeyCode::Delete)).is_none());
        assert!(handle_key_event(&mut app, key(KeyCode::Enter)).is_none());
        assert!(app.report_reset_choice.is_none());
        assert!(handle_key_event(&mut app, key(KeyCode::Delete)).is_none());
        assert!(handle_key_event(&mut app, key(KeyCode::Tab)).is_none());
        assert!(matches!(
            handle_key_event(&mut app, key(KeyCode::Enter)),
            Some(AppAction::ResetStats)
        ));
    }

    #[test]
    fn diagnosis_toggles_with_space_only_on_its_menu_row() {
        let mut app = App::default();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let space = key(KeyCode::Char(' '));
        let enter = key(KeyCode::Enter);

        for (up, down) in [
            (KeyCode::Up, KeyCode::Down),
            (KeyCode::Char('k'), KeyCode::Char('j')),
        ] {
            handle_key_event(&mut app, key(up));
            assert_eq!(app.selected_menu_item, crate::app::MENU_OPTIONS.len());
            handle_key_event(&mut app, key(down));
            assert_eq!(app.selected_menu_item, 0);
            assert_eq!(app.character_count, 400);
        }

        handle_menu_events(&mut app, space);
        assert!(!app.diagnosis_mode);
        for _ in crate::app::MENU_OPTIONS {
            handle_menu_events(&mut app, key(KeyCode::Down));
        }
        assert!(handle_menu_events(&mut app, enter).is_none());
        assert!(handle_menu_events(&mut app, space).is_none());
        assert!(app.diagnosis_mode);
        handle_menu_events(&mut app, space);
        assert!(!app.diagnosis_mode);
        handle_menu_events(&mut app, space);

        handle_menu_events(&mut app, key(KeyCode::Up));
        assert!(matches!(
            handle_menu_events(&mut app, enter),
            Some(AppAction::StartTraining)
        ));
        assert_eq!(app.character_count, 2880);
        assert!(app.diagnosis_mode);
    }

    #[test]
    fn settings_form_shows_the_model_and_tracks_the_cursor() {
        let mut app = App::default();
        app.settings.model = "test".to_owned();
        app.enter_settings_view();
        let Ok(mut terminal) = Terminal::new(TestBackend::new(100, 30));
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);

        let Ok(_) = terminal.draw(|frame| crate::ui::render(&mut app, frame));
        assert!(terminal.backend().cursor_visible());
        assert_eq!(terminal.backend().cursor_position(), (8, 3).into());
        assert_eq!(terminal.backend().buffer()[(3, 3)].symbol(), "[");
        assert_eq!(terminal.backend().buffer()[(4, 3)].symbol(), "t");

        handle_settings_events(&mut app, key(KeyCode::Char('a')));
        handle_settings_events(&mut app, key(KeyCode::Char('日')));
        handle_settings_events(&mut app, key(KeyCode::Backspace));
        assert_eq!(app.settings.input, "testa");
        let Ok(_) = terminal.draw(|frame| crate::ui::render(&mut app, frame));
        assert_eq!(terminal.backend().cursor_position(), (9, 3).into());
        assert_eq!(terminal.backend().buffer()[(8, 3)].symbol(), "a");

        app.settings.input = "x".repeat(100);
        handle_settings_events(&mut app, key(KeyCode::Char('z')));
        let Ok(_) = terminal.draw(|frame| crate::ui::render(&mut app, frame));
        assert_eq!(terminal.backend().buffer()[(94, 3)].symbol(), "z");
        assert_eq!(terminal.backend().cursor_position(), (95, 3).into());
        assert_eq!(terminal.backend().buffer()[(96, 3)].symbol(), "]");

        app.settings.input.clear();
        let Ok(_) = terminal.draw(|frame| crate::ui::render(&mut app, frame));
        assert_eq!(terminal.backend().buffer()[(3, 3)].symbol(), "[");
        assert_eq!(terminal.backend().cursor_position(), (4, 3).into());
        assert_eq!(terminal.backend().buffer()[(96, 3)].symbol(), "]");
    }

    #[test]
    fn clicking_the_visible_model_input_restores_focus() {
        let mut app = App::default();
        app.enter_settings_view();
        let mut terminal = Terminal::new(TestBackend::new(78, 22)).unwrap();
        terminal.draw(|frame| ui::render(&mut app, frame)).unwrap();
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 4,
            row: 3,
            modifiers: KeyModifiers::NONE,
        };
        app.settings.focus = SettingsFocus::NewCategory;
        handle_mouse_event(&mut app, click);
        assert_eq!(app.settings.focus, SettingsFocus::Model);
        let key = KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE);
        handle_settings_events(&mut app, key);
        assert!(app.settings.input.ends_with('x'));

        app.settings.focus = SettingsFocus::NewCategory;
        terminal.backend_mut().resize(77, 22);
        terminal.draw(|frame| ui::render(&mut app, frame)).unwrap();
        handle_mouse_event(&mut app, click);
        assert_eq!(app.settings.focus, SettingsFocus::NewCategory);
    }

    #[test]
    fn settings_form_routes_save() {
        let mut app = App::default();
        app.enter_settings_view();
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let enter = key(KeyCode::Enter);
        handle_settings_events(&mut app, key(KeyCode::Char('a')));
        for _ in 0..crate::category::ALL.len() + 3 {
            handle_settings_events(&mut app, key(KeyCode::Tab));
        }
        terminal.draw(|frame| ui::render(&mut app, frame)).unwrap();
        assert!(!terminal.backend().cursor_visible());
        let screen = terminal.backend().buffer();
        assert!(
            screen[(3, 24)]
                .modifier
                .contains(Modifier::REVERSED | Modifier::UNDERLINED)
        );
        assert_eq!(screen[(10, 24)].modifier, Modifier::REVERSED);
        assert!(matches!(
            handle_settings_events(&mut app, enter),
            Some(AppAction::SaveSettings)
        ));
    }

    #[test]
    fn settings_reverse_navigation_reaches_cancel() {
        let mut app = App::default();
        app.enter_settings_view();
        app.settings.focus = SettingsFocus::Save;
        app.settings.input.push('a');
        let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        let back_tab = KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT);
        handle_settings_events(&mut app, back_tab);
        assert_eq!(app.settings.focus, SettingsFocus::Add);
        handle_settings_events(&mut app, back_tab);
        assert_eq!(app.settings.focus, SettingsFocus::NewCategory);
        handle_settings_events(&mut app, back_tab);
        for index in (0..crate::category::ALL.len()).rev() {
            assert_eq!(app.settings.focus, SettingsFocus::Category(index));
            handle_settings_events(&mut app, back_tab);
        }
        assert_eq!(app.settings.focus, SettingsFocus::Model);
        handle_settings_events(&mut app, back_tab);
        assert_eq!(app.settings.focus, SettingsFocus::Cancel);
        assert!(handle_settings_events(&mut app, enter).is_none());
        assert!(app.view_mode == ViewMode::Menu);
        assert_eq!(app.settings.input, "");
    }

    #[test]
    fn settings_buttons_respond_to_left_clicks() {
        let mut app = App::default();
        app.enter_settings_view();
        let Ok(mut terminal) = Terminal::new(TestBackend::new(100, 30));
        let Ok(_) = terminal.draw(|frame| ui::render(&mut app, frame));
        let click = |column| MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row: 24,
            modifiers: KeyModifiers::NONE,
        };

        assert!(handle_mouse_event(&mut app, click(9)).is_none());
        assert!(matches!(
            handle_mouse_event(&mut app, click(4)),
            Some(AppAction::SaveSettings)
        ));
        assert!(handle_mouse_event(&mut app, click(11)).is_none());
        assert!(app.view_mode == ViewMode::Menu);
        assert_eq!(app.settings.input, "");
    }

    #[test]
    fn settings_errors_appear_below_the_button_that_triggered_them() {
        let mut app = App::default();
        app.enter_settings_view();
        let Ok(mut terminal) = Terminal::new(TestBackend::new(120, 45));

        app.settings.draft.selected.clear();
        crate::save_settings(&mut app);
        let Ok(_) = terminal.draw(|frame| ui::render(&mut app, frame));
        let screen = terminal.backend().buffer();
        for row in [6, 7, 11, 12] {
            assert!((3..117).all(|column| screen[(column, row)].symbol() == " "));
        }
        assert_eq!(screen[(3, 8)].symbol(), "カ");
        assert_eq!(screen[(3, 13)].symbol(), "新");
        assert_eq!(screen[(3, 15)].symbol(), " ");
        assert_eq!(screen[(4, 39)].symbol(), "S");
        assert_eq!(screen[(3, 40)].symbol(), "カ");
        assert_eq!(screen[(3, 40)].fg, Color::Red);

        app.settings.new_category = crate::category::DEFAULTS[0].to_owned();
        app.add_category();
        let Ok(_) = terminal.draw(|frame| ui::render(&mut app, frame));
        let screen = terminal.backend().buffer();
        assert_eq!(screen[(3, 15)].symbol(), "同");
        assert_eq!(screen[(3, 15)].fg, Color::Red);
        assert_eq!(screen[(3, 40)].symbol(), " ");
    }

    #[test]
    fn add_error_keeps_save_and_cancel_visible_when_the_list_is_full() {
        let mut app = App::default();
        app.enter_settings_view();
        app.settings.new_category = "海".into();
        app.add_category();
        app.settings.new_category = "海".into();
        app.add_category();
        let mut terminal = Terminal::new(TestBackend::new(100, 22)).unwrap();
        terminal.draw(|frame| ui::render(&mut app, frame)).unwrap();
        let screen = terminal.backend().buffer();
        assert_eq!(screen[(3, 14)].symbol(), "新");
        assert_eq!(screen[(4, 16)].symbol(), "S");
        assert_eq!(screen[(11, 16)].symbol(), "C");
        assert_eq!(screen[(3, 17)].symbol(), "同");
    }

    #[test]
    fn category_clicks_and_keyboard_edit_only_the_draft() {
        let mut app = App::default();
        app.enter_settings_view();
        let Ok(mut terminal) = Terminal::new(TestBackend::new(120, 45));
        let Ok(_) = terminal.draw(|frame| ui::render(&mut app, frame));
        let click = |app: &mut App, column, row| {
            handle_mouse_event(
                app,
                MouseEvent {
                    kind: MouseEventKind::Down(MouseButton::Left),
                    column,
                    row,
                    modifiers: KeyModifiers::NONE,
                },
            );
        };
        assert_eq!(terminal.backend().buffer()[(4, 9)].symbol(), "x");
        click(&mut app, 3, 9);
        click(&mut app, 25, 9);
        assert_eq!(app.settings.draft.selected, [] as [&str; 0]);
        crate::save_settings(&mut app);
        assert!(app.view_mode == ViewMode::Settings);
        assert!(matches!(app.settings.error, Some(SettingsError::Save(_))));
        click(&mut app, 61, 10);
        click(&mut app, 39, 9);
        let Ok(_) = terminal.draw(|frame| ui::render(&mut app, frame));
        assert_eq!(terminal.backend().buffer()[(4, 9)].symbol(), " ");
        assert_eq!(terminal.backend().buffer()[(58, 10)].symbol(), "x");
        assert_eq!(app.settings.draft.selected, ["天文学", "歴史"]);
        let back_tab = KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT);
        for _ in 0..5 {
            handle_settings_events(&mut app, back_tab);
        }
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        handle_settings_events(&mut app, key(KeyCode::Char(' ')));
        assert_eq!(app.settings.draft.selected, ["歴史"]);
        handle_settings_events(&mut app, key(KeyCode::Esc));
        app.enter_settings_view();
        assert_eq!(app.settings.draft.selected, crate::category::DEFAULTS);
    }

    #[test]
    fn custom_category_input_and_add_button_edit_only_the_draft() {
        let mut app = App::default();
        app.enter_settings_view();
        let mut terminal = Terminal::new(TestBackend::new(120, 45)).unwrap();
        terminal.draw(|frame| ui::render(&mut app, frame)).unwrap();
        let click = |column| MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row: 14,
            modifiers: KeyModifiers::NONE,
        };
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        handle_mouse_event(&mut app, click(4));
        let input = format!("\n\r\u{2028}\u{2029}{}", "海".repeat(21));
        for ch in input.chars() {
            handle_settings_events(&mut app, key(KeyCode::Char(ch)));
        }
        let name = "海".repeat(20);
        assert_eq!(app.settings.new_category, name);
        terminal.draw(|frame| ui::render(&mut app, frame)).unwrap();
        let screen = terminal.backend().buffer();
        assert_eq!(screen[(42, 14)].symbol(), "海");
        assert_eq!(screen[(44, 14)].symbol(), "]");
        assert_eq!(screen[(47, 14)].symbol(), "追");
        assert_eq!(screen[(46, 14)].modifier, Modifier::REVERSED);
        assert_eq!(screen[(51, 14)].modifier, Modifier::REVERSED);
        handle_mouse_event(&mut app, click(47));
        assert_eq!(app.settings.new_category, "");
        assert!(app.settings.draft.selected.contains(&name));
        assert_eq!(app.settings.categories.custom, [] as [&str; 0]);
        app.settings.new_category.clone_from(&name);
        handle_settings_events(&mut app, key(KeyCode::Enter));
        assert_eq!(
            app.settings.error,
            Some(SettingsError::Add("同じ名前のカテゴリがあります。"))
        );
        assert_eq!(app.settings.draft.custom, [name]);
        app.settings.new_category = " 海洋生物 ".into();
        handle_settings_events(&mut app, key(KeyCode::Enter));
        handle_settings_events(&mut app, key(KeyCode::Enter));
        assert_eq!(app.settings.draft.custom.last().unwrap(), "海洋生物");
        handle_settings_events(&mut app, key(KeyCode::Esc));
        app.enter_settings_view();
        assert_eq!(app.settings.draft.custom, [] as [&str; 0]);
    }

    #[test]
    fn delete_buttons_follow_the_display_width_of_each_name() {
        let mut app = App::default();
        app.enter_settings_view();
        app.settings.draft.custom = vec!["海".repeat(20), "海洋生物".into()];
        let mut terminal = Terminal::new(TestBackend::new(120, 45)).unwrap();
        terminal.draw(|frame| ui::render(&mut app, frame)).unwrap();
        assert_eq!(terminal.backend().buffer()[(49, 11)].symbol(), "[");
        assert_eq!(terminal.backend().buffer()[(17, 12)].symbol(), "[");
        assert_eq!(terminal.backend().buffer()[(3, 15)].symbol(), "新");
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 49,
            row: 11,
            modifiers: KeyModifiers::NONE,
        };
        handle_mouse_event(&mut app, click);
        assert_eq!(app.settings.draft.custom, ["海洋生物"]);
    }

    #[test]
    fn scrolled_category_click_toggles_the_visible_name() {
        let mut app = App::default();
        app.enter_settings_view();
        for index in 0..25 {
            app.settings.new_category = format!("項目{index}");
            app.add_category();
        }
        let mut terminal = Terminal::new(TestBackend::new(120, 45)).unwrap();
        terminal.draw(|frame| ui::render(&mut app, frame)).unwrap();
        assert_eq!(terminal.backend().buffer()[(11, 11)].symbol(), "1");
        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 4,
            row: 11,
            modifiers: KeyModifiers::NONE,
        };
        for (kind, expected) in [
            (MouseEventKind::ScrollUp, "0"),
            (MouseEventKind::ScrollDown, "1"),
        ] {
            handle_mouse_event(&mut app, MouseEvent { kind, ..click });
            terminal.draw(|frame| ui::render(&mut app, frame)).unwrap();
            assert_eq!(terminal.backend().buffer()[(11, 11)].symbol(), expected);
        }
        handle_mouse_event(&mut app, click);
        let selected = &app.settings.draft.selected;
        assert!(!selected.iter().any(|name| name == "項目1"));
        assert_eq!(terminal.backend().buffer()[(15, 11)].symbol(), "削");
        handle_mouse_event(
            &mut app,
            MouseEvent {
                column: 15,
                ..click
            },
        );
        assert_eq!(app.settings.draft.custom.get(1).unwrap(), "項目2");
        assert_eq!(app.settings.draft.custom.len(), 24);
        app.settings.focus = SettingsFocus::Category(crate::category::ALL.len());
        terminal.draw(|frame| ui::render(&mut app, frame)).unwrap();
        assert_eq!(terminal.backend().buffer()[(11, 11)].symbol(), "0");
        assert_eq!(terminal.backend().buffer()[(4, 11)].symbol(), "x");
    }

    #[test]
    fn delete_removes_only_custom_categories_until_cancelled() {
        let mut app = App::default();
        app.settings.categories.custom = vec!["海洋生物".into(), "地理".into()];
        app.settings.categories.selected = app.settings.categories.custom.clone();
        app.enter_settings_view();
        let first = crate::category::ALL.len();
        app.settings.focus = SettingsFocus::Category(first);
        let delete = KeyEvent::new(KeyCode::Delete, KeyModifiers::NONE);
        handle_settings_events(&mut app, delete);
        assert_eq!(app.settings.draft.custom, ["地理"]);
        assert_eq!(app.settings.draft.selected, ["地理"]);
        assert_eq!(app.settings.focus, SettingsFocus::Category(first));
        handle_settings_events(&mut app, delete);
        assert_eq!(app.settings.draft.custom, [] as [&str; 0]);
        assert_eq!(app.settings.draft.selected, [] as [&str; 0]);
        assert_eq!(app.settings.focus, SettingsFocus::Category(first - 1));
        crate::save_settings(&mut app);
        assert_eq!(
            app.settings.error,
            Some(SettingsError::Save("カテゴリを 1 つ以上選択してください。"))
        );
        handle_settings_events(&mut app, KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        app.enter_settings_view();
        app.settings.focus = SettingsFocus::Category(0);
        handle_settings_events(&mut app, delete);
        assert_eq!(app.settings.draft.custom, ["海洋生物", "地理"]);
        assert_eq!(app.settings.draft.selected, ["海洋生物", "地理"]);
    }

    #[test]
    fn settings_escape_discards_unsaved_input() {
        let mut app = App::default();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        app.enter_settings_view();
        handle_settings_events(&mut app, key(KeyCode::Char('b')));
        assert!(handle_settings_events(&mut app, key(KeyCode::Esc)).is_none());
        assert!(app.view_mode == ViewMode::Menu);
        assert_eq!(app.settings.input, "");
    }

    #[test]
    fn generation_failure_disables_submission_and_allows_retry() {
        let mut app = App::default();
        let next = KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE);
        let edit = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        let submit = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
        for next_question in [false, true] {
            app.begin_training_generation(next_question);
            app.apply_generation_error(&"通信エラー");
            app.summary_input.insert_str("要約");
            assert!(handle_normal_mode_events(&mut app, edit).is_none());
            assert!(app.view_mode == ViewMode::Normal);
            assert!(handle_editing_events(&mut app, submit).is_none());
            assert!(matches!(
                handle_normal_mode_events(&mut app, next),
                Some(AppAction::NextTraining)
            ));

            app.prepare_next_training();
            app.apply_generated_text("原文".to_owned());
            handle_normal_mode_events(&mut app, edit);
            app.summary_input.insert_str("要約");
            assert!(matches!(
                handle_editing_events(&mut app, submit),
                Some(AppAction::Evaluate)
            ));
        }
    }

    #[test]
    fn summary_input_wraps_and_keeps_edits_in_a_narrow_terminal() {
        let mut app = App::default();
        let Ok(mut terminal) = Terminal::new(TestBackend::new(52, 9));
        app.begin_training_generation(false);
        app.apply_generated_text("問題文".to_owned());
        let Ok(_) = terminal.draw(|frame| crate::ui::render(&mut app, frame));

        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let submit = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL);
        handle_normal_mode_events(&mut app, key(KeyCode::Char('i')));
        handle_editing_events(&mut app, key(KeyCode::Char(' ')));
        assert!(handle_editing_events(&mut app, submit).is_none());
        handle_editing_events(&mut app, key(KeyCode::Backspace));

        let long_line = format!("先{}末", "日".repeat(38));
        for ch in long_line.chars() {
            handle_editing_events(&mut app, key(KeyCode::Char(ch)));
        }
        let Ok(_) = terminal.draw(|frame| crate::ui::render(&mut app, frame));
        assert_summary_wrap_and_home(&mut app, &mut terminal);

        move_summary_cursor(&mut app, &mut terminal, KeyCode::Down);
        for code in [KeyCode::End, KeyCode::Enter, KeyCode::Char('要')] {
            handle_editing_events(&mut app, key(code));
            let Ok(_) = terminal.draw(|frame| crate::ui::render(&mut app, frame));
        }
        handle_editing_events(&mut app, key(KeyCode::Esc));
        assert!(app.view_mode == ViewMode::Normal);
        handle_normal_mode_events(&mut app, key(KeyCode::Enter));
        assert!(app.view_mode == ViewMode::Editing);
        assert!(matches!(
            handle_editing_events(&mut app, submit),
            Some(AppAction::Evaluate)
        ));
        assert_eq!(
            app.summary_input.lines().join(SUMMARY_LINE_ENDING),
            format!("{long_line}{SUMMARY_LINE_ENDING}要")
        );
        assert!(app.view_mode == ViewMode::Normal);
    }

    fn assert_summary_wrap_and_home(app: &mut App, terminal: &mut Terminal<TestBackend>) {
        let Ok(cursor) = terminal.backend_mut().get_cursor_position();
        let buffer = terminal.backend().buffer();
        assert!(buffer.content().iter().any(|cell| cell.symbol() == "末"));

        handle_editing_events(app, KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        let Ok(_) = terminal.draw(|frame| ui::render(app, frame));
        let Ok(visual_home) = terminal.backend_mut().get_cursor_position();
        assert_eq!(visual_home.x, 27);
        assert_eq!(visual_home.y, cursor.y);
        move_summary_cursor(app, terminal, KeyCode::Up);
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(27, 2)].symbol(), "先");
        assert_eq!(buffer[(27, 3)].symbol(), "日");
        assert_eq!(buffer[(51, 2)].symbol(), "│");
    }

    fn move_summary_cursor(app: &mut App, terminal: &mut Terminal<TestBackend>, code: KeyCode) {
        for _ in 0..4 {
            handle_editing_events(app, KeyEvent::new(code, KeyModifiers::NONE));
            let Ok(_) = terminal.draw(|frame| ui::render(app, frame));
        }
    }

    #[test]
    fn summary_input_preserves_clipboard_and_line_editing_shortcuts() {
        let mut input = TextArea::from(["一行目", "二行目"]);
        let control = KeyModifiers::CONTROL;
        let ctrl = |ch| KeyEvent::new(KeyCode::Char(ch), control);

        handle_summary_key(&mut input, ctrl('d'));
        assert_eq!(input.lines(), ["一行目", "一行目", "二行目"]);
        handle_summary_key(&mut input, ctrl('y'));
        assert_eq!(input.lines(), ["一行目", "二行目"]);
        handle_summary_key(&mut input, ctrl('z'));
        assert_eq!(input.lines(), ["一行目", "一行目", "二行目"]);
        handle_summary_key(
            &mut input,
            KeyEvent::new(KeyCode::Char('Z'), control | KeyModifiers::SHIFT),
        );
        assert_eq!(input.lines(), ["一行目", "二行目"]);

        handle_summary_key(&mut input, ctrl('a'));
        let selection = input.selection_range();
        handle_summary_key(&mut input, ctrl('c'));
        assert_eq!(input.selection_range(), selection);
        handle_summary_key(&mut input, ctrl('x'));
        assert!(input.is_empty());
        handle_summary_key(&mut input, ctrl('v'));
        assert_eq!(input.lines(), ["一行目", "二行目"]);

        handle_summary_key(&mut input, KeyEvent::new(KeyCode::Home, KeyModifiers::NONE));
        handle_summary_key(&mut input, ctrl('k'));
        assert_eq!(input.lines(), ["一行目", "二行目"]);

        handle_summary_key(&mut input, ctrl('a'));
        handle_summary_key(&mut input, KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(input.lines(), ["    一行目", "    二行目"]);
        handle_summary_key(
            &mut input,
            KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT),
        );
        assert_eq!(input.lines(), ["一行目", "二行目"]);
    }

    #[test]
    fn summary_cursor_stays_visible_when_text_fills_the_row() {
        let mut app = App::default();
        let Ok(mut terminal) = Terminal::new(TestBackend::new(52, 9));
        app.begin_editing();
        app.summary_input.insert_str("日".repeat(12));

        let Ok(_) = terminal.draw(|frame| crate::ui::render(&mut app, frame));

        assert!(terminal.backend().cursor_visible());
        assert_eq!(terminal.backend().cursor_position().x, 50);
    }

    #[test]
    fn original_text_keeps_wide_characters_inside_the_pane() {
        let mut app = App::default();
        let Ok(mut terminal) = Terminal::new(TestBackend::new(150, 49));
        app.begin_training_generation(false);
        app.apply_generated_text("始本文末".to_owned());
        let Ok(_) = terminal.draw(|frame| crate::ui::render(&mut app, frame));
        assert_eq!(terminal.backend().buffer()[(1, 2)].symbol(), "始");
        assert_eq!(terminal.backend().buffer()[(7, 2)].symbol(), "末");

        let text = format!("始\n{}a {}末", "本文\n".repeat(41), "日".repeat(35));
        app.apply_generated_text(text.clone());
        let Ok(_) = terminal.draw(|frame| crate::ui::render(&mut app, frame));

        let screen = terminal.backend().buffer();
        assert_eq!(app.original_text.as_deref(), Some(text.as_str()));
        assert_eq!(screen[(1, 2)].symbol(), "始");
        assert_eq!(screen[(74, 44)].symbol(), "│");
        assert_ne!(screen[(73, 44)].symbol(), "末");

        for _ in 0..2 {
            let _ = handle_normal_mode_events(
                &mut app,
                KeyEvent::new(KeyCode::Down, KeyModifiers::NONE),
            );
            let Ok(_) = terminal.draw(|frame| crate::ui::render(&mut app, frame));
            assert_eq!(terminal.backend().buffer()[(1, 44)].symbol(), "末");
        }
    }

    #[test]
    fn calculate_max_scroll_uses_inner_height_without_extra_border_adjustment() {
        let text = Text::raw("1\n2\n3\n4\n5");
        assert_eq!(calculate_max_scroll(&text, 3, 10), 2);
    }

    #[test]
    fn calculate_max_scroll_returns_zero_when_content_fits() {
        let text = Text::raw("1\n2\n3");
        assert_eq!(calculate_max_scroll(&text, 3, 10), 0);
    }

    #[test]
    fn calculate_max_scroll_returns_zero_for_zero_sized_viewport() {
        let text = Text::raw("1\n2\n3");
        assert_eq!(calculate_max_scroll(&text, 0, 10), 0);
        assert_eq!(calculate_max_scroll(&text, 3, 0), 0);
    }

    #[test]
    fn evaluation_scroll_reveals_the_last_feedback_after_the_added_blank_lines() {
        let Ok(scores) =
            crate::evaluation::parse_jev_response(&crate::evaluation::tests::response())
        else {
            unreachable!("invalid Jev response fixture");
        };
        let total = scores.total_score();
        let judgment = crate::evaluation::Judgment::from_scores(total, scores.critical_error);
        let feedback = ["日".repeat(1_400), "改善2".into(), "末尾".into()];
        let mut app = App::default();
        app.begin_training_generation(false);
        let text = ui::format_evaluation_display(&scores, total, judgment, &feedback);
        app.finish_evaluation(text, judgment.outcome());
        let Ok(mut terminal) = Terminal::new(TestBackend::new(120, 45));
        let last_feedback_visible = |terminal: &Terminal<TestBackend>| {
            terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(ratatui::buffer::Cell::symbol)
                .collect::<String>()
                .replace(' ', "")
                .contains("末尾")
        };
        let Ok(_) = terminal.draw(|frame| ui::render(&mut app, frame));
        assert!(!last_feedback_visible(&terminal));

        for _ in 0..50 {
            let _ = handle_key_event(&mut app, KeyEvent::new(KeyCode::Down, KeyModifiers::SHIFT));
        }
        let Ok(_) = terminal.draw(|frame| ui::render(&mut app, frame));
        assert!(last_feedback_visible(&terminal));
    }
}
