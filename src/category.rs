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

pub fn generate_text_prompt(categories: &[&str], count: u16) -> Option<String> {
    let category = *categories.choose(&mut rand::rng())?;
    let instruction = match category {
        MUNICIPAL => "自治体が発行する通知や報告書の文体で、形式的かつ客観的な".to_owned(),
        NEWS => "日本の新聞記事の本文として、事実関係を中心に客観的かつ簡潔な".to_owned(),
        topic => format!("{topic}の具体的なテーマを一つ選び、身近な例を交えて初学者向けに解説する"),
    };
    Some(format!(
        "数式は使わず、言葉で説明してください。{instruction}文章を{count}文字程度で生成してください。"
    ).repeat(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generation_prompt_repeats_the_request_for_each_menu_length() {
        for &category in ALL {
            for count in crate::app::MENU_OPTIONS {
                let prompt = generate_text_prompt(&[category], count).unwrap();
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
                assert!(first.ends_with(&format!("文章を{count}文字程度で生成してください。")));
            }
        }
        let prompt = generate_text_prompt(&["歴史", "医学"], 400).unwrap();
        assert_ne!(prompt.contains("歴史"), prompt.contains("医学"));
        assert!(generate_text_prompt(&[], 400).is_none());
    }
}
