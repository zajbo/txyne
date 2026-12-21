//! Language list, detection (whatlang + Czech/Slovak disambiguation) and the smart pair.

use whatlang::{Detector, Lang};

pub struct Language {
    pub code: &'static str,
    pub name: &'static str,
    wl: Lang,
}

/// Languages offered in the UI (sorted by name). Every one can also be recognised offline by whatlang.
pub const LANGUAGES: &[Language] = &[
    Language {
        code: "af",
        name: "Afrikaans",
        wl: Lang::Afr,
    },
    Language {
        code: "ar",
        name: "Arabic",
        wl: Lang::Ara,
    },
    Language {
        code: "hy",
        name: "Armenian",
        wl: Lang::Hye,
    },
    Language {
        code: "az",
        name: "Azerbaijani",
        wl: Lang::Aze,
    },
    Language {
        code: "be",
        name: "Belarusian",
        wl: Lang::Bel,
    },
    Language {
        code: "bn",
        name: "Bengali",
        wl: Lang::Ben,
    },
    Language {
        code: "bg",
        name: "Bulgarian",
        wl: Lang::Bul,
    },
    Language {
        code: "my",
        name: "Burmese",
        wl: Lang::Mya,
    },
    Language {
        code: "ca",
        name: "Catalan",
        wl: Lang::Cat,
    },
    Language {
        code: "zh",
        name: "Chinese",
        wl: Lang::Cmn,
    },
    Language {
        code: "hr",
        name: "Croatian",
        wl: Lang::Hrv,
    },
    Language {
        code: "cs",
        name: "Czech",
        wl: Lang::Ces,
    },
    Language {
        code: "da",
        name: "Danish",
        wl: Lang::Dan,
    },
    Language {
        code: "nl",
        name: "Dutch",
        wl: Lang::Nld,
    },
    Language {
        code: "en",
        name: "English",
        wl: Lang::Eng,
    },
    Language {
        code: "eo",
        name: "Esperanto",
        wl: Lang::Epo,
    },
    Language {
        code: "et",
        name: "Estonian",
        wl: Lang::Est,
    },
    Language {
        code: "tl",
        name: "Filipino",
        wl: Lang::Tgl,
    },
    Language {
        code: "fi",
        name: "Finnish",
        wl: Lang::Fin,
    },
    Language {
        code: "fr",
        name: "French",
        wl: Lang::Fra,
    },
    Language {
        code: "ka",
        name: "Georgian",
        wl: Lang::Kat,
    },
    Language {
        code: "de",
        name: "German",
        wl: Lang::Deu,
    },
    Language {
        code: "el",
        name: "Greek",
        wl: Lang::Ell,
    },
    Language {
        code: "gu",
        name: "Gujarati",
        wl: Lang::Guj,
    },
    Language {
        code: "he",
        name: "Hebrew",
        wl: Lang::Heb,
    },
    Language {
        code: "hi",
        name: "Hindi",
        wl: Lang::Hin,
    },
    Language {
        code: "hu",
        name: "Hungarian",
        wl: Lang::Hun,
    },
    Language {
        code: "id",
        name: "Indonesian",
        wl: Lang::Ind,
    },
    Language {
        code: "it",
        name: "Italian",
        wl: Lang::Ita,
    },
    Language {
        code: "ja",
        name: "Japanese",
        wl: Lang::Jpn,
    },
    Language {
        code: "kn",
        name: "Kannada",
        wl: Lang::Kan,
    },
    Language {
        code: "km",
        name: "Khmer",
        wl: Lang::Khm,
    },
    Language {
        code: "ko",
        name: "Korean",
        wl: Lang::Kor,
    },
    Language {
        code: "la",
        name: "Latin",
        wl: Lang::Lat,
    },
    Language {
        code: "lv",
        name: "Latvian",
        wl: Lang::Lav,
    },
    Language {
        code: "lt",
        name: "Lithuanian",
        wl: Lang::Lit,
    },
    Language {
        code: "mk",
        name: "Macedonian",
        wl: Lang::Mkd,
    },
    Language {
        code: "ml",
        name: "Malayalam",
        wl: Lang::Mal,
    },
    Language {
        code: "mr",
        name: "Marathi",
        wl: Lang::Mar,
    },
    Language {
        code: "ne",
        name: "Nepali",
        wl: Lang::Nep,
    },
    Language {
        code: "no",
        name: "Norwegian",
        wl: Lang::Nob,
    },
    Language {
        code: "fa",
        name: "Persian",
        wl: Lang::Pes,
    },
    Language {
        code: "pl",
        name: "Polish",
        wl: Lang::Pol,
    },
    Language {
        code: "pt",
        name: "Portuguese",
        wl: Lang::Por,
    },
    Language {
        code: "pa",
        name: "Punjabi",
        wl: Lang::Pan,
    },
    Language {
        code: "ro",
        name: "Romanian",
        wl: Lang::Ron,
    },
    Language {
        code: "ru",
        name: "Russian",
        wl: Lang::Rus,
    },
    Language {
        code: "sr",
        name: "Serbian",
        wl: Lang::Srp,
    },
    Language {
        code: "si",
        name: "Sinhala",
        wl: Lang::Sin,
    },
    Language {
        code: "sk",
        name: "Slovak",
        wl: Lang::Slk,
    },
    Language {
        code: "sl",
        name: "Slovenian",
        wl: Lang::Slv,
    },
    Language {
        code: "es",
        name: "Spanish",
        wl: Lang::Spa,
    },
    Language {
        code: "sv",
        name: "Swedish",
        wl: Lang::Swe,
    },
    Language {
        code: "ta",
        name: "Tamil",
        wl: Lang::Tam,
    },
    Language {
        code: "te",
        name: "Telugu",
        wl: Lang::Tel,
    },
    Language {
        code: "th",
        name: "Thai",
        wl: Lang::Tha,
    },
    Language {
        code: "tr",
        name: "Turkish",
        wl: Lang::Tur,
    },
    Language {
        code: "uk",
        name: "Ukrainian",
        wl: Lang::Ukr,
    },
    Language {
        code: "ur",
        name: "Urdu",
        wl: Lang::Urd,
    },
    Language {
        code: "uz",
        name: "Uzbek",
        wl: Lang::Uzb,
    },
    Language {
        code: "vi",
        name: "Vietnamese",
        wl: Lang::Vie,
    },
    Language {
        code: "cy",
        name: "Welsh",
        wl: Lang::Cym,
    },
];

