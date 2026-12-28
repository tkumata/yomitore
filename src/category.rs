use rand::seq::IndexedRandom;

const MUNICIPAL: &str = "自治体文書風";
const NEWS: &str = "新聞紙風";
pub const DEFAULTS: [&str; 2] = [MUNICIPAL, NEWS];
pub const ALL: &[&str] = &[
    MUNICIPAL,
    NEWS,
    "歴史",
    "医学",
    "古典力学",
    "電磁気学",
    "量子力学",
    "天文学",
];

pub const NAME_LIMIT: usize = 20;

pub fn valid_name_char(ch: char) -> bool {
    !ch.is_control() && !matches!(ch, '\u{2028}' | '\u{2029}')
}

#[derive(Clone)]
pub struct Categories {
    pub custom: Vec<String>,
    pub selected: Vec<String>,
}

impl Default for Categories {
    fn default() -> Self {
        Self {
            custom: Vec::new(),
            selected: DEFAULTS.map(str::to_owned).to_vec(),
        }
    }
}

impl Categories {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        ALL.iter()
            .copied()
            .chain(self.custom.iter().map(String::as_str))
    }

    pub fn remove_custom(&mut self, index: usize) -> bool {
        if !(ALL.len()..ALL.len() + self.custom.len()).contains(&index) {
            return false;
        }
        let name = self.custom.remove(index - ALL.len());
        self.selected.retain(|item| *item != name);
        true
    }

    pub fn register(&mut self, name: &str) -> Result<(), &'static str> {
        if name.is_empty()
            || name.trim() != name
            || !name.chars().all(valid_name_char)
            || name.chars().count() > NAME_LIMIT
        {
            return Err("カテゴリ名は 1 行で 1 ～ 20 文字にしてください。");
        }
        if self.names().any(|item| item == name) {
            return Err("同じ名前のカテゴリがあります。");
        }
        self.custom.push(name.to_owned());
        Ok(())
    }
}

pub fn generate_text_prompt(categories: &[String], count: u16) -> Option<String> {
    let category = categories.choose(&mut rand::rng())?.as_str();
    let instruction = match category {
        MUNICIPAL => "自治体が発行する通知や報告書の文体で、形式的かつ客観的な".to_owned(),
        NEWS => "日本の新聞記事の本文として、事実関係を中心に客観的かつ簡潔な".to_owned(),
        topic => format!("{topic}の具体的なテーマを一つ選び、初学者にもわかる言葉で解説する"),
    };
    let prompt = format!(
        "{instruction}文章を数式は使わずに書いてください。\
         {count}文字は目安です。文字数よりも正確さと意味の通る自然な日本語を優先してください。\
         確立した事実だけを扱い、出来事、固有名詞、数値、引用を捏造しないでください。\
         無理な比喩や水増しを避け、説明が完結したら短くても構いません。\
         出力前に下書きを読み直し、意味が通らない表現、事実誤認、論理の矛盾を修正してください。\
         確かでない記述は省き、修正後の本文だけを出力してください。"
    );
    Some(prompt.repeat(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_prompt_repeats_the_request_for_each_menu_length() {
        for category in ALL.iter().copied().chain(["海洋生物"]) {
            for count in crate::app::MENU_OPTIONS {
                let prompt = generate_text_prompt(&[category.to_owned()], count).unwrap();
                assert!(prompt.contains("数式は使わず"));
                let expected = match category {
                    MUNICIPAL => "自治体",
                    NEWS => "新聞記事",
                    topic => topic,
                };
                assert!(prompt.contains(expected));
                let (first, second) = prompt
                    .split_at_checked(prompt.len() / 2)
                    .expect("the midpoint of the repeated prompt must be a UTF-8 boundary");
                assert_eq!(first, second);
                assert!(first.contains(&format!("{count}文字は目安")));
                assert!(first.contains("確立した事実"));
                assert!(first.contains("無理な比喩や水増しを避け"));
                assert!(first.contains("意味が通らない表現、事実誤認、論理の矛盾を修正"));
                assert!(first.contains("修正後の本文だけを出力"));
            }
        }
        let prompt = generate_text_prompt(&["歴史", "医学"].map(str::to_owned), 400).unwrap();
        assert_ne!(prompt.contains("歴史"), prompt.contains("医学"));
        assert!(generate_text_prompt(&[], 400).is_none());
    }
}
