//! App-owned labels are local and deterministic; provider descriptions remain provider text.
use std::{cell::Cell, collections::HashMap, sync::OnceLock};
thread_local! {static LANGUAGE:Cell<u8>=const{Cell::new(0)};}
static LABELS: OnceLock<HashMap<&'static str, (&'static str, &'static str)>> = OnceLock::new();

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    ZhCn,
    En,
    ZhTw,
}

pub fn set_language(language: &str) {
    LANGUAGE.set(match language {
        "en" | "en-US" => 1,
        "tw" | "zh-TW" | "zh-Hant" | "zh-hant" => 2,
        _ => 0,
    });
}

pub fn current_lang() -> Lang {
    match LANGUAGE.get() {
        1 => Lang::En,
        2 => Lang::ZhTw,
        _ => Lang::ZhCn,
    }
}
pub fn tr(text: &'static str) -> &'static str {
    let language = LANGUAGE.get();
    if language == 0 {
        return text;
    }
    let labels = LABELS.get_or_init(|| {
        include_str!("../locales/labels.tsv")
            .lines()
            .filter_map(|line| {
                let mut p = line.split('\t');
                Some((p.next()?, (p.next()?, p.next()?)))
            })
            .collect()
    });
    labels
        .get(text)
        .map(|(en, tw)| if language == 1 { *en } else { *tw })
        .unwrap_or(text)
}
pub fn formatted(cn: &str, en: &str, tw: &str, args: &[String]) -> String {
    let template = match LANGUAGE.get() {
        1 => en,
        2 => tw,
        _ => cn,
    };
    let mut result = template.to_string();
    for arg in args {
        result = result.replacen("{}", arg, 1);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn language_switch_keeps_same_semantic_labels() {
        set_language("en");
        assert_eq!(tr("存储"), "Storage");
        set_language("zh-TW");
        assert_eq!(tr("添加存储"), "新增儲存");
        set_language("zh-CN");
        assert_eq!(tr("存储"), "存储");
    }
}
