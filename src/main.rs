mod api_client;
mod app;
mod category;
mod config;
mod error;
mod evaluation;
mod events;
mod help;
mod models;
mod reports;
mod stats;
mod stats_analysis;
mod stats_store;
mod tui;
mod ui;

use crate::{
    api_client::ApiClient,
    app::{App, SUMMARY_LINE_ENDING, SettingsError, ViewMode},
    error::AppError,
    evaluation::{
        JevEvaluation, Judgment, ParseEvaluationError, parse_improvements, parse_jev_response,
    },
    events::AppAction,
    models::{EvaluationScores, RecordedOutcome, TrainingResult},
};
use jiff::Timestamp;
use std::mem::DropGuard;

#[tokio::main]
async fn main() -> Result<(), AppError> {
    let mut app = App::default();
    match stats_store::load() {
        Ok(stats) => app.stats = stats,
        Err(error) => {
            app.stats_load_error = Some(format!(
                "成績履歴を読み込めません。保存を停止しました。({error})"
            ));
        }
    }
    let http_client = ApiClient::http_client()?;
    app.api_client = config::api_key("GROQ_API_KEY").map(|key| ApiClient::new(&http_client, key));
    app.jev_api_client =
        config::api_key("JEV_API_KEY").map(|key| ApiClient::new(&http_client, key));
    app.missing_keys = match (app.api_client.is_none(), app.jev_api_client.is_none()) {
        (true, true) => Some("GROQ_API_KEY と JEV_API_KEY"),
        (true, false) => Some("GROQ_API_KEY"),
        (false, true) => Some("JEV_API_KEY"),
        (false, false) => None,
    };
    match config::load_settings() {
        Ok(settings) => {
            app.settings.model = settings.model;
            app.settings.categories = settings.categories;
        }
        Err(_) => {
            app.status_message = "config.toml を読み込めません。既定の設定を使います。".to_string();
        }
    }
    let mut tui = tui::init()?;
    let restore_guard = DropGuard::new((), tui::restore_on_drop);

    while !app.should_quit {
        let redraw_at = (app.view_mode == ViewMode::Report).then(reports::next_buddy_frame);
        tui.draw(|frame| ui::render(&mut app, frame))?;

        if let Some(action) = events::handle_events(&mut app, redraw_at)? {
            match action {
                AppAction::StartTraining => {
                    handle_start_training(&mut app, &mut tui).await?;
                }
                AppAction::Evaluate => handle_evaluate(&mut app, &mut tui).await?,
                AppAction::NextTraining => handle_next_training(&mut app, &mut tui).await?,
                AppAction::SaveSettings => save_settings(&mut app),
                AppAction::RetrySave => save_pending_evaluation(&mut app),
                AppAction::ResetStats => reset_stats(&mut app),
            }
        }
    }

    DropGuard::dismiss(restore_guard);
    tui::restore()?;
    Ok(())
}

fn reset_stats(app: &mut App) {
    match stats_store::reset() {
        Ok(stats) => {
            app.stats = stats;
            app.stats_load_error = None;
            app.pending_evaluation = None;
            app.clear_evaluation();
            app.report_scroll = 0;
            app.weekly_report_scroll = 0;
            app.status_message = "成績をリセットしました。".to_string();
        }
        Err(error) => {
            app.status_message = format!("成績をリセットできませんでした。({error})");
        }
    }
}

fn save_settings(app: &mut App) {
    if app.settings.draft.selected.is_empty() {
        app.settings.error = Some(SettingsError::Save("カテゴリを 1 つ以上選択してください。"));
        return;
    }
    match config::save_settings(&app.settings.input, &app.settings.draft) {
        Ok(model) => {
            app.settings.model = model;
            app.settings.categories.clone_from(&app.settings.draft);
            app.return_from_settings();
            app.status_message = "設定を保存しました。".to_string();
        }
        Err(_) => {
            app.settings.error = Some(SettingsError::Save(
                "保存できません。config.toml と書き込み権限を確認してください。",
            ));
        }
    }
}

async fn generate_text_for_training(app: &mut App) {
    let Some(client) = &app.api_client else {
        app.apply_generation_error(&"GROQ_API_KEY を設定して再起動してください。");
        return;
    };
    let Some(prompt) =
        category::generate_text_prompt(&app.settings.categories.selected, app.character_count)
    else {
        app.apply_generation_error(&"設定でカテゴリを選択してください。");
        return;
    };
    match client.send_chat_request(&app.settings.model, &prompt).await {
        Ok(text) => app.apply_generated_text(text),
        Err(error) => app.apply_generation_error(&safe_api_error_message("Groq", &error)),
    }
}

