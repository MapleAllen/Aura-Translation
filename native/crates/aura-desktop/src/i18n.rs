//! Only the legacy shell opts in to the guest catalog.
#[cfg(test)]
use aura_runtime::i18n as catalog;
pub use aura_runtime::i18n::{message as system_message, text};

// Shared by profile editing and per-translation overrides. The first entry is
// source-only, as in packages/translation-core.
pub(crate) const LANGUAGES: [(&str, &str); 11] = [
    ("auto", "自动检测"),
    ("Chinese", "中文"),
    ("English", "英语"),
    ("Japanese", "日语"),
    ("Korean", "韩语"),
    ("French", "法语"),
    ("German", "德语"),
    ("Spanish", "西班牙语"),
    ("Russian", "俄语"),
    ("Arabic", "阿拉伯语"),
    ("Portuguese", "葡萄牙语"),
];

#[cfg(test)]
use catalog::Catalog;
#[cfg(test)]
use std::sync::OnceLock;

#[cfg(test)]
fn base() -> &'static Catalog {
    static BASE: OnceLock<Catalog> = OnceLock::new();
    BASE.get_or_init(|| Catalog::load(None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::collections::HashMap;

    #[derive(Deserialize)]
    struct Case {
        op: String,
        lang: String,
        input: String,
        args: Vec<String>,
        expected: String,
    }

    #[test]
    fn rust_and_svelte_use_the_same_examples() {
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../../../../ui/lib/i18n.cases.json")).unwrap();
        assert!(!cases.is_empty());
        for row in cases {
            let args: Vec<_> = row.args.iter().map(String::as_str).collect();
            let actual = match row.op.as_str() {
                "tr" => base().tr(&row.lang, &row.input, &args),
                "systemMessage" => system_message(&row.lang, &row.input),
                op => panic!("unknown operation {op}"),
            };
            assert_eq!(actual, row.expected, "{}: {}", row.lang, row.input);
        }
    }

    #[test]
    fn all_translation_arguments_survive_the_english_catalog() {
        fn slots(s: &str) -> Vec<usize> {
            let mut v: Vec<_> = s
                .split('{')
                .skip(1)
                .filter_map(|tail| tail.split_once('}')?.0.parse().ok())
                .collect();
            v.sort_unstable();
            v
        }
        let rows: HashMap<String, String> = serde_json::from_str(catalog::ENGLISH).unwrap();
        for (key, label) in rows {
            assert!(!label.trim().is_empty(), "{key}");
            assert_eq!(slots(&key), slots(&label), "{key}");
            assert_eq!(text("en", &key), label);
        }
    }

    #[test]
    fn no_guest_copy_or_user_text_substitution() {
        assert_eq!(text("en", "Aura 在线试译"), "Aura 在线试译");
        assert_eq!(base().tr("en", "{0}", &["设置 {1} $&"]), "设置 {1} $&");
        assert_eq!(text("other", "设置"), "设置");
    }
}
