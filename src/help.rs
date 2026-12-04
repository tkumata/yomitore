use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};

pub const HELP_CONTENT: &str = include_str!(concat!(env!("OUT_DIR"), "/help.txt"));

pub fn styled_lines(content: &str) -> impl Iterator<Item = Line<'_>> {
    let mut style = Style::default();
    content.lines().map(move |line| {
        let mut fragments = line.split('\x1b');
        let mut spans = vec![Span::styled(fragments.next().unwrap_or_default(), style)];
        for fragment in fragments {
            let Some((codes, text)) = fragment
                .strip_prefix('[')
                .and_then(|part| part.split_once('m'))
            else {
                continue;
            };
            for code in codes.split(';') {
                style = match code {
                    "" | "0" => Style::default(),
                    "1" => style.add_modifier(Modifier::BOLD),
                    "3" | "4" => style.add_modifier(Modifier::UNDERLINED),
                    "22" => style.remove_modifier(Modifier::BOLD),
                    "23" | "24" => style.remove_modifier(Modifier::UNDERLINED),
                    _ => style,
                };
            }
            spans.push(Span::styled(text, style));
        }
        Line::from(spans)
    })
}