async fn handle_start_training(app: &mut App, tui: &mut tui::Tui) -> Result<(), AppError> {
    let Some(client) = &app.api_client else {
        app.status_message = "GROQ_API_KEY を設定して再起動してください。".to_string();
        return Ok(());
    };
    if let Err(error) = client.validate_credentials().await {
        app.status_message = safe_api_error_message("Groq", &error);
        return Ok(());
    }
    app.begin_training_generation(false);
    tui.draw(|frame| ui::render(app, frame))?;
    generate_text_for_training(app).await;
    Ok(())
}

async fn handle_evaluate(app: &mut App, tui: &mut tui::Tui) -> Result<(), AppError> {
    app.begin_evaluation();
    tui.draw(|frame| ui::render(app, frame))?;
    let Some(original_text) = app.original_text.as_deref() else {
        app.fail_evaluation_request(&"評価に必要な原文がありません。");
        return Ok(());
    };
    let Some(jev_client) = &app.jev_api_client else {
        app.fail_evaluation_request(&"JEV_API_KEY を設定して再起動してください。");
        return Ok(());
    };
    let Some(groq_client) = &app.api_client else {
        app.fail_evaluation_request(&"GROQ_API_KEY を設定して再起動してください。");
        return Ok(());
    };
    let summary = app.summary_input.lines().join(SUMMARY_LINE_ENDING);
    match evaluate_responses(
        jev_client.evaluate_with_jev(original_text, &summary),
        groq_client.evaluate_summary(&app.settings.model, original_text, &summary),
    )
    .await
    {
        Ok((jev_result, improvements)) => {
            if let Some(result) = finish_evaluation(app, jev_result, improvements) {
                app.pending_evaluation = Some(result);
                save_pending_evaluation(app);
            }
        }
        Err(EvaluationFailure::Request(service, error)) => {
            app.fail_evaluation_request(&safe_api_error_message(service, &error));
        }
        Err(EvaluationFailure::Format(service, error)) => {
            app.fail_evaluation_format();
            if app.diagnosis_mode {
                app.evaluation_text
                    .push_line(format!("診断結果 {service} ／ {error}"));
            }
        }
    }
    Ok(())
}

