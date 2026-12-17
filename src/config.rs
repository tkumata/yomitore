use crate::{category, error::AppError};
use std::fs;
use std::fs::OpenOptions;
use std::io::Write;
use std::mem::DropGuard;
use std::path::{Path, PathBuf};

pub const DEFAULT_MODEL: &str = "openai/gpt-oss-120b";

pub fn api_key(name: &str) -> Option<String> {
    let value = std::env::var(name).ok()?;
    let key = value.trim();
    (!key.is_empty()).then(|| key.to_owned())
}

fn get_config_path() -> Result<PathBuf, AppError> {
    let config_dir = dirs::config_dir().ok_or(AppError::IoError(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        "設定ディレクトリが見つかりません。",
    )))?;
    Ok(config_dir.join("yomitore").join("config.toml"))
}

pub struct Settings {
    pub model: String,
    pub categories: category::Categories,
}

pub fn load_settings() -> Result<Settings, AppError> {
    load_settings_from_path(&get_config_path()?)
}

fn load_settings_from_path(path: &Path) -> Result<Settings, AppError> {
    let config = read_config(path)?;
    Ok(Settings {
        model: configured_model(&config)?.to_owned(),
        categories: configured_categories(&config)?,
    })
}

fn configured_categories(config: &toml::Table) -> Result<category::Categories, AppError> {
    let invalid = || {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "カテゴリの設定が不正です。",
        )
    };
    let mut categories = category::Categories::default();
    if let Some(custom) = config.get("custom_categories") {
        for item in custom.as_array().ok_or_else(invalid)? {
            categories
                .register(item.as_str().ok_or_else(invalid)?)
                .map_err(|_| invalid())?;
        }
    }
    if let Some(value) = config.get("categories") {
        let names = value.as_array().ok_or_else(invalid)?;
        let selected: Vec<_> = categories
            .names()
            .filter(|name| names.iter().any(|item| item.as_str() == Some(*name)))
            .map(str::to_owned)
            .collect();
        if selected.is_empty() || selected.len() != names.len() {
            return Err(invalid().into());
        }
        categories.selected = selected;
    }
    Ok(categories)
}

fn configured_model(config: &toml::Table) -> Result<&str, AppError> {
    match config.get("groq_model") {
        None => Ok(DEFAULT_MODEL),
        Some(toml::Value::String(model)) => model_name(model),
        Some(_) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "groq_model は文字列で指定してください。",
        )
        .into()),
    }
}

fn model_name(input: &str) -> Result<&str, AppError> {
    match input.trim() {
        "" => Ok(DEFAULT_MODEL),
        model if model.contains(char::is_control) => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "モデル ID に制御文字は使えません。",
        )
        .into()),
        model => Ok(model),
    }
}

pub fn save_settings(input: &str, categories: &category::Categories) -> Result<String, AppError> {
    save_settings_to_path(&get_config_path()?, input, categories)
}

fn save_settings_to_path(
    path: &Path,
    input: &str,
    categories: &category::Categories,
) -> Result<String, AppError> {
    let mut config = read_config(path)?;
    configured_model(&config)?;
    configured_categories(&config)?;
    config.insert(
        "categories".to_owned(),
        toml::Value::from(categories.selected.clone()),
    );
    config.insert(
        "custom_categories".to_owned(),
        toml::Value::from(categories.custom.clone()),
    );
    configured_categories(&config)?;
    config.remove("api_key");
    config.remove("jev_api_key");
    let model = model_name(input)?;
    config.insert(
        "groq_model".to_owned(),
        toml::Value::String(model.to_owned()),
    );
    let contents = toml::to_string(&config)
        .map_err(|_| AppError::IoError(std::io::Error::other("設定の保存に失敗しました。")))?;
    write_config_atomically(path, &contents)?;
    Ok(model.to_owned())
}

fn read_config(path: &Path) -> Result<toml::Table, AppError> {
    match fs::read_to_string(path) {
        Ok(contents) => toml::from_str(&contents)
            .map_err(|_| AppError::IoError(std::io::Error::other("設定の解析に失敗しました。"))),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(toml::Table::new()),
        Err(error) => Err(AppError::IoError(error)),
    }
}