/// Extra languages added by the user in Settings ("code Name" per entry).
static EXTRA: std::sync::RwLock<Vec<(String, String)>> = std::sync::RwLock::new(Vec::new());

/// Parses the Settings text, e.g. "sw Swahili, eu Basque" or one entry per line.
pub fn parse_extra(text: &str) -> Vec<(String, String)> {
    text.split([',', ';', '\n'])
        .filter_map(|e| {
            let e = e.trim();
            let (code, name) = e.split_once(|c: char| c.is_whitespace() || c == '=')?;
            let (code, name) = (
                code.trim().to_lowercase(),
                name.trim().trim_start_matches('=').trim().to_string(),
            );
            (!code.is_empty() && !name.is_empty()).then_some((code, name))
        })
        .collect()
}

pub fn set_extra(text: &str) {
    *EXTRA.write().unwrap() = parse_extra(text);
}

/// Every language the UI offers: built-in list plus the user's extras, as (code, name).
pub fn all() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = LANGUAGES
        .iter()
        .map(|l| (l.code.to_string(), l.name.to_string()))
        .collect();
    for (c, n) in EXTRA.read().unwrap().iter() {
        if let Some(x) = v.iter_mut().find(|x| x.0 == *c) {
            x.1 = n.clone();
        } else {
            v.push((c.clone(), n.clone()));
        }
    }
    v.sort_by(|a, b| a.1.cmp(&b.1));
    v
}

pub fn name(code: &str) -> String {
    if let Some((_, n)) = EXTRA.read().unwrap().iter().find(|(c, _)| c == code) {
        return n.clone();
    }
    LANGUAGES
        .iter()
        .find(|l| l.code == code)
        .map(|l| l.name.to_string())
        .unwrap_or_else(|| {
            if code.is_empty() {
                "Unknown".into()
            } else {
                code.to_string()
            }
        })
}

fn to_code(l: Lang) -> &'static str {
    LANGUAGES
        .iter()
        .find(|x| x.wl == l)
        .map(|x| x.code)
        .unwrap_or("")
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
    let allow: Vec<Lang> = LANGUAGES.iter().map(|l| l.wl).collect();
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
    if is_primary {
        secondary.to_string()
    } else {
        primary.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn detects_basic() {
        assert_eq!(
            detect("Dobrý den, jak se máte? Já jsem z Prahy a mám rád řeky.")
                .unwrap()
                .code,
            "cs"
        );
        assert_eq!(
            detect("Dobrý deň, ako sa máte? Ja som z Bratislavy a mám rád rieky.")
                .unwrap()
                .code,
            "sk"
        );
        assert_eq!(
            detect("The quick brown fox jumps over the lazy dog.")
                .unwrap()
                .code,
            "en"
        );
        assert_eq!(
            detect("Ich möchte heute Abend ins Kino gehen.")
                .unwrap()
                .code,
            "de"
        );
        assert_eq!(smart_target("sk", "cs", "en"), "en");
        assert_eq!(smart_target("de", "cs", "en"), "cs");
    }

    #[test]
    fn extra_languages() {
        assert_eq!(
            parse_extra("sw Swahili, eu=Basque\n gd  Scottish Gaelic ; bad"),
            vec![
                ("sw".into(), "Swahili".into()),
                ("eu".into(), "Basque".into()),
                ("gd".into(), "Scottish Gaelic".into())
            ]
        );
    }
}
