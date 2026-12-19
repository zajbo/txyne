//! Language list, detection (whatlang + Czech/Slovak disambiguation) and the smart pair.

use whatlang::{Detector, Lang};

pub struct Language {
    pub code: &'static str,
    pub name: &'static str,
}

pub const LANGUAGES: &[Language] = &[
    Language { code: "cs", name: "Czech" },
    Language { code: "sk", name: "Slovak" },
    Language { code: "en", name: "English" },
    Language { code: "de", name: "German" },
    Language { code: "pl", name: "Polish" },
    Language { code: "fr", name: "French" },
    Language { code: "es", name: "Spanish" },
    Language { code: "it", name: "Italian" },
    Language { code: "pt", name: "Portuguese" },
    Language { code: "nl", name: "Dutch" },
    Language { code: "hu", name: "Hungarian" },
    Language { code: "uk", name: "Ukrainian" },
    Language { code: "ru", name: "Russian" },
    Language { code: "ja", name: "Japanese" },
    Language { code: "zh", name: "Chinese" },
];

pub fn name(code: &str) -> &'static str {
    LANGUAGES
        .iter()
        .find(|l| l.code == code)
        .map(|l| l.name)
        .unwrap_or("Unknown")
}

fn to_code(l: Lang) -> &'static str {
    match l {
        Lang::Ces => "cs",
        Lang::Slk => "sk",
        Lang::Eng => "en",
        Lang::Deu => "de",
        Lang::Pol => "pl",
        Lang::Fra => "fr",
        Lang::Spa => "es",
        Lang::Ita => "it",
        Lang::Por => "pt",
        Lang::Nld => "nl",
        Lang::Hun => "hu",
        Lang::Ukr => "uk",
        Lang::Rus => "ru",
        Lang::Jpn => "ja",
        Lang::Cmn => "zh",
        _ => "",
    }
}

#[derive(Clone, Debug)]
pub struct Detection {
    pub code: &'static str,
    #[allow(dead_code)]
    pub confidence: f64,
}

/// Detect language of `text`. Returns None for empty / undecidable input.
pub fn detect(text: &str) -> Option<Detection> {
    let t = text.trim();
    if t.chars().filter(|c| c.is_alphabetic()).count() < 2 {
        return None;
    }
    let allow = vec![
        Lang::Ces, Lang::Slk, Lang::Eng, Lang::Deu, Lang::Pol, Lang::Fra, Lang::Spa, Lang::Ita,
        Lang::Por, Lang::Nld, Lang::Hun, Lang::Ukr, Lang::Rus, Lang::Jpn, Lang::Cmn,
    ];
    let info = Detector::with_allowlist(allow).detect(t)?;
    let mut code = to_code(info.lang());
    let mut confidence = info.confidence();
    if code.is_empty() {
        return None;
    }
    // whatlang often confuses cs/sk: decide by distinctive letters and function words.
    if code == "cs" || code == "sk" {
        let s = cs_sk_score(t);
        if s > 0 {
            code = "cs";
        } else if s < 0 {
            code = "sk";
        }
        confidence = confidence.max(if s.abs() >= 2 { 0.9 } else { confidence });
    }
    Some(Detection { code, confidence })
}

/// Positive = Czech, negative = Slovak.
fn cs_sk_score(t: &str) -> i32 {
    let lower = t.to_lowercase();
    let mut s = 0i32;
    for c in lower.chars() {
        match c {
            'ě' | 'ř' | 'ů' => s += 2,
            'ä' | 'ô' | 'ĺ' | 'ľ' | 'ŕ' => s -= 2,
            _ => {}
        }
    }
    const CS: &[&str] = &[
        "jsem", "jsi", "jsme", "jste", "není", "nebo", "který", "která", "které", "také", "jen",
        "může", "proto", "když", "jak", "tady", "děkuji", "prosím", "dobrý", "chci", "mám",
    ];
    const SK: &[&str] = &[
        "som", "si", "sme", "ste", "nie", "alebo", "ktorý", "ktorá", "ktoré", "tiež", "len",
        "môže", "preto", "keď", "ako", "tu", "ďakujem", "prosím", "dobrý", "chcem", "mám", "aj",
    ];
    for w in lower.split(|c: char| !c.is_alphabetic()) {
        if w.is_empty() {
            continue;
        }
        if CS.contains(&w) && !SK.contains(&w) {
            s += 1;
        }
        if SK.contains(&w) && !CS.contains(&w) {
            s -= 1;
        }
    }
    s
}

/// Smart pair: primary-language text (and its close sibling cs<->sk) goes to secondary,
/// everything else goes to primary.
pub fn smart_target(detected: &str, primary: &str, secondary: &str) -> String {
    let is_primary = detected == primary
        || (primary == "cs" && detected == "sk")
        || (primary == "sk" && detected == "cs");
    if is_primary { secondary.to_string() } else { primary.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_basic() {
        assert_eq!(detect("Dobrý den, jak se máte? Já jsem z Prahy a mám rád řeky.").unwrap().code, "cs");
        assert_eq!(detect("Dobrý deň, ako sa máte? Ja som z Bratislavy a mám rád rieky.").unwrap().code, "sk");
        assert_eq!(detect("The quick brown fox jumps over the lazy dog.").unwrap().code, "en");
        assert_eq!(detect("Ich möchte heute Abend ins Kino gehen.").unwrap().code, "de");
        assert_eq!(smart_target("sk", "cs", "en"), "en");
        assert_eq!(smart_target("de", "cs", "en"), "cs");
    }
}