enum EvaluationFailure {
    Request(&'static str, AppError),
    Format(&'static str, ParseEvaluationError),
}

async fn evaluate_responses(
    jev: impl Future<Output = Result<serde_json::Value, AppError>>,
    groq: impl Future<Output = Result<String, AppError>>,
) -> Result<(JevEvaluation, [String; 3]), EvaluationFailure> {
    let response = jev
        .await
        .map_err(|error| EvaluationFailure::Request("Jev", error))?;
    let evaluation =
        parse_jev_response(&response).map_err(|error| EvaluationFailure::Format("Jev", error))?;
    let text = groq
        .await
        .map_err(|error| EvaluationFailure::Request("Groq", error))?;
    let improvements =
        parse_improvements(&text).map_err(|error| EvaluationFailure::Format("Groq", error))?;
    Ok((evaluation, improvements))
}

fn safe_api_error_message(service: &str, error: &AppError) -> String {
    match error {
        AppError::InvalidApiKey => {
            format!("{service} API キーが無効です。環境変数を確認してください。")
        }
        AppError::ApiClientInitialization => error.to_string(),
        AppError::HttpStatus(status) => format!("{service} API が HTTP {status} を返しました。"),
        AppError::ApiError(error) => match (error.status(), error.is_timeout()) {
            (Some(status), _) => format!("{service} API が HTTP {status} を返しました。"),
            (None, true) => format!("{service} API の通信がタイムアウトしました。"),
            (None, false) => format!("{service} API との通信に失敗しました。"),
        },
        AppError::ResponseParseError(_) => {
            format!("{service} API の JSON 応答を解析できませんでした。")
        }
        AppError::NoChoicesInResponse => format!("{service} API の応答に結果がありません。"),
        AppError::EmptyChatContent => format!("{service} API の応答本文が空です。"),
        AppError::IoError(_) => "設定の読み書きに失敗しました。".to_string(),
    }
}

fn finish_evaluation(
    app: &mut App,
    jev_result: JevEvaluation,
    improvements: [String; 3],
) -> Option<TrainingResult> {
    let completed_at = Timestamp::now();
    let total_score = jev_result.total_score();
    let judgment = Judgment::from_scores(total_score, jev_result.critical_error);
    let display = ui::format_evaluation_display(&jev_result, total_score, judgment, &improvements);
    app.finish_evaluation(display, judgment.outcome());
    (!app.diagnosis_mode && app.stats_load_error.is_none()).then(|| {
        TrainingResult::new(
            completed_at,
            app.character_count,
            RecordedOutcome::Evaluated {
                evaluation: EvaluationScores {
                    scores: jev_result,
                    total_score,
                    judgment,
                    improvements,
                },
            },
        )
    })
}

fn save_pending_evaluation(app: &mut App) {
    if let Some(result) = &app.pending_evaluation {
        match stats_store::record(result) {
            Ok(stats) => {
                app.stats = stats;
                app.pending_evaluation = None;
                app.status_message = app::STATUS_EVALUATED.to_string();
            }
            Err(error) => {
                app.status_message = format!("成績の保存に失敗しました。({error})");
            }
        }
    }
}

async fn handle_next_training(app: &mut App, tui: &mut tui::Tui) -> Result<(), AppError> {
    app.prepare_next_training();
    tui.draw(|frame| ui::render(app, frame))?;
    generate_text_for_training(app).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, future::ready};

    #[test]
    fn diagnosis_shows_completed_evaluation_without_producing_scores_to_save() {
        let Ok(mut jev_result) = parse_jev_response(&evaluation::tests::response()) else {
            unreachable!("invalid Jev response fixture");
        };
        let improvements = ["改善1".into(), "改善2".into(), "改善3".into()];
        jev_result.explicit_information = 4.0;
        jev_result.relationships = 3.0;
        jev_result.critical_error = 0.50;
        for diagnosis_mode in [false, true] {
            let mut app = App {
                diagnosis_mode,
                character_count: 1440,
                ..App::default()
            };
            let scores = finish_evaluation(&mut app, jev_result.clone(), improvements.clone());
            assert!(app.show_evaluation_overlay);
            let display = app.evaluation_text.to_string();
            assert!(display.contains("総合得点: 76点"));
            assert!(display.contains("要確認"));
            assert!(display.contains("項目点の合計: 93点"));
            assert!(display.contains("確率による調整: -17点"));
            assert_eq!(
                scores.map(|result| result.character_count),
                (!diagnosis_mode).then_some(1440)
            );
        }
    }

    #[test]
    fn review_probability_stays_inside_the_displayed_thresholds() {
        let Ok(mut scores) = parse_jev_response(&evaluation::tests::response()) else {
            unreachable!("invalid Jev response fixture");
        };
        for (probability, expected) in [
            (0.30_f64.next_up(), "30%超"),
            (0.70_f64.next_down(), "70%未満"),
        ] {
            scores.critical_error = probability;
            let mut app = App::default();
            finish_evaluation(&mut app, scores.clone(), Default::default());
            assert!(app.evaluation_text.to_string().contains(expected));
        }
    }

    #[tokio::test]
    async fn only_complete_api_responses_produce_a_recordable_evaluation() {
        let groq_called = Cell::new(false);
        let result = evaluate_responses(ready(Err(AppError::InvalidApiKey)), async {
            groq_called.set(true);
            Ok(String::new())
        })
        .await;
        assert!(matches!(
            result,
            Err(EvaluationFailure::Request("Jev", AppError::InvalidApiKey))
        ));
        assert!(!groq_called.get());

        let result = evaluate_responses(ready(Ok(serde_json::json!({"answers": {}}))), async {
            groq_called.set(true);
            Ok(String::new())
        })
        .await;
        assert!(matches!(
            result,
            Err(EvaluationFailure::Format(
                "Jev",
                ParseEvaluationError::MissingField("critical_error")
            ))
        ));
        assert!(!groq_called.get());

        let result = evaluate_responses(
            ready(Ok(evaluation::tests::response())),
            ready(Err(AppError::InvalidApiKey)),
        )
        .await;
        assert!(matches!(
            result,
            Err(EvaluationFailure::Request("Groq", AppError::InvalidApiKey))
        ));

        let result = evaluate_responses(
            ready(Ok(evaluation::tests::response())),
            ready(Ok("改善点1: 不足".to_owned())),
        )
        .await;
        assert!(matches!(
            result,
            Err(EvaluationFailure::Format(
                "Groq",
                ParseEvaluationError::MissingField("改善点2")
            ))
        ));

        let result = evaluate_responses(
            ready(Ok(evaluation::tests::response())),
            ready(Ok(
                "改善点1: 不足\n改善点2: 冗長\n改善点3: 不正確".to_owned()
            )),
        )
        .await;
        assert!(result.is_ok());
    }
}