fn write_config_atomically(path: &Path, contents: &str) -> Result<(), AppError> {
    let parent = path
        .parent()
        .ok_or(AppError::IoError(std::io::Error::other(
            "設定先が不正です。",
        )))?;
    fs::create_dir_all(parent)?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary =
        path.with_file_name(format!("config.toml.{}.{}.tmp", std::process::id(), nonce));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&temporary)?;
    let cleanup_guard = DropGuard::new(&temporary, |path| {
        let _ = fs::remove_file(path);
    });
    {
        // Close the file before cleanup or replacement, including on Windows.
        let mut file = file;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
    }

    #[cfg(unix)]
    let commit_result = (|| -> Result<(), AppError> {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600))?;
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    #[cfg(not(unix))]
    let commit_result = {
        if !path.exists() {
            fs::rename(&temporary, path).map_err(AppError::from)
        } else {
            let backup =
                path.with_file_name(format!("config.toml.{}.{}.bak", std::process::id(), nonce));
            match fs::rename(path, &backup) {
                Err(error) => Err(AppError::from(error)),
                Ok(()) => match fs::rename(&temporary, path) {
                    Ok(()) => fs::remove_file(backup).map_err(AppError::from),
                    Err(error) => {
                        if fs::rename(&backup, path).is_err() {
                            Err(AppError::IoError(std::io::Error::other(
                                "設定の置換に失敗し、旧設定はバックアップに退避されています。",
                            )))
                        } else {
                            Err(AppError::from(error))
                        }
                    }
                },
            }
        }
    };
    commit_result?;
    DropGuard::dismiss(cleanup_guard);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TemporaryDirectory(PathBuf);

    impl TemporaryDirectory {
        fn new() -> std::io::Result<Self> {
            let nonce = rand::random::<u64>();
            let path = std::env::temp_dir().join(format!(
                "yomitore-config-test-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir(&path)?;
            Ok(Self(path))
        }

        fn config_path(&self) -> PathBuf {
            self.0.join("config.toml")
        }
    }

    impl Drop for TemporaryDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn saving_model_removes_legacy_keys_and_preserves_other_settings() {
        let temp = TemporaryDirectory::new().unwrap();
        let path = temp.config_path();
        let initial = load_settings_from_path(&path).unwrap();
        assert_eq!(initial.model, DEFAULT_MODEL);
        assert_eq!(initial.categories.selected, category::DEFAULTS);
        fs::write(
            &path,
            "other_value = 42\napi_key = 'old'\njev_api_key = 'old'\n",
        )
        .unwrap();
        assert_eq!(load_settings_from_path(&path).unwrap().model, DEFAULT_MODEL);
        save_settings_to_path(
            &path,
            " custom/model ",
            &category::Categories {
                custom: vec!["海洋生物".into(), "地理".into()],
                selected: vec!["歴史".into(), "海洋生物".into()],
            },
        )
        .unwrap();
        let mut saved = load_settings_from_path(&path).unwrap();
        assert_eq!(saved.categories.selected, ["歴史", "海洋生物"]);
        assert_eq!(saved.categories.custom, ["海洋生物", "地理"]);
        assert_eq!(saved.model, "custom/model");
        let config = read_config(&path).unwrap();
        assert!(!config.contains_key("api_key"));
        assert!(!config.contains_key("jev_api_key"));
        assert_eq!(
            config.get("other_value").and_then(toml::Value::as_integer),
            Some(42)
        );
        assert!(saved.categories.remove_custom(category::ALL.len()));
        save_settings_to_path(&path, "  ", &saved.categories).unwrap();
        let categories = load_settings_from_path(&path).unwrap().categories;
        assert_eq!(categories.custom, ["地理"]);
        assert_eq!(categories.selected, ["歴史"]);
        assert_eq!(load_settings_from_path(&path).unwrap().model, DEFAULT_MODEL);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn failed_save_keeps_existing_config_contents() {
        let temp = TemporaryDirectory::new().unwrap();
        let path = temp.config_path();
        for original in [
            "api_key = [invalid toml",
            "groq_model = 42",
            "categories = []",
            "categories = '歴史'",
            "categories = ['歴史', '歴史']",
            "categories = ['未知']",
            "categories = [42]",
            "custom_categories = [42]",
            "custom_categories = ['a\u{2028}b']",
            "custom_categories = ['a\u{2029}b']",
            "custom_categories = ['歴史']",
            "custom_categories = ['地理', '地理']",
            "custom_categories = ['  ']",
            "custom_categories = ['123456789012345678901']",
            r#"custom_categories = ["a\nb"]"#,
            "groq_model = \"bad\\nmodel\"",
        ] {
            fs::write(&path, original).unwrap();
            assert!(load_settings_from_path(&path).is_err());
            assert!(
                save_settings_to_path(&path, "custom", &category::Categories::default()).is_err()
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), original);
        }
    }

    #[test]
    fn successful_write_leaves_only_config_file() -> Result<(), Box<dyn std::error::Error>> {
        let temp = TemporaryDirectory::new()?;
        let path = temp.config_path();
        write_config_atomically(&path, "groq_model = \"custom\"\n")?;

        let mut entries = fs::read_dir(&temp.0)?;
        if entries.next().transpose()?.map(|entry| entry.path()) != Some(path)
            || entries.next().is_some()
        {
            return Err("successful write left unexpected files".into());
        }
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn failed_replacement_removes_temporary_file_and_preserves_destination()
    -> Result<(), Box<dyn std::error::Error>> {
        let temp = TemporaryDirectory::new()?;
        let path = temp.config_path();
        fs::create_dir(&path)?;
        let existing = path.join("existing");
        fs::write(&existing, "preserved")?;

        if !matches!(
            write_config_atomically(&path, "groq_model = \"custom\"\n"),
            Err(AppError::IoError(_))
        ) {
            return Err("replacement over a directory did not return an I/O error".into());
        }
        if fs::read_to_string(existing)? != "preserved" {
            return Err("failed replacement changed the destination".into());
        }
        let mut entries = fs::read_dir(&temp.0)?;
        if entries.next().transpose()?.map(|entry| entry.path()) != Some(path)
            || entries.next().is_some()
        {
            return Err("failed replacement left unexpected files".into());
        }
        Ok(())
    }
}
