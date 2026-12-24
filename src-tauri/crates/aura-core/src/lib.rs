//! Translation policy shared by desktop and companion builds. No I/O or host state.
use std::collections::BTreeMap;

pub fn choose_language<'a>(text: &str, target: &'a str, second: &'a str) -> &'a str {
    if second.is_empty() {
        return target;
    }
    let mut count = [0usize; 6];
    for c in text.chars() {
        match c as u32 {
            0x3400..=0x9fff | 0x20000..=0x2ffff => count[0] += 1,
            0x3041..=0x30fa => count[1] += 1,
            0xac00..=0xd7af => count[2] += 1,
            0x400..=0x4ff => count[3] += 1,
            0x600..=0x6ff if c.is_alphabetic() => count[4] += 1,
            _ if c.is_ascii_alphabetic() => count[5] += 1,
            _ => {}
        }
    }
    // Kana disambiguate Japanese sentences containing kanji. A single
    // foreign word should not outweigh a longer passage in another script.
    if count[1] > 0 && count[1] * 6 >= count[0] {
        count[1] += count[0];
        count[0] = 0;
    }
    count[0] *= 2;
    let mut lang = "";
    if let Some((i, n)) = count.iter().enumerate().max_by_key(|(_, n)| *n) {
        if *n > 0 && count.iter().filter(|v| *v == n).count() == 1 {
            lang = [
                "Chinese", "Japanese", "Korean", "Russian", "Arabic", "English",
            ][i];
        }
    }
    if lang == "English" {
        let lower = text.to_lowercase();
        let words: Vec<_> = lower.split(|c: char| !c.is_alphabetic()).collect();
        for (name, markers) in [
            (
                "French",
                ["bonjour", "merci", "vous", "avec", "une", "est", "dans"],
            ),
            (
                "Spanish",
                ["hola", "gracias", "usted", "buenos", "días", "una", "que"],
            ),
            (
                "German",
                ["hallo", "danke", "guten", "der", "das", "ist", "und"],
            ),
            (
                "Portuguese",
                ["olá", "obrigado", "obrigada", "não", "uma", "você", "são"],
            ),
        ] {
            if words.iter().any(|word| markers.contains(word)) {
                lang = name;
                break;
            }
        }
    }
    if lang == target {
        second
    } else {
        target
    }
}

pub fn same_language(source: &str, target: &str) -> bool {
    source.trim().eq_ignore_ascii_case(target.trim())
}

// Legacy profiles may contain unstructured glossary lines. Only validate key/value pairs.
pub fn valid_terms(glossary: &str) -> bool {
    let mut terms = BTreeMap::new();
    for line in glossary.lines() {
        if let Some((key, value)) = line.split_once('=').or_else(|| line.split_once('→')) {
            let key = key.trim().to_lowercase();
            let value = value.trim();
            if key.is_empty()
                || value.is_empty()
                || terms.insert(key, value).is_some_and(|old| old != value)
            {
                return false;
            }
        }
    }
    true
}

pub struct PromptOptions<'a> {
    pub dictionary: bool,
    pub instructions: &'a str,
    pub terms: &'a str,
}

pub fn prompt(
    source_lang: &str,
    target_lang: &str,
    text: &str,
    options: Option<PromptOptions<'_>>,
) -> String {
    let mut prompt = build_system_prompt(source_lang, target_lang);
    if let Some(c) = options {
        let word = text.trim();
        if c.dictionary
            && word
                .split(['-', '\''])
                .all(|part| !part.is_empty() && part.chars().all(char::is_alphabetic))
            && word.chars().count() <= 48
            && (word.is_ascii()
                || word.chars().count() <= 4
                || word.chars().all(|ch| (ch as u32) < 0x3000))
        {
            let source = match source_lang {
                "auto" => "Auto-detect the source language.".to_owned(),
                lang => format!("Use {lang} as the source language for pronunciation and meaning."),
            };
            prompt = format!(
                "{source} For this word return only IPA, part of speech and concise meanings in {}.",
                target_lang
            )
        }
        prompt.push_str("\nPreserve code, identifiers, paragraph breaks and formatting.");
        if !c.instructions.trim().is_empty() {
            prompt.push('\n');
            prompt.push_str(c.instructions)
        }
        if !c.terms.trim().is_empty() {
            prompt.push_str("\nUse this glossary:\n");
            prompt.push_str(c.terms)
        }
    }
    prompt
}

fn build_system_prompt(source_lang: &str, target_lang: &str) -> String {
    if source_lang == "auto" {
        format!(
            "You are a professional translator. Auto-detect the source language of the following text \
             and translate it into {}. Output ONLY the translated text, nothing else. \
             Do not add any explanations, notes, or quotation marks.",
            target_lang
        )
    } else {
        format!(
            "You are a professional translator. Translate the following text from {} to {}. \
             Output ONLY the translated text, nothing else. \
             Do not add any explanations, notes, or quotation marks.",
            source_lang, target_lang
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_choices_preserve_the_original_target_unless_it_matches() {
        assert!(same_language(" English", "english "));
        assert_eq!(choose_language("今日は", "Chinese", "English"), "Chinese");
        assert_eq!(choose_language("中文", "Chinese", "English"), "English");
        assert_eq!(choose_language("中文", "Chinese", ""), "Chinese");
    }

    #[test]
    fn glossary_keeps_legacy_notes_but_rejects_ambiguous_pairs() {
        assert!(valid_terms("legacy note\ncat=猫\nCat → 猫"));
        assert!(!valid_terms("cat=猫\nCat → 狗"));
        assert!(!valid_terms("cat → "));
    }

    #[test]
    fn prompt_separates_user_text_from_the_instructions() {
        let options = PromptOptions {
            dictionary: true,
            instructions: "Use short definitions.",
            terms: "cat=猫",
        };
        let word = prompt("English", "Chinese", "kitten", Some(options));
        assert!(word.contains("IPA") && !word.contains("kitten"));
        assert!(word.ends_with("Use short definitions.\nUse this glossary:\ncat=猫"));
        let plain = prompt("auto", "French", "private sentence", None);
        assert!(plain.contains("Auto-detect") && !plain.contains("private sentence"));
        assert!(!plain.contains("glossary"));
    }
}
